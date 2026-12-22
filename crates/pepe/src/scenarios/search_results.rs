//! Найденное: место в пути поиска файла, Shift-нажатие, regex, замена в кодировке, цвета,
//! сводка, отмена в поле, смена проекта.

use std::fs;

use pepe_lib::{
    files::disk::encodings::tests::{SAMPLE, encoded},
    search::project_search::LINES,
};
use pepe_ui::{
    draw::{Item, parts::Tone},
    text::{Phrase, UiText, t},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{ComponentId, input::Button, view::Project},
    search::view::{INPUT_LINE, SearchKind, TYPING_DELAY},
    texts::view::{Caret, Decorations},
};

/// Курсор текста.
fn caret(h: &Harness, name: &str) -> (usize, usize) {
    let position = h.see::<Caret>(&h.path(name)).unwrap().position;

    (position.line, position.column)
}

/// Подсвеченные вхождения.
fn marks(h: &Harness, name: &str) -> Vec<(usize, usize, usize)> {
    let decor = h.see::<Decorations>(&(ComponentId::Search, h.path(name)));

    decor.map_or(Vec::new(), |decor| decor.search_matches.to_vec())
}

/// Надписи строки или окошка поиска.
fn words(h: &Harness) -> Vec<String> {
    let drawn = h.exec.drawn(&INPUT_LINE).next();
    let texts = drawn.map(|list| list.texts().into_iter().map(|it| it.text.to_owned()));

    texts.map_or(Vec::new(), Iterator::collect)
}

fn says(h: &Harness, text: &str) -> bool {
    words(h).iter().any(|it| it == text)
}

/// Поиск файла с набранным `typed`, Enter.
fn jump(h: &mut Harness, typed: &str) {
    h.key("Ctrl+Shift+N");
    h.type_in(typed);
    h.work();
    h.key("Enter");
    h.work();
}

/// Место в открытом файле - в истории переходов; колонка и строка за концом - у края.
#[test]
fn place_in_the_open_file_is_in_the_history_and_stops_at_the_edge() {
    in_both_orders(&[("a.txt", "one\ntwo\nthree\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+N");
        h.type_in("a.txt:2:3");
        h.work();
        assert!(says(h, ":2:3"), "{:?}", words(h));
        h.key("Enter");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(caret(h, "a.txt"), (1, 2));
        h.key("Alt+Left");
        h.settle();
        assert_eq!(caret(h, "a.txt"), (0, 0));
        jump(h, "a.txt:1:99");
        assert_eq!(caret(h, "a.txt"), (0, 3));
        jump(h, "a.txt:99");
        assert_eq!(caret(h, "a.txt").0, 3);
    });
}

/// Нажатие с Shift по строке списка поиска файла открывает его рядом и закрывает строку.
#[test]
fn shift_press_in_the_file_list_opens_aside_and_closes_the_line() {
    in_both_orders(&[("a.txt", "a"), ("b.txt", "b")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+N");
        h.work();
        let at = h.label(&INPUT_LINE, "b.txt");
        h.hold("Shift");
        h.click_at(at, Button::Left);
        h.hold("");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "*a.txt|!*b.txt");
    });
}

/// Выключенный regex снимает ошибку шаблона и ищет тот же текст как есть.
#[test]
fn regex_switched_off_drops_the_error_and_finds_the_text_as_is() {
    in_both_orders(&[("a.txt", "a(b\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+F");
        h.key("Alt+R");
        h.type_in("a(b");
        h.work();
        let bad = h
            .prompt()
            .unwrap()
            .pattern_error
            .clone()
            .expect("ошибка шаблона");
        assert!(says(h, &bad), "{bad} {:?}", words(h));
        assert_eq!(marks(h, "a.txt"), []);
        h.key("Alt+R");
        h.work();
        assert_eq!(h.prompt().unwrap().pattern_error, None);
        assert!(!says(h, &bad));
        assert_eq!(marks(h, "a.txt"), [(0, 0, 3)]);
    });
}

/// Замена по проекту `with` вместо `what`, заменить все.
fn swap(h: &mut Harness, what: &str, with: &str) {
    h.key("Ctrl+Shift+R");
    h.key("Ctrl+A");
    h.type_in(with);
    h.key("Tab");
    h.key("Ctrl+A");
    h.type_in(what);
    h.advance_and_wake(TYPING_DELAY);
    h.work();
    assert_eq!(h.prompt().unwrap().rows.unwrap().count, 2, "{:?}", words(h));
    h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
    h.settle();
}

/// Закрытый файл не в UTF-8 пишется в своей кодировке; символ, которого в ней нет, файл не
/// трогает, и отказ сказан. Первым в списке - открытый файл: предпросмотр стоит на нём.
#[test]
fn closed_file_not_in_utf8_is_written_in_its_encoding_or_left_alone() {
    in_both_orders(&[("a.txt", "булок\n")], |h| {
        let cp1251 = pepe_core::FileEncoding::named("windows-1251").unwrap();
        let encoded = |text: &str| encoded(text, cp1251);
        fs::write(h.path("z.txt"), encoded(SAMPLE)).unwrap();
        h.open("a.txt", false);
        swap(h, "булок", "中");
        assert_eq!(fs::read(h.path("z.txt")).unwrap(), encoded(SAMPLE));
        assert_eq!(h.text("z.txt"), "<закрыт>");
        let notice = h.notice();
        let refused = |(said, tone): (&str, Tone)| said.contains("z.txt") && tone == Tone::Error;
        assert!(notice.is_some_and(refused), "{notice:?}");
        h.key("Esc");
        h.open("a.txt", false);
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.txt"), "булок\n");
        swap(h, "булок", "пирожков");
        let swapped = SAMPLE.replace("булок", "пирожков");
        assert_eq!(fs::read(h.path("z.txt")).unwrap(), encoded(&swapped));
    });
}

/// Цветна ли каждая нарисованная строка `text` окошка.
fn tints(h: &Harness, text: &str) -> Vec<bool> {
    let drawn = h.exec.drawn(&INPUT_LINE).next().unwrap().items();
    let tints = drawn.iter().filter_map(|item| match item {
        Item::Text {
            line,
            tint: Some(tint),
            ..
        } if line.text() == text => Some(!tint.spans.is_empty()),
        _ => None,
    });

    tints.collect()
}

/// Строка чистой вкладки красится её цветами сразу; правленой - цветами файла с диска.
#[test]
fn found_line_of_a_clean_tab_is_coloured_at_once_and_of_an_edited_one_from_the_disk() {
    in_both_orders(&[("a.rs", "fn foo() {}\n"), ("c.txt", "shown\n")], |h| {
        h.open("a.rs", false);
        h.open("c.txt", false);
        h.grep("foo");
        assert_eq!(tints(h, "fn foo() {}"), [true], "цвета вкладки");
        h.key("Esc");
        h.work();
        h.open("a.rs", false);
        h.type_in("// ");
        h.settle();
        assert!(h.dirty("a.rs"));
        h.open("c.txt", false);
        h.parsed();
        h.grep("fn");
        assert_eq!(
            tints(h, "fn foo() {}"),
            [false],
            "строки вкладки не те, что на диске"
        );
        h.work();
        assert_eq!(tints(h, "fn foo() {}"), [true]);
        assert!(h.parsed().contains(&"a.rs".to_owned()));
    });
}

/// Список, обрезанный по пределу, - с "+" в сводке; пока поиск идёт - "поиск…".
#[test]
fn cut_list_is_reported_with_a_plus_and_the_search_in_progress_too() {
    let many = "x\n".repeat(LINES + 1);
    in_both_orders(&[("a.txt", &many), ("c.txt", "shown\n")], |h| {
        h.open("c.txt", false);
        h.key("Ctrl+Shift+F");
        h.type_in("x");
        h.advance_and_wake(TYPING_DELAY);
        assert!(says(h, t(UiText::Searching)), "{:?}", words(h));
        h.work();
        let rows = h.prompt().unwrap().rows.unwrap();
        let status = Phrase::MatchesInFiles {
            matches: rows.count,
            more: true,
            files: 1,
        };
        assert_eq!(rows.count, LINES);
        assert!(says(h, &status.to_string()), "{:?}", words(h));
    });
}

/// Отмена в строке поиска отменяет набор в поле и не уходит в правки вкладки; повтор - тоже в
/// поле.
#[test]
fn undo_in_the_search_line_leaves_the_edited_tab_alone() {
    in_both_orders(&[("a.rs", "a\n")], |h| {
        h.open("a.rs", false);
        h.key("b");
        h.key("Ctrl+F");
        h.key("x");
        h.work();
        h.key("Ctrl+Z");
        h.work();
        assert_eq!(h.prompt().unwrap().text, "");
        h.key("Ctrl+Z");
        h.work();
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("ba\n".into(), true));
        assert!(h.prompt().is_some());
        h.key("Ctrl+Y");
        h.work();
        assert_eq!(h.prompt().unwrap().text, "x");
        assert_eq!(h.text("a.rs"), "ba\n");
    });
}

/// Смена проекта закрывает строку поиска; список файлов прежнего проекта, дочитанный после
/// смены, отброшен, список нового - его файлы.
#[test]
fn project_switch_drops_the_search_and_the_late_files_of_the_former_project() {
    let files = [("a.txt", "foo"), ("src/c.txt", "foo"), ("src/d.txt", "d")];
    in_both_orders(&files, |h| {
        h.grep("foo");
        h.work();
        h.key("Esc");
        h.key("Ctrl+Shift+N");
        let late = h.run_works();
        let root = h.path("src");
        h.exec.set_project(root.clone());
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert!(h.prompt().is_none());
        h.finish(late);
        h.settle();
        assert!(h.prompt().is_none());
        h.key("Ctrl+Shift+N");
        h.work();
        assert_eq!(h.prompt().unwrap().kind, SearchKind::File);
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 2, "{:?}", words(h));
        assert!(!says(h, "a.txt"), "{:?}", words(h));
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        assert_eq!(
            h.prompt().unwrap().rows.unwrap().count,
            0,
            "найденное забыто"
        );
    });
}
