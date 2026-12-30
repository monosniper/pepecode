//! Сценарии вкладки "Сравнение": изменённые строки, переход по ним и по файлам, свёрнутое, вид
//! рядом, откат, сравнение веток.

use pepe_ui::{
    draw::{
        DEFAULT_STYLE,
        parts::{DiffHeaderSpot, DiffSpot, DiffTabSpot},
    },
    text::{UiText, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, git_failure, press, refresh, text_color, words},
};
use crate::{
    diffs::{
        msg::{CompareRequest, ComparedSource, DiffsMsg, StartAt},
        view::diff_area,
    },
    exec::{
        ComponentId,
        input::{Button, CursorIcon, HitSpot},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    files::view::panel_list_area,
    panes::view::ShownFiles,
    texts::view::Caret,
};

const CHANGES: AreaKey = panel_list_area(ComponentId::Changes);
const BRANCHES: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InputLine,
};
const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};

/// Строки "строка 0" ... "строка 39".
fn long_text() -> String {
    (0..40).map(|line| format!("строка {line}\n")).collect()
}

/// Тот же текст, где изменены пятая и тридцатая строки.
fn edited_text() -> String {
    let text = long_text().replace("строка 5\n", "строка пять\n");

    text.replace("строка 30\n", "строка 30\nновая\n")
}

/// Репозиторий с правленым a.txt и новым b.txt, открыто сравнение первого из них.
fn both_compared(scenario: impl Fn(&mut Harness)) {
    both_repo(&[("a.txt", &long_text()), ("src/b.txt", "б\n")], |h| {
        h.resize(1200.0, 900.0);
        std::fs::write(h.path("a.txt"), edited_text()).unwrap();
        std::fs::write(h.path("src/b.txt"), "в\n").unwrap();
        refresh(h);
        compare(h);
        scenario(h);
    });
}

pub(super) fn compare(h: &mut Harness) {
    h.exec.send(DiffsMsg::Compare(CompareRequest {
        source: ComparedSource::WorkingCopy,
        file: None,
        start_at: StartAt::First,
        keeps_focus: false,
    }));
    h.settle();
}

/// Область вкладки: она показана в активной панели.
pub(super) fn page(h: &Harness) -> AreaKey {
    let path = h.see::<ShownFiles>(&()).unwrap().active().cloned();

    diff_area(path.expect("вкладка показана"))
}

pub(super) fn page_words(h: &Harness) -> Vec<String> {
    words(h, &page(h))
}

pub(super) fn has(h: &Harness, text: &str) -> bool {
    page_words(h).iter().any(|word| word == text)
}

fn hovered(h: &Harness) -> Option<DiffTabSpot> {
    match h.see::<PointerTarget>(&())?.hovered.as_ref()?.1 {
        HitSpot::Diff(spot) => Some(spot),
        _ => None,
    }
}

/// Точка места `spot` вкладки: её ищут по строкам сверху вниз, справа налево.
pub(super) fn spot_point(h: &mut Harness, spot: DiffTabSpot) -> Point {
    let place = place_of(&h.exec, &page(h)).unwrap();
    for down in (0..place.height as i32).step_by(8) {
        for left in (0..place.width as i32).step_by(8) {
            let at = Point {
                x: place.x + place.width - 1.0 - f64::from(left),
                y: place.y + f64::from(down),
            };
            h.exec.move_pointer(at);
            if hovered(h) == Some(spot) {
                return at;
            }
        }
    }
    panic!("места {spot:?} нет");
}

pub(super) fn click(h: &mut Harness, spot: DiffTabSpot) {
    let at = spot_point(h, spot);
    h.click_at(at, Button::Left);
    h.settle();
}

fn header(spot: DiffHeaderSpot) -> DiffTabSpot {
    DiffTabSpot::Header(spot)
}

#[test]
fn file_is_shown_whole_with_its_changes() {
    both_compared(|h| {
        let texts = page_words(h);
        for expected in [
            "a.txt",
            "+2",
            "-1",
            "1 / 2",
            "строка 5",
            "строка пять",
            "новая",
        ] {
            assert!(
                texts.iter().any(|it| it == expected),
                "{expected}: {texts:?}"
            );
        }
        assert!(
            texts.contains(&"19 строк без изменений".into()),
            "{texts:?}"
        );
        assert!(!has(h, "строка 20"), "свёрнуто");
        assert!(words(h, &h.tab_bar(0)).contains(&t(UiText::ComparisonTab).into()));
        let color = text_color(h, &h.tab_bar(0), t(UiText::ComparisonTab));
        assert_ne!(color, Some(DEFAULT_STYLE.theme.foreign), "не чужой файл");
        click(h, DiffTabSpot::Body(DiffSpot::Fold(9)));
        assert!(has(h, "строка 20"));
        assert!(!has(h, "19 строк без изменений"));
    });
}

#[test]
fn f7_walks_the_changes_and_then_the_files() {
    both_compared(|h| {
        for (key, file, position) in [
            ("F7", "a.txt", "2 / 2"),
            ("F7", "b.txt", "1 / 1"),
            ("F7", "a.txt", "1 / 2"),
            ("Shift+F7", "b.txt", "1 / 1"),
            ("Shift+F7", "a.txt", "2 / 2"),
        ] {
            press(h, key);
            assert!(
                has(h, file) && has(h, position),
                "{key}: {:?}",
                page_words(h)
            );
        }
        assert!(has(h, "новая"));
        click(h, header(DiffHeaderSpot::Previous));
        assert!(has(h, "1 / 2"));
        click(h, header(DiffHeaderSpot::Next));
        assert!(has(h, "2 / 2"));
        press(h, "F7");
        assert!(has(h, "src/"), "директория в шапке");
    });
}

#[test]
fn versions_stand_side_by_side() {
    both_compared(|h| {
        click(h, header(DiffHeaderSpot::Split));
        let area = page(h);
        let middle = place_of(&h.exec, &area).unwrap();
        let middle = middle.x + middle.width / 2.0;
        let old = h.label(&area, "строка 5");
        let new = h.label(&area, "строка пять");
        assert!(old.x < middle && new.x > middle);
        assert_eq!(old.y, new.y, "в одном ряду");
        press(h, "F7");
        press(h, "F7");
        assert_eq!(h.label(&area, "б").y, h.label(&area, "в").y, "вид тот же");
        click(h, header(DiffHeaderSpot::Unified));
        assert!(h.label(&area, "б").y < h.label(&area, "в").y);
    });
}

/// Откат - правка самого файла: закрытый файл открывается рядом, и Ctrl+Z возвращает изменение.
#[test]
fn change_under_the_pointer_is_reverted() {
    both_compared(|h| {
        let at = spot_point(h, DiffTabSpot::Body(DiffSpot::Change(0)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        assert!(has(h, t(UiText::RevertChange)));
        h.exec.move_pointer(Point { y: 1.0, ..at });
        assert!(!has(h, t(UiText::RevertChange)), "только под указателем");
        click(h, DiffTabSpot::Body(DiffSpot::Revert(0)));
        assert!(h.text("a.txt").contains("строка 5\n"));
        assert!(h.is_dirty("a.txt"));
        assert!(has(h, "1 / 1") && !has(h, "строка пять"));
        assert!(has(h, "новая"), "вкладка осталась на месте");
        press(h, "Ctrl+Z");
        assert_eq!(h.text("a.txt"), edited_text());
        assert!(has(h, "1 / 2"));
        press(h, "Ctrl+Shift+Z");
        assert!(has(h, "1 / 1"));
    });
}

/// Подписи свёрнутых неизменённых строк, сверху вниз.
fn folded(h: &Harness) -> Vec<String> {
    let is_label = |text: &String| text.ends_with("без изменений");

    page_words(h).into_iter().filter(is_label).collect()
}

/// Откат, его отмена и возврат не раскрывают свёрнутого, а раскрытое пользователем остаётся
/// раскрытым, даже когда соседнее изменение исчезает.
#[test]
fn undo_leaves_the_unchanged_lines_folded() {
    both_compared(|h| {
        let before = folded(h);
        assert_eq!(before.len(), 2, "{before:?}");
        click(h, DiffTabSpot::Body(DiffSpot::Revert(0)));
        let reverted = folded(h);
        assert_eq!(reverted.len(), 2, "{reverted:?}");
        press(h, "Ctrl+Z");
        assert_eq!(folded(h), before);
        press(h, "Ctrl+Shift+Z");
        assert_eq!(folded(h), reverted);
        press(h, "Ctrl+Z");
        click(h, DiffTabSpot::Body(DiffSpot::Fold(9)));
        assert!(has(h, "строка 20"));
        let expanded = folded(h);
        assert_eq!(expanded.len(), 1, "{expanded:?}");
        for keys in ["", "Ctrl+Z", "Ctrl+Shift+Z"] {
            match keys {
                "" => click(h, DiffTabSpot::Body(DiffSpot::Revert(0))),
                keys => press(h, keys),
            }
            assert!(has(h, "строка 20"), "{keys}: {:?}", page_words(h));
            assert_eq!(folded(h), expanded, "{keys}");
        }
    });
}

#[test]
fn comparison_follows_the_typing_and_the_disk() {
    both_compared(|h| {
        std::fs::write(h.path("a.txt"), long_text().replace("строка 7\n", "")).unwrap();
        h.watched(&["a.txt"]);
        h.settle();
        assert!(has(h, "-1") && has(h, "1 / 1"), "{:?}", page_words(h));
        h.open("a.txt", true);
        h.type_in("x");
        h.settle();
        let area = AreaKey {
            component: ComponentId::Diffs,
            ..diff_area(
                h.see::<ShownFiles>(&())
                    .unwrap()
                    .inactive()
                    .next()
                    .unwrap()
                    .clone(),
            )
        };
        assert!(words(h, &area).contains(&"xстрока 0".into()));
    });
}

/// Файл открывается сравнением из списка изменений и из окошка изменения.
#[test]
fn comparison_opens_from_the_list_and_from_the_card() {
    both_repo(&[("a.txt", &long_text()), ("b.txt", "б\n")], |h| {
        h.resize(1200.0, 900.0);
        std::fs::write(h.path("a.txt"), edited_text()).unwrap();
        std::fs::write(h.path("b.txt"), "в\n").unwrap();
        refresh(h);
        press(h, "Ctrl+K");
        h.click_label(&CHANGES, "b.txt");
        h.settle();
        assert!(has(h, "б") && has(h, "в"));
        assert_eq!(h.focus(), CHANGES, "клавиши у списка");
        press(h, "Up");
        press(h, "Enter");
        assert!(has(h, "строка пять"));
        press(h, "F4");
        assert_eq!(h.text("a.txt"), edited_text(), "открыт сам файл");
        h.focus_text_below("a.txt");
        press(h, "F7");
        press(h, "F7");
        let card = AreaKey {
            component: ComponentId::Changes,
            area: AreaId::ChangeCard,
        };
        h.click_label(&card, t(UiText::ComparisonTab));
        h.settle();
        assert!(has(h, "2 / 2"));
        press(h, "F4");
        let caret = h.see::<Caret>(&h.path("a.txt")).unwrap();
        assert_eq!(caret.position.line, 31, "файл открыт на изменении");
    });
}

#[test]
fn deleted_and_new_files_are_compared_with_nothing() {
    both_repo(&[("a.txt", "1\n2\n"), ("b.txt", "б\n")], |h| {
        std::fs::remove_file(h.path("a.txt")).unwrap();
        std::fs::write(h.path("новый.txt"), "свежий\n").unwrap();
        std::fs::write(h.path("b.txt"), [0_u8, 159, 146, 150, 0, 255, 0, 1]).unwrap();
        refresh(h);
        compare(h);
        assert!(has(h, "-2") && has(h, "2"), "{:?}", page_words(h));
        press(h, "F7");
        let note = t(UiText::NotComparable);
        assert!(
            page_words(h).join(" ").contains(note),
            "{:?}",
            page_words(h)
        );
        press(h, "F7");
        assert!(has(h, "+1") && has(h, "свежий"));
    });
}

/// "Сравнить с текущей" показывает, что появилось в другой ветке; править там нечего.
#[test]
fn another_branch_is_compared_with_the_current_one() {
    both_repo(&[("a.txt", "а\n"), ("b.txt", "б\n")], |h| {
        h.resize(1200.0, 900.0);
        git(h, &["checkout", "-q", "-b", "другая"]);
        std::fs::write(h.path("a.txt"), "а\nиз другой\n").unwrap();
        git(h, &["commit", "-q", "-am", "в другой"]);
        git(h, &["checkout", "-q", "trunk"]);
        std::fs::write(h.path("b.txt"), "своё\n").unwrap();
        git(h, &["commit", "-q", "-am", "в своей"]);
        refresh(h);
        press(h, "Ctrl+Shift+B");
        press(h, "Right");
        h.click_label(&MENU, t(UiText::CompareItem));
        h.settle();
        assert!(!h.is_visible(&BRANCHES));
        assert!(
            has(h, "из другой") && has(h, "1 / 1"),
            "{:?}",
            page_words(h)
        );
        spot_point(h, DiffTabSpot::Body(DiffSpot::Change(0)));
        assert!(!has(h, t(UiText::RevertChange)));
        press(h, "F7");
        assert!(has(h, "a.txt"), "своя правка сюда не входит");
    });
}

/// Git не назвал изменённых файлов: страница, открытая без файла, говорит причину, а не ждёт.
#[test]
fn refused_list_of_files_is_told_on_the_page() {
    both_repo(&[("a.txt", "а\n")], |h| {
        h.resize(1200.0, 900.0);
        git(h, &["checkout", "-q", "-b", "другая"]);
        std::fs::write(h.path("a.txt"), "б\n").unwrap();
        git(h, &["commit", "-q", "-am", "в другой"]);
        git(h, &["checkout", "-q", "trunk"]);
        refresh(h);
        h.git(|git| git.failing = Some("--name-status"));
        press(h, "Ctrl+Shift+B");
        press(h, "Right");
        h.click_label(&MENU, t(UiText::CompareItem));
        h.settle();
        let refusal = git_failure("").text.to_string();
        let texts = page_words(h);
        assert!(
            texts.iter().any(|text| text.contains(&refusal)),
            "{texts:?}"
        );
    });
}

/// Обе версии из коммитов читаются в одной кодировке: в короткой прежней она угадалась бы неверно.
#[test]
fn versions_of_two_commits_are_read_in_one_encoding() {
    both_repo(&[("a.txt", "а\n")], |h| {
        h.resize(1200.0, 900.0);
        let commit = |h: &Harness, bytes: &[u8]| {
            std::fs::write(h.path("a.txt"), bytes).unwrap();
            git(h, &["commit", "-q", "-am", "в windows-1251"]);
        };
        // "мир" и "это проверка" в windows-1251.
        let short_text = b"\xec\xe8\xf0\n";
        commit(h, short_text);
        git(h, &["checkout", "-q", "-b", "другая"]);
        let addition = b"\xfd\xf2\xee \xef\xf0\xee\xe2\xe5\xf0\xea\xe0\n";
        commit(h, &[&short_text[..], addition].concat());
        git(h, &["checkout", "-q", "trunk"]);
        refresh(h);
        press(h, "Ctrl+Shift+B");
        press(h, "Right");
        h.click_label(&MENU, t(UiText::CompareItem));
        h.settle();
        let is_shown = has(h, "мир") && has(h, "это проверка") && !has(h, "ìèð");
        assert!(is_shown, "{:?}", page_words(h));
    });
}

/// Вбок сравнение прокручивается до конца самой длинной строки и вместе с ней становится короче.
#[test]
fn comparison_rolls_sideways_by_the_width_of_its_lines() {
    let tabs = "\t".repeat(100);
    both_repo(&[("a.txt", "а\n")], |h| {
        std::fs::write(h.path("a.txt"), format!("а\n{tabs}конец\n")).unwrap();
        refresh(h);
        compare(h);
        let place = place_of(&h.exec, &page(h)).unwrap();
        let inside = Point {
            x: place.x + 200.0,
            y: place.y + 100.0,
        };
        h.exec.move_pointer(inside);
        h.wheel_sideways(inside, 1000.0);
        h.wait(1000);
        let right_edge = |h: &Harness, end: &str| {
            let rows = h.rows(&page(h));
            let row = rows.iter().find(|(_, text)| text.ends_with(end));

            row.map(|(rect, _)| rect.x + rect.width)
        };
        let end = right_edge(h, "конец").unwrap();
        assert!(end < place.x + place.width, "{end}");
        std::fs::write(h.path("a.txt"), "а\nкоротко\n").unwrap();
        h.watched(&["a.txt"]);
        h.settle();
        let end = right_edge(h, "коротко").unwrap();
        assert!(end > place.x, "{end}");
    });
}

/// Показанный файл пропал из списка: шаг назад ведёт к последнему файлу, шаг вперёд - к первому.
#[test]
fn step_from_a_committed_file_goes_to_the_nearest_end() {
    let files = [
        ("a.txt", "а\n"),
        ("b.txt", "б\n"),
        ("c.txt", "в\n"),
        ("d.txt", "г\n"),
    ];
    for (key, expected) in [("F7", "a.txt"), ("Shift+F7", "d.txt")] {
        both_repo(&files, |h| {
            for (name, _) in files {
                std::fs::write(h.path(name), "новое\n").unwrap();
            }
            refresh(h);
            compare(h);
            press(h, "F7");
            assert!(has(h, "b.txt"), "{:?}", page_words(h));
            std::fs::write(h.path("b.txt"), "б\n").unwrap();
            refresh(h);
            press(h, key);
            assert!(has(h, expected), "{key}: {:?}", page_words(h));
        });
    }
}

#[test]
fn comparison_is_scrolled_and_closed() {
    let old: String = (0..200).map(|line| format!("старая {line}\n")).collect();
    both_repo(&[("a.txt", &old)], |h| {
        std::fs::write(h.path("a.txt"), old.replace("старая", "новая")).unwrap();
        refresh(h);
        compare(h);
        let place = place_of(&h.exec, &page(h)).unwrap();
        let inside = Point {
            x: place.x + 200.0,
            y: place.y + 200.0,
        };
        assert!(has(h, "старая 0"));
        h.exec.move_pointer(inside);
        h.wheel(inside, 20.0);
        h.wait(1000);
        assert!(!has(h, "старая 0"));
        press(h, "End");
        h.wait(1000);
        assert!(has(h, "новая 199"));
        // Окно выросло: последняя строка остаётся у нижнего края, пустого места под ней нет.
        let shown = words(h, &page(h)).len();
        h.resize(1200.0, 1100.0);
        h.settle();
        assert!(has(h, "новая 199"));
        assert!(
            words(h, &page(h)).len() > shown + 20,
            "место занято строками"
        );
        press(h, "Home");
        h.wait(1000);
        assert!(has(h, "старая 0"));
        press(h, "Ctrl+W");
        assert!(h.see::<ShownFiles>(&()).unwrap().active().is_none());
        compare(h);
        assert!(has(h, "старая 0"), "открывается снова");
        h.exec.panic_component(ComponentId::Diffs);
        h.settle();
        assert!(has(h, "старая 0"), "сбой вкладку не закрывает");
    });
}
