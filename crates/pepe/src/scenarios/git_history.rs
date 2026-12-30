//! Сценарии вкладки "История": коммиты файла и строк, поиск, изменения коммита, действия с ним.

use pepe_lib::lang::syntax::Language;
use pepe_ui::{
    draw::{
        Item,
        parts::{DiffHeaderSpot, DiffTabSpot, HistorySpot},
    },
    keys::KeyAction,
    text::{UiText, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, git_output, press, refresh, review_window, words, write},
};
use crate::{
    diffs::{
        msg::{DiffsMsg, HistoryOf, HistoryRequest},
        view::diff_area,
    },
    exec::{
        ComponentId,
        input::{Button, HitSpot},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    panes::view::{ShownFiles, text_area},
    vcs::msg::VcsMsg,
};

const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};
const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

fn read(h: &Harness, name: &str) -> String {
    std::fs::read_to_string(h.path(name)).unwrap()
}

fn commit(h: &Harness, subject: &str) {
    git(h, &["add", "-A"]);
    git(h, &["commit", "-q", "-m", subject]);
}

fn log(h: &Harness) -> Vec<String> {
    git_output(h, &["log", "--format=%s"])
        .lines()
        .map(str::to_owned)
        .collect()
}

fn page(h: &Harness) -> AreaKey {
    let path = h.see::<ShownFiles>(&()).unwrap().active().cloned();

    diff_area(path.expect("вкладка показана"))
}

fn page_words(h: &Harness) -> Vec<String> {
    words(h, &page(h))
}

fn has(h: &Harness, text: &str) -> bool {
    page_words(h).iter().any(|word| word == text)
}

fn point_of(h: &mut Harness, spot: DiffTabSpot) -> Point {
    let place = place_of(&h.exec, &page(h)).unwrap();
    for down in (4..place.height as i32).step_by(8) {
        for left in (0..place.width as i32).step_by(8) {
            let at = Point {
                x: place.x + f64::from(left),
                y: place.y + f64::from(down),
            };
            h.exec.move_pointer(at);
            let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.as_ref();
            if hovered.is_some_and(|(_, it)| *it == HitSpot::Diff(spot)) {
                return at;
            }
        }
    }
    panic!("места {spot:?} нет: {:?}", page_words(h));
}

fn click(h: &mut Harness, spot: DiffTabSpot) {
    let at = point_of(h, spot);
    h.click_at(at, Button::Left);
    h.settle();
}

/// Репозиторий, где a.txt четырежды меняли и раз переименовали, а сейчас он открыт с
/// незакоммиченной строкой в начале.
fn both_with_history(scenario: impl Fn(&mut Harness)) {
    both_repo(&[("старый.txt", "а\nб\nв\nг\nд\n")], |h| {
        h.resize(1200.0, 800.0);
        write(h, "старый.txt", "а\nБ\nв\nг\nд\n");
        commit(h, "вторая строка");
        git(h, &["mv", "старый.txt", "a.txt"]);
        commit(h, "новое имя");
        write(h, "a.txt", "а\nБ\nв\nг\nД\n");
        write(h, "b.txt", "рядом\n");
        commit(h, "пятая строка");
        write(h, "a.txt", "правка\nа\nБ\nв\nг\nД\n");
        refresh(h);
        h.open("a.txt", false);
        h.settle();
        scenario(h);
    });
}

fn show(h: &mut Harness, of: HistoryOf) {
    h.exec
        .send(DiffsMsg::ShowHistory(HistoryRequest { path: None, of }));
    h.settle();
}

#[test]
fn file_history_goes_through_the_rename() {
    both_with_history(|h| {
        let area = text_area(h.path("a.txt"));
        let place = place_of(&h.exec, &area).unwrap();
        let at = Point {
            x: place.x + 200.0,
            y: place.y + 10.0,
        };
        h.click_at(at, Button::Right);
        h.settle();
        h.click_label(&MENU, KeyAction::GitFileHistory.name());
        h.settle();
        for text in ["пятая строка", "новое имя", "вторая строка"] {
            assert!(has(h, text), "{text}: {:?}", page_words(h));
        }
        assert!(has(h, t(UiText::FileHistory)) && has(h, "4 коммита"));
        // Показано, что поменял первый из них.
        assert!(has(h, "Д") && has(h, "д"));
        press(h, "Down");
        press(h, "Down");
        assert!(has(h, "б") && has(h, "Б") && !has(h, "Д"));
        click(h, DiffTabSpot::History(HistorySpot::Commit(0)));
        assert!(has(h, "Д"));
    });
}

/// Строка выбрана в тексте с правкой выше неё: история - той же строки коммита.
#[test]
fn selected_lines_have_their_own_history() {
    both_with_history(|h| {
        show(h, HistoryOf::Line(2));
        assert!(has(h, "История строки 3"), "{:?}", page_words(h));
        assert!(has(h, "вторая строка") && !has(h, "пятая строка"));
        assert!(has(h, "2 коммита"));
        assert!(has(h, "г") && !has(h, "д"), "видны только строки рядом");
        click(h, DiffTabSpot::History(HistorySpot::File));
        assert!(has(h, "пятая строка") && has(h, "4 коммита"));
        click(h, DiffTabSpot::History(HistorySpot::Lines));
        assert!(!has(h, "пятая строка"));
    });
}

#[test]
fn uncommitted_lines_have_no_history() {
    both_with_history(|h| {
        show(h, HistoryOf::Line(0));
        assert!(has(h, t(UiText::LinesNotCommitted)), "{:?}", page_words(h));
    });
}

#[test]
fn typed_text_finds_commits() {
    both_with_history(|h| {
        show(h, HistoryOf::File);
        h.type_in("ВТОРАЯ");
        h.settle();
        assert!(has(h, "вторая строка") && !has(h, "пятая строка"));
        assert!(has(h, "Б") && !has(h, "Д"), "показан найденный");
        press(h, "Ctrl+A");
        h.type_in("нет такого");
        h.settle();
        assert!(has(h, t(UiText::NoCommitsFound)));
        for _ in 0..3 {
            press(h, "Ctrl+Z");
        }
        assert!(has(h, "пятая строка"), "{:?}", page_words(h));
    });
}

/// "Открыть коммит" показывает все его файлы: F7 идёт к следующему.
#[test]
fn whole_commit_opens_in_the_comparison() {
    both_with_history(|h| {
        show(h, HistoryOf::File);
        click(h, DiffTabSpot::Header(DiffHeaderSpot::OpenCommit));
        assert!(has(h, "a.txt") && has(h, "Д"), "{:?}", page_words(h));
        press(h, "F7");
        assert!(has(h, "b.txt") && has(h, "рядом"), "{:?}", page_words(h));
    });
}

fn choose(h: &mut Harness, row: usize, item: UiText) {
    let at = point_of(h, DiffTabSpot::History(HistorySpot::Commit(row)));
    h.click_at(at, Button::Right);
    h.settle();
    h.click_label(&MENU, t(item));
    h.settle();
}

#[test]
fn commit_is_reverted_and_the_last_one_undone() {
    both_with_history(|h| {
        git(h, &["checkout", "-q", "a.txt"]);
        refresh(h);
        show(h, HistoryOf::File);
        choose(h, 2, UiText::RevertCommit);
        assert_eq!(read(h, "a.txt"), "а\nб\nв\nг\nД\n");
        assert_eq!(log(h).len(), 5);
        assert!(
            has(h, "5 коммитов"),
            "история обновилась: {:?}",
            page_words(h)
        );
        choose(h, 0, UiText::UndoCommitItem);
        assert_eq!(log(h)[0], "пятая строка");
        assert_eq!(read(h, "a.txt"), "а\nб\nв\nг\nД\n", "правки остались");
    });
}

/// Пока меню коммита открыто, история сменилась: открывается коммит, у которого меню открыли.
#[test]
fn menu_opens_its_own_commit() {
    both_with_history(|h| {
        show(h, HistoryOf::File);
        let expected = {
            choose(h, 0, UiText::OpenCommit);
            page_words(h)
        };
        h.open("a.txt", false);
        show(h, HistoryOf::File);
        let at = point_of(h, DiffTabSpot::History(HistorySpot::Commit(0)));
        h.click_at(at, Button::Right);
        h.settle();
        let text = read(h, "a.txt");
        write(h, "a.txt", &format!("{text}ещё\n"));
        commit(h, "новый");
        refresh(h);
        h.click_label(&MENU, t(UiText::OpenCommit));
        h.settle();
        assert_eq!(page_words(h), expected);
    });
}

/// Того, что в ветке уже есть, перенос не повторяет и репозиторий не оставляет на полпути.
#[test]
fn known_commit_is_not_picked_again() {
    both_with_history(|h| {
        git(h, &["checkout", "-q", "a.txt"]);
        refresh(h);
        show(h, HistoryOf::File);
        choose(h, 0, UiText::PickCommit);
        assert_eq!(log(h).len(), 4);
        assert!(!h.path(".git/CHERRY_PICK_HEAD").exists());
    });
}

/// Коммита уже нет: перенос не вышел, но не потому, что повторять нечего.
#[test]
fn refused_pick_tells_its_own_reason() {
    both_with_history(|h| {
        git(h, &["checkout", "-q", "a.txt"]);
        refresh(h);
        h.exec.send(VcsMsg::PickCommit("1".repeat(40)));
        h.settle();
        let (text, _) = h.notice().unwrap();
        assert!(!text.contains(t(UiText::NothingToApply)), "{text}");
        assert!(text.contains(t(UiText::PickFailed)), "{text}");
    });
}

/// Перенос остановился на конфликте: HEAD на месте, а закрытый файл переписан, и сервер об этом
/// узнаёт. Прерванный перенос переписывает его ещё раз.
#[test]
fn server_is_told_of_files_rewritten_without_a_commit() {
    both_repo(&[("a.py", "1\n"), ("b.py", "1\n")], |h| {
        git(h, &["checkout", "-q", "-b", "другая"]);
        write(h, "a.py", "другое\n");
        write(h, "b.py", "другое\n");
        commit(h, "другое");
        let hash = git_output(h, &["rev-parse", "HEAD"]);
        git(h, &["checkout", "-q", "trunk"]);
        write(h, "a.py", "своё\n");
        commit(h, "своё");
        write(h, "c.py", "");
        refresh(h);
        h.open("c.py", false);
        h.settle();
        h.take_notices();
        h.exec.send(VcsMsg::PickCommit(hash));
        h.settle();
        assert!(h.path(".git/CHERRY_PICK_HEAD").exists());
        let notices = h.take_notices();
        assert!(notices.contains(&"Changed b.py".into()), "{notices:?}");
        h.exec.send(VcsMsg::AskAbort);
        h.settle();
        h.click_label(&MODAL, t(UiText::AbortPick));
        h.settle();
        assert_eq!(read(h, "b.py"), "1\n");
        let notices = h.take_notices();
        assert!(notices.contains(&"Changed b.py".into()), "{notices:?}");
    });
}

/// У открытого запроса последний коммит - его собственный: ветку, в которую он идёт, не отменить.
#[test]
fn base_of_the_request_is_not_offered_to_undo() {
    for is_order_reversed in [false, true] {
        let changed = &[("a.txt", "а\nб\n")];
        let mut h = review_window(&[("a.txt", "а\n")], changed, is_order_reversed);
        h.resize(1200.0, 800.0);
        h.open("a.txt", false);
        h.settle();
        show(&mut h, HistoryOf::File);
        for row in 0..2 {
            let at = point_of(&mut h, DiffTabSpot::History(HistorySpot::Commit(row)));
            h.click_at(at, Button::Right);
            h.settle();
            let items = words(&h, &MENU);
            assert!(items.contains(&t(UiText::OpenCommit).into()), "{items:?}");
            assert!(!items.contains(&t(UiText::UndoCommitItem).into()), "{row}");
            press(&mut h, "Esc");
        }
        h.check();
    }
}

/// Перенос с конфликтом останавливается, как слияние, и его можно прервать.
#[test]
fn picked_commit_with_a_conflict_is_aborted() {
    both_with_history(|h| {
        git(h, &["checkout", "-q", "a.txt"]);
        git(h, &["checkout", "-q", "-b", "другая", "HEAD~1"]);
        write(h, "a.txt", "а\nБ\nв\nг\nсвоя\n");
        commit(h, "своя пятая");
        refresh(h);
        let hash = git_output(h, &["rev-parse", "trunk"]);
        h.exec.send(VcsMsg::PickCommit(hash));
        h.settle();
        assert!(h.path(".git/CHERRY_PICK_HEAD").exists());
        let toasts = AreaKey {
            component: ComponentId::Status,
            area: AreaId::Toasts,
        };
        h.click_label(&toasts, t(UiText::AbortPick));
        h.settle();
        let question = words(h, &MODAL).join(" ");
        assert!(!question.contains("слияни"), "{question}");
        h.click_label(&MODAL, t(UiText::AbortPick));
        h.settle();
        assert!(!h.path(".git/CHERRY_PICK_HEAD").exists());
        assert_eq!(read(h, "a.txt"), "а\nБ\nв\nг\nсвоя\n");
    });
}

/// Щелчок по автору открывает историю его строки.
#[test]
fn author_opens_the_history_of_the_line() {
    both_with_history(|h| {
        git(h, &["checkout", "-q", "a.txt"]);
        refresh(h);
        press(h, "Ctrl+Alt+A");
        let column = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Blame(h.path("a.txt")),
        };
        let place = place_of(&h.exec, &column).expect("колонка авторов");
        let line = pepe_ui::draw::DEFAULT_STYLE.line() as f64;
        let at = Point {
            x: place.x + 20.0,
            y: place.y + line * 1.5,
        };
        h.click_at(at, Button::Left);
        h.settle();
        assert!(has(h, "История строки 2"), "{:?}", page_words(h));
        assert!(has(h, "вторая строка"));
    });
}

/// Файл переименовали с другим расширением: прежняя сторона раскрашена по своему языку.
#[test]
fn sides_of_a_renamed_file_have_their_own_languages() {
    both_repo(
        &[(
            "a.js",
            "let x = 1;\nlet y = 2;\nlet z = 3;\nfunction f() {}\n",
        )],
        |h| {
            h.resize(1200.0, 800.0);
            h.configure(|settings| settings.languages = [true; Language::MODULES.len()]);
            git(h, &["mv", "a.js", "a.rs"]);
            write(h, "a.rs", "let x = 1;\nlet y = 2;\nlet z = 3;\nfn f() {}\n");
            commit(h, "новое имя");
            refresh(h);
            h.open("a.rs", false);
            h.settle();
            show(h, HistoryOf::File);
            choose(h, 0, UiText::OpenCommit);
            // Цвет первого слова: в каждом языке это слово, с которого начинается функция.
            let first_kind = |text: &str| {
                let list = h.exec.drawn(&page(h)).next().unwrap();
                let kind = list.items().iter().find_map(|item| match item {
                    Item::Text(row) if row.line().text() == text => {
                        row.tint()?.spans.first().map(|&(.., kind)| kind)
                    }
                    _ => None,
                });

                kind.unwrap()
            };
            assert_eq!(first_kind("function f() {}"), first_kind("fn f() {}"));
        },
    );
}

/// Пока меню последнего коммита открыто, поверх него появился другой: отменять нечего.
#[test]
fn newer_commit_is_not_undone_by_the_menu_of_the_former() {
    both_with_history(|h| {
        git(h, &["checkout", "-q", "a.txt"]);
        refresh(h);
        show(h, HistoryOf::File);
        let at = point_of(h, DiffTabSpot::History(HistorySpot::Commit(0)));
        h.click_at(at, Button::Right);
        h.settle();
        git(h, &["commit", "-q", "--allow-empty", "-m", "чужой"]);
        h.click_label(&MENU, t(UiText::UndoCommitItem));
        h.settle();
        assert_eq!(log(h)[0], "чужой");
        assert!(h.notice().is_some(), "сказано почему");
    });
}
