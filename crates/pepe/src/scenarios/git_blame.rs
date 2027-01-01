//! Сценарии авторов удалённых строк: в файле запроса на слияние и во вкладке "Сравнение" их
//! называет прежняя версия файла.

use pepe_ui::{
    draw::DEFAULT_STYLE,
    text::{UiText, t},
};

use super::{
    harness::Harness,
    vcs::{git, git_output, head, open_review, press, refresh, words, write},
};
use crate::{
    diffs::{
        msg::{CompareRequest, ComparedFile, ComparedSource, DiffsMsg, StartAt},
        view::diff_area,
    },
    exec::{
        ComponentCall, ComponentId,
        input::{Button, HitSpot, TOOLTIP_DELAY},
        view::{AreaId, AreaKey, Point, PointerTarget, Tooltip},
    },
    panes::view::ShownFiles,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Viewport},
    },
};

const OLD: &str = "один\nдва\nтри\nчетыре\nпять\n";
/// Вторую строку написал второй автор.
const BASE: &str = "один\nдва Петра\nтри\nчетыре\nпять\n";
/// Вторая строка изменена, четвёртая удалена.
const NEW: &str = "один\nдва Анны\nтри\nпять\n";

fn commit(h: &Harness, author: &str, message: &str) {
    let author = format!("--author={author} <a@b>");
    git(h, &["add", "-A"]);
    git(h, &["commit", "-q", &author, "-m", message]);
}

/// Окно репозитория, где `a.txt` писали двое: последний коммит - `BASE`.
fn two_authors(is_order_reversed: bool) -> Harness {
    pepe_core::local_revisions(1);
    let mut h = Harness::not_started(&[("a.txt", OLD)], is_order_reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    commit(&h, "Мария Котова", "начало");
    write(&h, "a.txt", BASE);
    commit(&h, "Пётр Орлов", "вторая строка");
    h.resize(1200.0, 800.0);

    h
}

/// Тот же файл, открытый в запросе на слияние: его коммит превращает `BASE` в `NEW`.
fn both_reviewed(scenario: impl Fn(&mut Harness, &str)) {
    both_reviewed_with("", scenario);
}

/// То же, а в конец обоих текстов дописано `tail`.
fn both_reviewed_with(tail: &str, scenario: impl Fn(&mut Harness, &str)) {
    for is_order_reversed in [false, true] {
        let mut h = two_authors(is_order_reversed);
        if !tail.is_empty() {
            write(&h, "a.txt", &format!("{BASE}{tail}"));
            commit(&h, "Анна Белова", "хвост");
        }
        let base = head(&h);
        write(&h, "a.txt", &format!("{NEW}{tail}"));
        commit(&h, "Анна Белова", "правка");
        h.begin();
        open_review(&mut h, &base);
        h.open("a.txt", false);
        h.settle();
        scenario(&mut h, &base);
        h.check();
    }
}

/// Вкладка "Сравнение" с незакоммиченным `NEW`.
fn both_uncommitted(scenario: impl Fn(&mut Harness)) {
    for is_order_reversed in [false, true] {
        let mut h = two_authors(is_order_reversed);
        write(&h, "a.txt", NEW);
        h.begin();
        refresh(&mut h);
        compare(&mut h, ComparedSource::WorkingCopy);
        scenario(&mut h);
        h.check();
    }
}

fn compare(h: &mut Harness, source: ComparedSource) {
    h.exec.send(DiffsMsg::Compare(CompareRequest {
        source,
        file: None::<ComparedFile>,
        start_at: StartAt::First,
        keeps_focus: false,
    }));
    h.settle();
}

/// Область показанной вкладки "Сравнение" или "История".
fn page(h: &Harness) -> AreaKey {
    let path = h.see::<ShownFiles>(&()).unwrap().active().cloned();

    diff_area(path.expect("вкладка показана"))
}

fn column(h: &Harness) -> AreaKey {
    AreaKey {
        component: ComponentId::Vcs,
        area: AreaId::Blame(h.path("a.txt")),
    }
}

/// Сколько раз git спросили об авторах строк файла в коммите `commit`.
fn blame_count(h: &Harness, commit: &str) -> usize {
    let command = format!("blame --porcelain {commit} -- a.txt");

    h.git(|git| git.calls.iter().filter(|it| **it == command).count())
}

/// Автор, подписанный в области `authors` на высоте строки `line` области `code`.
fn author_beside(h: &Harness, authors: &AreaKey, code: &AreaKey, line: &str) -> Option<String> {
    let y = h.label(code, line).y;
    let rows = h.rows(authors);
    let label = rows
        .into_iter()
        .find(|(rect, text)| (rect.y..rect.y + rect.height).contains(&y) && text.contains(". "));

    label.map(|(_, text)| text)
}

fn hover(h: &mut Harness, area: &AreaKey, line: &str) -> Option<HitSpot> {
    let at = h.label(area, line);
    h.exec.move_pointer(at);
    h.settle();

    Some(h.see::<PointerTarget>(&())?.hovered.as_ref()?.1)
}

fn has(h: &Harness, area: &AreaKey, start: &str) -> bool {
    words(h, area).iter().any(|word| word.starts_with(start))
}

#[test]
fn removed_lines_of_a_request_are_signed_with_their_old_authors() {
    both_reviewed(|h, _| {
        press(h, "Ctrl+Alt+A");
        let (column, text) = (column(h), h.text_area("a.txt"));
        for (line, author) in [
            ("один", "М. Котова"),
            ("два Петра", "П. Орлов"),
            ("два Анны", "А. Белова"),
            ("четыре", "М. Котова"),
            ("пять", "М. Котова"),
        ] {
            let label = author_beside(h, &column, &text, line);
            assert_eq!(label.as_deref(), Some(author), "{line}");
        }
    });
}

#[test]
fn removed_line_under_the_pointer_is_signed_and_pressed_as_text() {
    both_reviewed(|h, _| {
        let text = h.text_area("a.txt");
        assert!(!has(h, &text, "Пётр Орлов, "));
        assert_eq!(hover(h, &text, "два Петра"), Some(HitSpot::RemovedLine(1)));
        assert!(has(h, &text, "Пётр Орлов, "), "{:?}", words(h, &text));
        hover(h, &text, "четыре");
        assert!(!has(h, &text, "Пётр Орлов, "), "подпись ушла за указателем");
        h.click_label(&text, "четыре");
        h.settle();
        let caret = h.see::<Caret>(&h.path("a.txt")).unwrap();
        assert!([2, 3].contains(&caret.position.line), "курсор рядом");
        // Протяжка с удалённой строки выделяет текст, как с обычной.
        let (from, to) = (h.label(&text, "два Петра"), h.label(&text, "пять"));
        h.exec.press(from, Button::Left);
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        h.settle();
        let caret = h.see::<Caret>(&h.path("a.txt")).unwrap();
        assert!(caret.selection.is_some());
        assert_eq!(caret.position.line, 3);
    });
}

/// Текст прокрутили вбок дальше конца удалённой строки: подпись не ложится на номера строк.
#[test]
fn note_of_a_removed_line_scrolled_away_stays_in_the_text() {
    both_reviewed_with(&"-".repeat(400), |h, _| {
        h.configure(|settings| settings.wrap = false);
        let text = h.text_area("a.txt");
        let gutter = h.see::<Viewport>(&h.path("a.txt")).unwrap().grid.gutter;
        let line = h.label(&text, "два Петра");
        for _ in 0..40 {
            h.wheel_sideways(line, 1.0);
        }
        h.wait(2000);
        h.exec.move_pointer(line);
        h.settle();
        let left = h.see::<Viewport>(&h.path("a.txt")).unwrap().left;
        assert!(left > 10.0, "{left}");
        let area_left = h.exec.views().place(&text).unwrap().1.rect.x;
        let rows = h.rows(&text);
        let note = rows
            .iter()
            .find(|(_, word)| word.starts_with("Пётр Орлов, "));
        let note = note.unwrap_or_else(|| panic!("{rows:?}")).0;
        assert!(note.x >= area_left + f64::from(gutter), "{note:?}");
    });
}

/// Под строкой свёрнуты неизменённые: места под плашку свёрнутых у неё нет, и подпись стоит там же,
/// где у прочих строк.
#[test]
fn note_above_the_unchanged_lines_stands_as_usual() {
    let tail: String = (0..40).map(|line| format!("строка {line}\n")).collect();
    both_reviewed_with(&tail, |h, _| {
        let area = h.text_area("a.txt");
        let area_left = h.exec.views().place(&area).unwrap().1.rect.x;
        let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        let has_fold = words(h, &area)
            .iter()
            .any(|word| word.ends_with("без изменений"));
        assert!(has_fold, "{:?}", words(h, &area));
        let above_fold = viewport.rows.last().unwrap().line;
        let gaps = [0, above_fold].map(|line| {
            h.exec.send(TextsMsg::MoveCaret {
                path: h.path("a.txt"),
                at: (line, 0).into(),
                cause: JumpCause::NoHistory,
            });
            h.wait(2000);
            h.settle();
            let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
            let row = viewport.rows.iter().find(|row| row.line == line).unwrap();
            let text_end = viewport.grid.gutter + row.laid_line.width();
            let rows = h.rows(&area);
            let note = rows
                .iter()
                .find(|(_, word)| word.contains(", ") && word.contains("ва"));
            let note = note.unwrap_or_else(|| panic!("{line}: {rows:?}")).0;

            note.x - area_left - f64::from(text_end)
        });
        assert!((gaps[0] - gaps[1]).abs() < 1.0, "{gaps:?}");
    });
}

#[test]
fn old_author_opens_the_history_of_the_removed_line() {
    both_reviewed(|h, _| {
        press(h, "Ctrl+Alt+A");
        let y = h.label(&h.text_area("a.txt"), "два Петра").y;
        let x = h.label(&column(h), "П. Орлов").x;
        h.exec.move_pointer(Point { x, y });
        let spot = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
        assert_eq!(spot, Some((column(h), HitSpot::BlamedOldLine(1))));
        h.click_at(Point { x, y }, Button::Left);
        h.settle();
        let page = page(h);
        assert!(has(h, &page, "История строки 2"), "{:?}", words(h, &page));
        assert!(has(h, &page, "вторая строка") && has(h, &page, "начало"));
        assert!(!has(h, &page, "правка"), "коммита запроса у неё нет");
    });
}

#[test]
fn old_side_of_a_request_is_blamed_once() {
    both_reviewed(|h, base| {
        assert_eq!(blame_count(h, base), 1);
        let text = h.text_area("a.txt");
        for line in ["один", "два Петра", "четыре", "пять", "два Анны"]
        {
            hover(h, &text, line);
        }
        for key in ["Down", "Up", "End", "F7", "Ctrl+Alt+A", "Ctrl+Alt+A"] {
            press(h, key);
        }
        h.type_in("x");
        h.settle();
        press(h, "Ctrl+Z");
        // Перемена в `.git` прежнего коммита не меняет.
        refresh(h);
        assert_eq!(blame_count(h, base), 1, "курсор, правки и колонка");
        h.close("a.txt");
        h.open("a.txt", false);
        h.settle();
        assert_eq!(blame_count(h, base), 1, "закрыли и открыли снова");
        hover(h, &text, "два Петра");
        assert!(has(h, &text, "Пётр Орлов, "));
    });
}

/// Ответ об авторах пропал вместе с паникой: их спрашивают заново.
#[test]
fn lost_answer_about_the_old_authors_is_asked_again() {
    for component in [ComponentId::Changes, ComponentId::Diffs] {
        let mut h = two_authors(false);
        // Первым запрос показывает этот файл, поэтому об авторах `a.txt` ещё не спрашивали.
        write(&h, "0.txt", OLD);
        commit(&h, "Мария Котова", "ещё файл");
        let base = head(&h);
        write(&h, "a.txt", NEW);
        let is_request = component == ComponentId::Changes;
        if is_request {
            write(&h, "0.txt", NEW);
            commit(&h, "Анна Белова", "правка");
        }
        h.begin();
        match is_request {
            true => open_review(&mut h, &base),
            false => refresh(&mut h),
        }
        match is_request {
            true => h.ask_open("a.txt", false),
            false => h.exec.send(DiffsMsg::Compare(CompareRequest {
                source: ComparedSource::WorkingCopy,
                file: None,
                start_at: StartAt::First,
                keeps_focus: false,
            })),
        }
        let blame_work = super::resets::hold(&mut h, "old blame");
        h.panic_at(component, ComponentCall::Handle, 0);
        let finished_blame = blame_work.run(&*h.system);
        h.exec.work_finished(finished_blame);
        h.receive_all();
        h.assert_panicked();
        h.settle();
        let area = match is_request {
            true => h.text_area("a.txt"),
            false => page(&h),
        };
        hover(&mut h, &area, "два Петра");
        assert!(has(&h, &area, "Пётр Орлов, "), "{:?}", words(&h, &area));
    }
}

#[test]
fn uncommitted_comparison_names_the_authors_of_the_last_commit() {
    both_uncommitted(|h| {
        let page = page(h);
        assert!(!has(h, &page, "Пётр Орлов, "));
        hover(h, &page, "два Петра");
        assert!(has(h, &page, "Пётр Орлов, "), "{:?}", words(h, &page));
        assert!(has(h, &page, t(UiText::RevertChange)), "кнопка на месте");
        hover(h, &page, "два Анны");
        assert!(!has(h, &page, "Пётр Орлов, "));
        let old_x = h.label(&page, "один").x;
        press(h, "Ctrl+Alt+A");
        assert!(h.label(&page, "один").x > old_x, "колонка подвинула строки");
        for (line, author) in [
            ("один", Some("М. Котова")),
            ("два Петра", Some("П. Орлов")),
            ("два Анны", None),
            ("четыре", Some("М. Котова")),
        ] {
            let label = author_beside(h, &page, &page, line);
            assert_eq!(label.as_deref(), author, "{line}");
        }
        assert_eq!(blame_count(h, &head(h)), 1);
        // Откат и его отмена меняют сравнение, но не прежнюю версию.
        write(h, "a.txt", BASE);
        h.watched(&["a.txt"]);
        h.settle();
        write(h, "a.txt", NEW);
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!(blame_count(h, &head(h)), 1);
        let label = author_beside(h, &page, &page, "два Петра");
        assert_eq!(label.as_deref(), Some("П. Орлов"));
        press(h, "Ctrl+Alt+A");
        assert_eq!(h.label(&page, "один").x, old_x);
    });
}

#[test]
fn author_in_the_comparison_has_a_tooltip_and_opens_the_history() {
    both_uncommitted(|h| {
        press(h, "Ctrl+Alt+A");
        let area = page(h);
        let at = h.label(&area, "П. Орлов");
        // Под последней строкой авторов нет.
        h.exec.move_pointer(Point {
            y: at.y + 10.0 * DEFAULT_STYLE.line() as f64,
            ..at
        });
        let spot = h.see::<PointerTarget>(&()).unwrap().hovered.as_ref();
        assert_eq!(spot.map(|(_, spot)| *spot), Some(HitSpot::Unnamed));
        h.exec.move_pointer(at);
        h.advance_and_wake(TOOLTIP_DELAY);
        let tooltip = format!("{:?}", h.see::<Tooltip>(&()));
        assert!(tooltip.contains("Пётр Орлов, "), "{tooltip}");
        assert!(tooltip.contains("· вторая строка"), "{tooltip}");
        h.click_at(at, Button::Left);
        h.settle();
        let history = page(h);
        assert!(has(h, &history, "История строки 2"));
        assert!(has(h, &history, "вторая строка"));
    });
}

/// Коммит не меняется, поэтому и после перемены в `.git` новой вкладке хватает прежнего ответа.
#[test]
fn reopened_comparison_does_not_run_git_again() {
    both_uncommitted(|h| {
        h.watched(&[".git/index"]);
        h.settle();
        compare(h, ComparedSource::WorkingCopy);
        assert_eq!(blame_count(h, &head(h)), 1);
        let page = page(h);
        hover(h, &page, "два Петра");
        assert!(has(h, &page, "Пётр Орлов, "), "{:?}", words(h, &page));
    });
}

/// У двух коммитов обе версии записаны: у каждой строки свой автор.
#[test]
fn two_commits_name_the_authors_of_both_versions() {
    for is_order_reversed in [false, true] {
        let mut h = two_authors(is_order_reversed);
        let old = head(&h);
        write(&h, "a.txt", NEW);
        commit(&h, "Анна Белова", "правка");
        h.begin();
        let new = git_output(&h, &["rev-parse", "HEAD"]);
        let source = ComparedSource::Commits {
            old: Some(old.clone()),
            new: new.clone(),
        };
        compare(&mut h, source);
        assert_eq!((blame_count(&h, &old), blame_count(&h, &new)), (1, 0));
        press(&mut h, "Ctrl+Alt+A");
        let page = page(&h);
        for (line, author) in [("два Петра", "П. Орлов"), ("два Анны", "А. Белова")]
        {
            let label = author_beside(&h, &page, &page, line);
            assert_eq!(label.as_deref(), Some(author), "{line}");
        }
        assert_eq!((blame_count(&h, &old), blame_count(&h, &new)), (1, 1));
        h.check();
    }
}

#[test]
fn new_file_has_no_old_authors_to_ask() {
    let mut h = two_authors(false);
    write(&h, "b.txt", "новый\n");
    h.begin();
    refresh(&mut h);
    compare(&mut h, ComparedSource::WorkingCopy);
    press(&mut h, "Ctrl+Alt+A");
    assert!(has(&h, &page(&h), "новый"), "{:?}", words(&h, &page(&h)));
    let is_blame = |call: &String| call.starts_with("blame");
    assert_eq!(
        h.git(|git| git.calls.iter().filter(|it| is_blame(it)).count()),
        0
    );
}
