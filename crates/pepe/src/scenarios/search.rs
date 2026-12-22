//! Поиск: в тексте, файла по имени, по проекту; замена.

use std::time::Duration;

use pepe_core::TextPosition;
use pepe_ui::{
    draw::{
        Item,
        parts::{FinderSpot, Tone},
    },
    text::{Phrase, UiText, t},
};

use super::{
    harness::{self, Harness, in_both_orders},
    panics::panic_at_every_point_in,
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, DOUBLE_CLICK_TIME, HitSpot, KeyAction, TooltipText},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget, Rect, Tooltip, WorkIndicators},
        work::WorkIndicator,
    },
    panes::view::{ShownFiles, text_area},
    search::view::{INPUT_LINE, SearchKind, TYPING_DELAY},
    texts::{
        msg::TextsMsg,
        view::{Caret, Decorations, Text, Viewport, search_preview_text},
    },
};

const FOO: &[(&str, &str)] = &[("a.txt", "x foo\nFoo foobar\n\nfoo\n"), ("b.txt", "beta\n")];

/// Главное выделение или курсор текста.
fn caret(h: &Harness, name: &str) -> ((usize, usize), (usize, usize)) {
    let caret = h.see::<Caret>(&h.path(name)).unwrap();
    let at = |at: TextPosition| (at.line, at.column);
    let (from, to) = caret.selection.unwrap_or((caret.position, caret.position));

    (at(from), at(to))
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

fn searching(h: &Harness) -> bool {
    let indicators = h.see::<WorkIndicators>(&()).unwrap();

    indicators
        .iter()
        .any(|(indicator, _)| *indicator == WorkIndicator::Searching)
}

fn peek(h: &Harness) -> Option<String> {
    let path = search_preview_text(&h.exec.views())?;

    Some(path.file_name()?.to_string_lossy().into_owned())
}

fn find(h: &mut Harness, text: &str) {
    h.key("Ctrl+F");
    h.type_in(text);
    h.work();
}

/// Часть окошка с подсказкой `name`: кнопка-значок.
fn button(h: &mut Harness, name: &str) -> Point {
    let place = place_of(&h.exec, &INPUT_LINE).unwrap();
    let mut y = place.y + 8.0;
    while y < place.y + place.height {
        let mut x = place.x;
        while x < place.x + place.width {
            let at = Point { x, y };
            h.exec.move_pointer(at);
            let tip = h.see::<Tooltip>(&()).cloned().flatten();
            if tip.is_some_and(
                |tip| matches!(tip.text, TooltipText::Button { name: it, .. } if it == name),
            ) {
                return at;
            }
            x += 6.0;
        }
        y += 10.0;
    }

    panic!("кнопки {name} нет")
}

// В тексте.

#[test]
fn typed_selects_the_nearest_and_steps_go_in_a_circle() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        h.click(&h.text_area("a.txt"), 1, 4);
        find(h, "foo");
        assert_eq!(
            marks(h, "a.txt"),
            [(0, 2, 5), (1, 0, 3), (1, 4, 7), (3, 0, 3)]
        );
        assert_eq!(caret(h, "a.txt"), ((1, 4), (1, 7)), "ближайшее от курсора");
        assert!(says(h, "3 из 4"), "{:?}", words(h));
        h.key("Enter");
        assert_eq!(caret(h, "a.txt").0, (3, 0));
        h.key("Down");
        assert_eq!(caret(h, "a.txt").0, (0, 2), "по кругу");
        for (key, at) in [
            ("Shift+Enter", (3, 0)),
            ("Up", (1, 4)),
            ("Shift+F3", (1, 0)),
            ("F3", (1, 4)),
        ] {
            h.key(key);
            assert_eq!(caret(h, "a.txt").0, at, "{key}");
        }
        assert_eq!(h.focus(), INPUT_LINE);
        h.click(&h.text_area("a.txt"), 2, 0);
        assert!(says(h, "4"), "не выделено ни одно");
        h.key("Esc");
        assert_eq!(marks(h, "a.txt"), []);
    });
}

#[test]
fn answer_to_the_former_search_is_not_shown() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+F");
        h.key("x");
        assert!(searching(h));
        let former = h.run_works();
        h.key("Backspace");
        assert!(!searching(h), "искать нечего");
        h.type_in("foob");
        h.finish(former);
        assert_eq!((marks(h, "a.txt"), caret(h, "a.txt").0), (vec![], (0, 0)));
        assert!(searching(h));
        h.work();
        assert_eq!(marks(h, "a.txt"), [(1, 4, 8)]);
        assert!(!searching(h));
        h.key("a");
        let late = h.run_works();
        h.key("Esc");
        assert!(!searching(h), "закрыта - не ищет");
        h.finish(late);
        assert_eq!((marks(h, "a.txt"), caret(h, "a.txt").0), (vec![], (1, 4)));
    });
}

#[test]
fn selected_word_is_searched_and_the_former_text_stays_without_it() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        let at = h.at(&h.text_area("a.txt"), 1, 5);
        h.click_times(at, Button::Left, 2);
        h.key("Ctrl+F");
        h.work();
        assert_eq!(h.prompt().unwrap().text, "foobar");
        h.focus_text_below("a.txt");
        h.key("Ctrl+R");
        let line = h.prompt().unwrap();
        assert_eq!(
            (&*line.text, line.replacement.as_deref()),
            ("foobar", Some(""))
        );
        assert!(line.replace_focused, "клавиши - пустому полю замены");
        h.type_in("bar");
        h.key("Tab");
        assert!(!h.prompt().unwrap().replace_focused);
        for key in ["Ctrl+R", "Ctrl+F"] {
            h.focus_text_below("a.txt");
            h.key(key);
            let line = h.prompt().unwrap();
            assert_eq!(
                (&*line.text, line.replacement.as_deref()),
                ("foobar", Some("bar")),
                "{key}"
            );
            assert!(!line.replace_focused, "{key}");
        }
        h.key("Ctrl+R");
        assert_eq!(
            h.prompt().unwrap().replacement,
            None,
            "из поля - закрывает поле замены"
        );
        h.key("Esc");
        // Выделенное в две строки не ищется.
        h.click(&h.text_area("a.txt"), 0, 0);
        h.key("Shift+Down");
        h.key("Ctrl+F");
        assert_eq!(h.prompt().unwrap().text, "");
    });
}

#[test]
fn switches_are_one_for_all_searches_and_a_bad_pattern_is_reported() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        find(h, "foo");
        h.key("Alt+C");
        h.work();
        assert_eq!(marks(h, "a.txt"), [(0, 2, 5), (1, 4, 7), (3, 0, 3)]);
        h.key("Alt+W");
        h.work();
        assert_eq!(marks(h, "a.txt"), [(0, 2, 5), (3, 0, 3)]);
        h.key("Alt+R");
        h.key("(");
        h.work();
        assert_eq!(marks(h, "a.txt"), []);
        let bad = h.prompt().unwrap().pattern_error.clone().unwrap();
        assert!(says(h, &bad), "{bad} {:?}", words(h));
        h.key("F3");
        h.key("Ctrl+Shift+F");
        assert_eq!(h.prompt().unwrap().switches, [true, true, true]);
        h.key("Alt+W");
        h.key("Esc");
        h.key("Ctrl+F");
        assert_eq!(h.prompt().unwrap().switches, [true, false, true]);
        let at = button(h, t(UiText::RegexSwitch));
        h.click_at(at, Button::Left);
        assert_eq!(h.prompt().unwrap().switches, [true, false, false]);
    });
}

#[test]
fn edit_of_the_text_searches_again_and_leaves_the_selection() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        find(h, "foo");
        h.focus_text_below("a.txt");
        h.type_in("foo");
        h.work();
        assert_eq!(marks(h, "a.txt").len(), 5);
        assert_eq!(caret(h, "a.txt"), ((0, 3), (0, 3)));
        h.change_on_disk("b.txt", "foo\n");
        assert_eq!(marks(h, "a.txt").len(), 5);
        // Показан другой файл: искали не в нём.
        h.open("b.txt", false);
        assert!(h.prompt().is_none());
    });
}

#[test]
fn replace_swaps_the_selected_and_goes_to_the_next() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+R");
        h.key("Tab");
        h.type_in("foo");
        h.work();
        h.key("Tab");
        h.type_in("bar");
        h.key("Enter");
        assert_eq!(h.text("a.txt"), "x bar\nFoo foobar\n\nfoo\n");
        // Найденное устарело: пока не найдено заново, замены нет.
        h.key("Enter");
        assert_eq!(h.text("a.txt"), "x bar\nFoo foobar\n\nfoo\n");
        h.work();
        assert_eq!(caret(h, "a.txt"), ((1, 0), (1, 3)));
        h.focus_text_below("a.txt");
        let replace = h.label(&INPUT_LINE, t(UiText::Replace));
        h.click_at(replace, Button::Left);
        assert_eq!(h.text("a.txt"), "x bar\nFoo foobar\n\nfoo\n", "не выделено");
        assert_eq!(caret(h, "a.txt"), ((1, 0), (1, 3)), "по кругу");
        h.click_at(replace, Button::Left);
        h.work();
        assert_eq!(h.text("a.txt"), "x bar\nbar foobar\n\nfoo\n");
        assert_eq!(h.focus(), h.text_area("a.txt"), "кнопка клавиш не берёт");
    });
}

#[test]
fn replace_all_is_one_undo_step_and_says_how_many() {
    in_both_orders(&[("a.txt", "a1 a2\nb\na3\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+R");
        h.type_in("<a$1>");
        h.key("Tab");
        h.key("Alt+R");
        h.type_in("a(\\d)");
        h.work();
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        assert_eq!(h.text("a.txt"), "<a1> <a2>\nb\n<a3>\n");
        h.work();
        let said = Phrase::Replaced { count: 3, files: 1 }.to_string();
        assert_eq!(h.notice(), Some((&*said, Tone::Done)));
        assert_eq!(marks(h, "a.txt").len(), 3, "ищется и в заменённом");
        h.focus_text_below("a.txt");
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.txt"), "a1 a2\nb\na3\n");
    });
}

/// Текст правили, а найденное ещё прежнее: замена всех ждёт нового поиска.
#[test]
fn replace_all_waits_for_the_search_of_the_edited_text() {
    in_both_orders(&[("a.txt", "foo\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+R");
        h.type_in("bar");
        h.key("Tab");
        h.type_in("foo");
        h.work();
        h.focus_text_below("a.txt");
        h.type_in("foo ");
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        assert_eq!(h.text("a.txt"), "foo foo\n");
        h.work();
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        assert_eq!(h.text("a.txt"), "bar bar\n");
    });
}

/// Под вопросом о диске текст не правится: отказанная замена не сходит за сделанную.
#[test]
fn refused_replace_says_nothing_and_moves_nothing() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        h.key("y");
        h.key("Ctrl+R");
        h.key("Tab");
        h.type_in("foo");
        h.work();
        h.change_on_disk("a.txt", "чужое\n");
        assert_eq!(h.questions(), 1);
        let before = (h.text("a.txt"), caret(h, "a.txt"));
        h.exec
            .send(crate::search::msg::SearchMsg::Step { back: false });
        h.exec
            .send(crate::search::msg::SearchMsg::Step { back: true });
        let all = h.label(&INPUT_LINE, t(UiText::ReplaceAll));
        h.exec.press(all, Button::Left);
        h.work();
        assert_eq!((h.text("a.txt"), caret(h, "a.txt")), before);
        assert_ne!(h.notice().map(|it| it.1), Some(Tone::Done));
    });
}

#[test]
fn alt_enter_puts_a_caret_on_every_match_and_closes_the_line() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        h.click(&h.text_area("a.txt"), 1, 4);
        find(h, "foo");
        h.key("Alt+Enter");
        assert!(h.prompt().is_none());
        let view = h.see::<Caret>(&h.path("a.txt")).unwrap();
        assert_eq!((view.carets.len(), view.position.line), (4, 1));
        assert_eq!(caret(h, "a.txt").0, (1, 4), "главный - ближайший");
        h.key("z");
        assert_eq!(h.text("a.txt"), "x z\nz zbar\n\nz\n");
    });
}

#[test]
fn buttons_of_the_line_leave_the_keys_and_the_wheel_goes_to_the_text() {
    let long = "foo\n".repeat(200);
    in_both_orders(&[("a.txt", &long)], |h| {
        h.open("a.txt", false);
        find(h, "foo");
        let text = h.text_area("a.txt");
        h.click(&text, 2, 5);
        for (name, line) in [
            (KeyAction::FindNext.name(), 3),
            (KeyAction::FindPrev.name(), 2),
            (KeyAction::FindPrev.name(), 1),
        ] {
            let at = button(h, name);
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
            h.click_at(at, Button::Left);
            assert_eq!(
                (caret(h, "a.txt").0.0, h.focus()),
                (line, text.clone()),
                "{name}"
            );
        }
        let expand = button(h, t(UiText::ReplaceRow));
        h.click_at(expand, Button::Left);
        assert_eq!(h.prompt().unwrap().replacement.as_deref(), Some(""));
        h.wheel(expand, 1.0);
        h.advance_and_wake(Duration::from_secs(2));
        assert_eq!(h.see::<Viewport>(&h.path("a.txt")).unwrap().top, 3.0);
        // Поле берёт фокус, кнопка закрытия закрывает.
        h.click_label(&INPUT_LINE, "foo");
        assert_eq!(h.focus(), INPUT_LINE);
        h.type_in("!");
        h.work();
        let next = button(h, KeyAction::FindNext.name());
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default, "идти некуда");
        h.click_at(next, Button::Left);
        let close = button(h, t(UiText::CloseFind));
        h.click_at(close, Button::Left);
        assert!(h.prompt().is_none());
    });
}

#[test]
fn nothing_is_searched_where_there_is_no_text() {
    in_both_orders(FOO, |h| {
        h.key("Ctrl+F");
        assert!(h.prompt().is_none(), "ничего не открыто");
        std::fs::write(h.path("a.bin"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("a.bin", false);
        h.key("Ctrl+F");
        assert!(h.prompt().is_none(), "не текст");
        h.grep("beta");
        h.work();
        h.key("Ctrl+F");
        assert!(h.prompt().is_none(), "окошко закрыто, а искать не в чем");
    });
}

// Файл по имени.

const TREE: &[(&str, &str)] = &[
    ("src/b.rs", "1\n2\n3\n4\n"),
    ("src/a.rs", "a\n"),
    ("lib/deep/a.rs", "a\n"),
    ("readme.md", "# r\n"),
];

#[test]
fn file_is_found_by_its_name_and_opened_at_the_place() {
    in_both_orders(TREE, |h| {
        h.key("Ctrl+Shift+N");
        assert!(says(h, t(UiText::ReadingFileList)), "{:?}", words(h));
        assert!(searching(h));
        h.work();
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 4);
        h.type_in("a.rs");
        h.work();
        let rows = h.prompt().unwrap().rows.unwrap();
        assert_eq!((rows.count, rows.selected), (2, 0));
        h.key("Down");
        h.key("Down");
        assert_eq!(h.prompt().unwrap().rows.unwrap().selected, 1);
        h.key("Ctrl+A");
        h.type_in("b.rs:3:1");
        h.work();
        assert!(says(h, ":3"), "{:?}", words(h));
        assert_eq!(
            h.prompt().unwrap().rows.unwrap().selected,
            0,
            "набрано другое"
        );
        h.key("Enter");
        assert!(h.prompt().is_none());
        h.work();
        assert_eq!(caret(h, "src/b.rs").0, (2, 0));
        // Чужой путь - по хвосту, рядом - с Shift.
        h.key("Ctrl+Shift+N");
        h.type_in("/var/www/deep/a.rs");
        h.work();
        h.key("Shift+Enter");
        h.work();
        assert_eq!(h.tabs(), "*b.rs|!*a.rs");
        assert_eq!(h.text("lib/deep/a.rs"), "a\n");
    });
}

#[test]
fn answers_about_files_come_only_to_the_open_line() {
    in_both_orders(TREE, |h| {
        h.key("Ctrl+Shift+N");
        h.work();
        h.key("a");
        let former = h.run_works();
        h.type_in(".rs");
        h.finish(former);
        assert_eq!(
            h.prompt().unwrap().rows.unwrap().count,
            4,
            "прежнего набора"
        );
        let late = h.run_works();
        h.key("Ctrl+Shift+N");
        assert!(h.prompt().is_none(), "своё сочетание закрывает");
        h.finish(late);
        assert!(h.prompt().is_none());
        // Enter в пустом списке ничего не открывает.
        h.key("Ctrl+Shift+N");
        h.type_in("zzzzzz");
        h.work();
        assert!(says(h, t(UiText::NothingFound)));
        h.key("Enter");
        assert_eq!(h.prompt().unwrap().kind, SearchKind::File);
    });
}

#[test]
fn files_changed_on_disk_are_listed_again_and_the_choice_stays() {
    in_both_orders(TREE, |h| {
        h.key("Ctrl+Shift+N");
        h.type_in("rs");
        h.work();
        h.key("Down");
        let label = |h: &Harness| h.prompt().unwrap().rows.unwrap();
        assert_eq!((label(h).count, label(h).selected), (3, 1));
        let selected = words(h);
        std::fs::write(h.path("rs"), "").unwrap();
        h.watched(&["rs"]);
        h.work();
        assert_eq!(label(h).count, 4);
        assert_eq!(label(h).selected, 2, "{selected:?} {:?}", words(h));
        h.key("Esc");
        h.walks();
        h.watched(&["rs"]);
        h.work();
        assert_eq!(h.walks().0, 0, "строка закрыта");
    });
}

#[test]
fn panicked_or_cut_walk_is_survived() {
    in_both_orders(TREE, |h| {
        h.truncate_scans();
        h.key("Ctrl+Shift+N");
        h.work();
        let said = Phrase::WalkLimit(pepe_lib::search::files::MAX_FILES).to_string();
        assert_eq!(h.notice().map(|it| it.0), Some(&*said));
        std::fs::write(h.path("упадёт.txt"), "").unwrap();
        h.watched(&["упадёт.txt"]);
        h.work();
        assert!(!searching(h));
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 0);
        std::fs::remove_file(h.path("упадёт.txt")).unwrap();
        h.watched(&["упадёт.txt"]);
        h.work();
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 4);
    });
}

#[test]
fn list_of_files_is_pressed_and_rolled_over_the_whole_pane() {
    let names: Vec<String> = (0..40).map(|at| format!("имя-{at:02}.txt")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, "текст\n")).collect();
    in_both_orders(&files, |h| {
        h.open("имя-00.txt", false);
        h.key("Ctrl+Shift+N");
        h.work();
        let pane = place_of(&h.exec, &h.text_area("имя-00.txt")).unwrap();
        let beside = Point {
            x: pane.x + 3.0,
            y: pane.y + pane.height - 3.0,
        };
        h.wheel(beside, 1.0);
        h.advance_and_wake(Duration::from_secs(2));
        assert_eq!(h.prompt().unwrap().rows.unwrap().top, 3.0);
        assert_eq!(h.see::<Viewport>(&h.path("имя-00.txt")).unwrap().top, 0.0);
        h.exec.move_pointer(beside);
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Text,
            "текст под окошком живой"
        );
        let at = h.label(&INPUT_LINE, "имя-04.txt");
        h.exec.move_pointer(at);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(at, Button::Left);
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "!имя-00.txt *имя-04.txt|");
    });
}

// По проекту.

const PROJECT: &[(&str, &str)] = &[
    ("a.txt", "foo one\nsecond\nthird foo\n"),
    ("b.txt", "nothing\nfoo two\n"),
    ("c.txt", "shown\n"),
];

fn selected_row(h: &Harness) -> (usize, usize) {
    let rows = h.prompt().unwrap().rows.unwrap();

    (rows.count, rows.selected)
}

#[test]
fn project_is_searched_once_after_a_pause() {
    in_both_orders(PROJECT, |h| {
        h.open("c.txt", false);
        h.key("Ctrl+Shift+F");
        assert!(says(h, t(UiText::WhatToSearch)), "{:?}", words(h));
        h.walks();
        let step = Duration::from_millis(100);
        for key in ["f", "o", "o"] {
            h.key(key);
            h.advance_and_wake(step);
            h.work();
        }
        assert_eq!(h.walks().1, 0, "набирают");
        assert!(says(h, t(UiText::Searching)));
        h.advance_and_wake(TYPING_DELAY - step);
        h.work();
        assert_eq!(h.walks().1, 1);
        assert_eq!(selected_row(h), (3, 0));
        for text in ["a.txt", "b.txt", "foo one", "third foo", "foo two"] {
            assert!(says(h, text), "{text} {:?}", words(h));
        }
        assert_eq!(peek(h).as_deref(), Some("a.txt"));
        assert_eq!(caret(h, "a.txt"), ((0, 0), (0, 3)));
        h.key("Down");
        assert_eq!((selected_row(h), caret(h, "a.txt").0), ((3, 1), (2, 6)));
        h.key("Down");
        h.work();
        assert_eq!(
            (peek(h).as_deref(), caret(h, "b.txt").0),
            (Some("b.txt"), (1, 0))
        );
        assert_eq!(h.text("a.txt"), "<закрыт>", "открыт был ради предпросмотра");
        h.key("Enter");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "!c.txt *b.txt|");
        assert_eq!(caret(h, "b.txt"), ((1, 0), (1, 0)));
    });
}

#[test]
fn window_opens_with_the_former_list_until_the_disk_changes() {
    in_both_orders(PROJECT, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        h.key("Down");
        h.key("Esc");
        assert_eq!((h.text("a.txt"), peek(h)), ("<закрыт>".into(), None));
        h.walks();
        h.key("Ctrl+Shift+F");
        assert_eq!(
            (h.prompt().unwrap().text.as_str(), selected_row(h)),
            ("foo", (3, 1))
        );
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(h.walks().1, 0, "найденное то же");
        assert_eq!(peek(h).as_deref(), Some("a.txt"));
        // Другое искомое и снова прежнее: сохранённый ответ - сразу, свежий - следом.
        h.grep("third");
        h.work();
        assert_eq!(selected_row(h), (1, 0));
        h.key("Ctrl+A");
        h.type_in("foo");
        h.advance_and_wake(TYPING_DELAY);
        assert_eq!(selected_row(h), (3, 0), "сразу");
        h.key("Down");
        std::fs::write(h.path("d.txt"), "foo\n").unwrap();
        h.work();
        assert_eq!(selected_row(h), (4, 1), "выбор стоит");
        h.key("Esc");
        h.watched(&["d.txt"]);
        h.work();
        h.walks();
        h.key("Ctrl+Shift+F");
        assert_eq!(selected_row(h).0, 0, "диск менялся");
        h.advance_and_wake(TYPING_DELAY);
        assert_eq!(selected_row(h).0, 0, "сохранённого ответа нет");
        h.work();
        assert_eq!((h.walks().1, selected_row(h).0), (1, 4));
    });
}

#[test]
fn answer_to_the_former_project_search_is_dropped_and_its_work_too() {
    in_both_orders(PROJECT, |h| {
        h.open("c.txt", false);
        h.key("Ctrl+Shift+F");
        h.type_in("foo");
        h.advance_and_wake(TYPING_DELAY);
        let former = h.run_works();
        h.type_in(" two");
        h.finish(former);
        assert_eq!(selected_row(h).0, 0);
        h.advance_and_wake(TYPING_DELAY);
        // Отменённая работа бросается на полпути.
        let works = h.exec.take_works();
        assert_eq!(works.len(), 1);
        h.key("Esc");
        h.stale_searches();
        for work in works {
            let done = work.run(&*h.system);
            h.exec.work_finished(done);
        }
        assert_eq!(h.stale_searches(), 1);
        h.key("Ctrl+Shift+F");
        assert_eq!(selected_row(h).0, 0);
        h.advance_and_wake(TYPING_DELAY);
        assert_eq!(selected_row(h).0, 0, "брошенное не сохранено");
        h.work();
    });
}

#[test]
fn peek_is_the_text_itself() {
    let long: String = (0..100).map(|at| format!("строка {at}\n")).collect();
    in_both_orders(&[("a.txt", &long), ("c.txt", "shown\n")], |h| {
        h.open("c.txt", false);
        h.grep("строка 50");
        h.work();
        let area = h.text_area("a.txt");
        let view = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        let page = place_of(&h.exec, &area).unwrap().height / harness::ROW_HEIGHT;
        assert_eq!(
            view.top,
            50.0 - (page.floor() / 3.0).floor(),
            "в трети области"
        );
        // Строка статуса - о тексте перед пользователем.
        let status = AreaKey::new(ComponentId::Status, AreaId::Status);
        let path = |h: &Harness| h.rows(&status)[0].1.clone();
        assert_eq!(path(h), "a.txt");
        h.click(&area, 1, 0);
        assert_eq!(h.focus(), area);
        h.key("!");
        assert!(h.text("a.txt").contains('!'));
        h.key("Alt+C");
        assert_eq!(h.prompt().unwrap().switches, [false; 3], "клавиши у текста");
        h.key("PageDown");
        h.key("Esc");
        assert_eq!(
            (path(h), h.tabs()),
            ("c.txt".into(), "!*c.txt a.txt|".into())
        );
        assert!(h.dirty("a.txt"), "правленый остаётся вкладкой");
    });
}

/// Ctrl+F из предпросмотра берёт выделенное в нём.
#[test]
fn find_takes_the_selection_of_the_preview() {
    in_both_orders(PROJECT, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        h.key("Ctrl+F");
        let line = h.prompt().unwrap();
        assert_eq!(
            (line.kind, &*line.text),
            (SearchKind::Find, ""),
            "найденное выделил не он"
        );
        h.grep("foo");
        h.work();
        let at = h.at(&h.text_area("a.txt"), 1, 2);
        h.click_times(at, Button::Left, 2);
        h.key("Ctrl+F");
        let line = h.prompt().unwrap();
        assert_eq!((line.kind, &*line.text), (SearchKind::Find, "second"));
        assert_eq!(h.text("a.txt"), "<закрыт>");
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        h.work();
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(h.at(&h.text_area("a.txt"), 1, 2), Button::Left, 2);
        h.key("Ctrl+Shift+F");
        assert_eq!(h.focus(), INPUT_LINE);
        assert_eq!(h.prompt().unwrap().text, "second", "и поиск по проекту");
    });
}

#[test]
fn ctrl_press_in_the_preview_opens_its_file_for_good() {
    in_both_orders(PROJECT, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        let at = h.at(&h.text_area("a.txt"), 1, 3);
        h.hold("Ctrl");
        h.click_at(at, Button::Left);
        h.hold("");
        assert!(h.prompt().is_none());
        assert_eq!(
            (h.tabs(), caret(h, "a.txt").0),
            ("!c.txt *a.txt|".into(), (1, 3))
        );
        assert_eq!(h.focus(), h.text_area("a.txt"));
    });
}

#[test]
fn rows_are_selected_by_one_press_and_opened_by_two() {
    in_both_orders(PROJECT, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        let file = h.label(&INPUT_LINE, "b.txt");
        h.click_at(file, Button::Left);
        h.work();
        assert_eq!((selected_row(h).1, peek(h).as_deref()), (2, Some("b.txt")));
        h.click(&h.text_area("b.txt"), 0, 0);
        assert_eq!(h.focus(), h.text_area("b.txt"));
        h.click_label(&INPUT_LINE, t(UiText::ProjectSearch));
        assert_eq!(
            h.focus(),
            INPUT_LINE,
            "окошко берёт клавиши у предпросмотра"
        );
        h.click(&h.text_area("b.txt"), 0, 0);
        h.click_at(h.label(&INPUT_LINE, "third foo"), Button::Left);
        assert_eq!(
            (selected_row(h).1, h.focus()),
            (1, INPUT_LINE),
            "клавиши - строке"
        );
        h.work();
        h.hold("Shift");
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        // Имя файла и его первая найденная - одна и та же строка.
        h.click_times(file, Button::Left, 1);
        h.click_times(h.label(&INPUT_LINE, "foo two"), Button::Left, 1);
        h.hold("");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "*c.txt|!*b.txt");
    });
}

/// Мимо окошка поиска по проекту, под затемнением: наведения и колеса нет, правая кнопка - меню
/// текста под ним, окошко стоит; левая только закрывает окошко, текст не нажат.
#[test]
fn press_past_the_window_closes_it_and_presses_nothing_below() {
    let long = "shown\n".repeat(60);
    in_both_orders(&[("a.txt", "foo\n"), ("c.txt", &long)], |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        let pane = place_of(&h.exec, &h.text_area("c.txt")).unwrap();
        let beside = Point {
            x: pane.x + pane.width / 2.0,
            y: pane.y + 2.0 * harness::ROW_HEIGHT,
        };
        let window = place_of(&h.exec, &INPUT_LINE).unwrap();
        assert!(window.contains(beside));
        let edge = Point {
            x: pane.x + pane.width - 30.0,
            y: pane.y + 3.0,
        };
        h.exec.move_pointer(edge);
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Default,
            "под затемнением наведения нет"
        );
        h.wheel(edge, 1.0);
        h.advance_and_wake(Duration::from_secs(2));
        assert_eq!(h.see::<Viewport>(&h.path("c.txt")).unwrap().top, 0.0);
        h.click_at(edge, Button::Right);
        assert!(h.popup(AreaId::Menu), "меню текста");
        h.key("Esc");
        assert!(h.prompt().is_some(), "правая кнопка");
        let before = caret(h, "c.txt").0;
        let corner = Point {
            x: pane.x + 4.0,
            y: pane.y + pane.height - 6.0,
        };
        h.click_at(corner, Button::Left);
        assert!(h.prompt().is_none());
        assert_eq!(
            (h.focus(), caret(h, "c.txt").0),
            (h.text_area("c.txt"), before)
        );
    });
}

/// Список опустел: предпросмотр остаётся с прежним файлом.
#[test]
fn preview_stays_while_the_list_is_empty() {
    in_both_orders(PROJECT, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        assert_eq!(peek(h).as_deref(), Some("a.txt"));
        h.type_in("zzz");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(selected_row(h).0, 0);
        assert_eq!(peek(h).as_deref(), Some("a.txt"));
        assert_ne!(h.text("a.txt"), "<закрыт>");
    });
}

/// Под затемнением окошка указатель - стрелка и над текстом.
#[test]
fn no_hover_below_the_window() {
    let long = "shown\n".repeat(60);
    in_both_orders(&[("a.txt", "foo\n"), ("c.txt", &long)], |h| {
        h.open("c.txt", false);
        let pane = place_of(&h.exec, &h.text_area("c.txt")).unwrap();
        let low = Point {
            x: pane.x + 40.0,
            y: pane.y + pane.height - 2.0 * harness::ROW_HEIGHT,
        };
        h.exec.move_pointer(low);
        assert_ne!(
            h.exec.cursor_icon(),
            CursorIcon::Default,
            "над текстом без окошка"
        );
        h.grep("foo");
        h.work();
        h.exec.move_pointer(low);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let over = h
            .see::<PointerTarget>(&())
            .and_then(|hovered| hovered.hovered.clone());
        assert!(
            over.as_ref()
                .is_none_or(|(area, _)| area.component != ComponentId::Texts),
            "{over:?}"
        );
    });
}

#[test]
fn near_name_is_searched_by_enter_but_not_by_its_holding() {
    in_both_orders(&[("a.txt", "needle\n"), ("c.txt", "shown\n")], |h| {
        init(h);
        h.resize(1300.0, 800.0);
        h.open("c.txt", false);
        h.grep("neddle");
        h.work();
        assert_eq!(selected_row(h).0, 0);
        assert!(says(h, "needle"), "{:?}", words(h));
        h.repeat("Enter");
        assert_eq!(h.prompt().unwrap().text, "neddle", "удержание");
        h.key("Enter");
        assert_eq!(h.prompt().unwrap().text, "needle");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(selected_row(h), (1, 0));
        h.repeat("Enter");
        assert!(h.prompt().is_some(), "удержание не открывает");
        h.key("Ctrl+A");
        h.type_in("neddle");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert!(says(h, "needle"), "{:?}", words(h));
        h.click_at(h.label(&INPUT_LINE, "needle"), Button::Left);
        assert_eq!(h.prompt().unwrap().text, "needle", "и нажатием");
    });
}

/// Репозиторий git в каталоге проекта: близкие имена ищутся в отслеживаемом.
fn init(h: &Harness) {
    for args in [&["init", "-q"][..], &["add", "-A"]] {
        let dir = h.path("");
        pepe_lib::vcs::git::run(&dir, args, Duration::from_secs(20)).unwrap();
    }
}

#[test]
fn panicked_project_search_leaves_an_empty_list() {
    in_both_orders(PROJECT, |h| {
        h.open("c.txt", false);
        h.grep("¶");
        assert!(says(h, t(UiText::NothingFound)), "{:?}", words(h));
        h.grep("foo");
        assert_eq!(selected_row(h).0, 3);
    });
}

#[test]
fn found_lines_take_the_colours_of_their_files() {
    in_both_orders(&[("a.rs", "fn foo() {}\n"), ("c.txt", "shown\n")], |h| {
        h.open("c.txt", false);
        let tints = |h: &Harness| {
            let drawn = h.exec.drawn(&INPUT_LINE).next().unwrap().items();
            let tints = drawn.iter().filter_map(|item| match item {
                Item::Text {
                    line,
                    tint: Some(tint),
                    ..
                } if line.text() == "fn foo() {}" => Some(!tint.spans.is_empty()),
                _ => None,
            });

            tints.collect::<Vec<_>>()
        };
        h.grep("foo");
        assert_eq!(tints(h), [false]);
        h.work();
        assert_eq!(tints(h), [true]);
        assert!(h.parsed().contains(&"a.rs".to_owned()));
        // Цвета прежнего списка никому не нужны.
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        h.key("Esc");
        h.settle();
    });
}

// Замена по проекту.

const SWAPS: &[(&str, &str)] = &[
    ("a-open.txt", "id1 id2\n"),
    ("closed.txt", "x id3\r\nid4\n"),
    ("shown.txt", "shown\n"),
    ("skipped.txt", "id5\n"),
];

/// Открыт `a-open.txt`, искомое и шаблон набраны, найдено; в предпросмотре - открытый.
fn swapping(h: &mut Harness) {
    h.open("a-open.txt", false);
    h.open("shown.txt", false);
    h.key("Ctrl+Shift+R");
    h.type_in("n$1");
    h.key("Tab");
    h.key("Alt+R");
    h.type_in("id(\\d)");
    h.advance_and_wake(TYPING_DELAY);
    h.work();
}

fn swap(h: &mut Harness) {
    h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
}

fn done(count: usize, files: usize) -> String {
    Phrase::Replaced { count, files }.to_string()
}

fn failed(count: usize, files: usize, failed: &str) -> String {
    let (done, failed) = (&done(count, files), &failed);

    Phrase::NotReplaced { done, failed }.to_string()
}

#[test]
fn project_replace_edits_open_texts_and_writes_closed_files() {
    in_both_orders(SWAPS, |h| {
        swapping(h);
        assert!(says(h, "n1 id2") && says(h, "x n3"), "{:?}", words(h));
        // Флажок снимает файл с замены.
        let mut at = h.label(&INPUT_LINE, "skipped.txt");
        let check = |h: &Harness| {
            let over = h
                .see::<PointerTarget>(&())
                .and_then(|hovered| hovered.hovered.clone());

            matches!(over, Some((_, HitSpot::Finder(FinderSpot::Check(_)))))
        };
        while !check(h) {
            at.x -= 4.0;
            h.exec.move_pointer(at);
        }
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(at, Button::Left);
        swap(h);
        h.settle();
        assert_eq!(
            (h.text("a-open.txt"), h.dirty("a-open.txt")),
            ("n1 n2\n".into(), true)
        );
        assert_eq!(
            h.on_disk("a-open.txt"),
            "id1 id2\n",
            "открытый пишет пользователь"
        );
        assert_eq!(h.on_disk("closed.txt"), "x n3\r\nn4\n");
        assert_eq!(h.on_disk("skipped.txt"), "id5\n");
        assert_eq!(h.notice(), Some((&*done(4, 2), Tone::Done)));
        // Ищется заново: на диске остались открытый и снятый.
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(selected_row(h).0, 2);
        let said = h.notice().map(|it| it.0.to_owned());
        assert_eq!(said, Some(done(4, 2)), "предпросмотр сообщения не гасит");
        h.key("Esc");
        h.open("a-open.txt", false);
        h.key("Ctrl+Z");
        assert_eq!(
            (h.text("a-open.txt"), h.dirty("a-open.txt")),
            ("id1 id2\n".into(), false)
        );
    });
}

#[test]
fn files_changed_meanwhile_are_not_overwritten() {
    in_both_orders(SWAPS, |h| {
        swapping(h);
        // Файл сменился после поиска: меняется то, что в нём есть.
        h.rewrite("skipped.txt", "id9 своё\n");
        h.change_during_replace("closed.txt", "чужое id7\n");
        swap(h);
        let planned = h.run_works();
        // Текст правлен, пока замену готовили.
        h.exec.send(TextsMsg::Edit {
            path: h.path("a-open.txt"),
            revision: h.see::<Text>(&h.path("a-open.txt")).unwrap().revision(),
            command: pepe_core::Command::Type("!".into()),
            reveal: false,
        });
        h.finish(planned);
        h.settle();
        assert_eq!(h.text("a-open.txt"), "! id2\n");
        assert_eq!(h.on_disk("closed.txt"), "чужое id7\n");
        assert_eq!(h.on_disk("skipped.txt"), "n9 своё\n");
        let (text, tone) = h.notice().unwrap();
        assert_eq!(tone, Tone::Error);
        let why = t(UiText::ChangedMeanwhile);
        for name in ["a-open.txt", "closed.txt"] {
            assert!(text.contains(&format!("{name}: {why}")), "{text}");
        }
        assert!(text.starts_with(&done(1, 1)), "{text}");
    });
}

/// Файл открыли и правят, пока его замена ждёт записи: правки целы, на диске - прежнее.
#[test]
fn file_opened_and_edited_before_its_turn_is_left_alone() {
    in_both_orders(SWAPS, |h| {
        swapping(h);
        swap(h);
        let planned = h.run_works();
        h.open("closed.txt", false);
        h.click(&h.text_area("closed.txt"), 0, 0);
        h.key("y");
        h.finish(planned);
        h.settle();
        assert_eq!(h.on_disk("closed.txt"), "x id3\r\nid4\n");
        assert_eq!(
            (h.text("closed.txt"), h.questions()),
            ("yx id3\r\nid4\n".into(), 0)
        );
        assert_eq!(h.on_disk("skipped.txt"), "n5\n");
        // Открытый без правок берёт заменённое с диска.
        h.key("Ctrl+Z");
        h.key("Ctrl+Shift+R");
        h.key("x");
        h.key("Tab");
        h.key("Ctrl+A");
        h.type_in("id(\\d)");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        swap(h);
        let planned = h.run_works();
        h.finish(planned);
        h.settle();
        assert_eq!(h.text("closed.txt"), "x x\r\nx\n");
    });
}

/// Файл без искомого открыли и правят, пока замена готовится: он ни при чём, итог без отказов.
#[test]
fn file_without_matches_edited_meanwhile_is_not_refused() {
    let mut files = SWAPS.to_vec();
    files.push(("other.txt", "nothing\n"));
    in_both_orders(&files, |h| {
        swapping(h);
        swap(h);
        let planned = h.run_works();
        h.open("other.txt", false);
        h.click(&h.text_area("other.txt"), 0, 0);
        h.key("y");
        h.finish(planned);
        h.settle();
        assert_eq!(h.notice(), Some((&*done(5, 3), Tone::Done)));
        assert_eq!(h.on_disk("other.txt"), "nothing\n");
    });
}

/// Файл открыли, но не правят, пока его замена ждёт записи: заменён на диске, текст - с него.
#[test]
fn file_opened_before_its_turn_takes_the_replaced_text() {
    in_both_orders(SWAPS, |h| {
        swapping(h);
        swap(h);
        let planned = h.run_works();
        h.open("closed.txt", false);
        h.finish(planned);
        h.settle();
        assert_eq!(h.on_disk("closed.txt"), "x n3\r\nn4\n");
        assert_eq!(h.text("closed.txt"), "x n3\r\nn4\n");
        assert_eq!((h.dirty("closed.txt"), h.questions()), (false, 0));
    });
}

#[test]
fn every_refusal_of_a_write_is_reported_and_harms_nothing() {
    in_both_orders(SWAPS, |h| {
        swapping(h);
        h.no_writes(true);
        swap(h);
        h.settle();
        let why = "closed.txt: нет прав, skipped.txt: нет прав";
        assert_eq!(h.notice(), Some((&*failed(2, 1, why), Tone::Error)));
        assert_eq!(h.on_disk("closed.txt"), "x id3\r\nid4\n");
        h.no_writes(false);
        // Запись одного файла не удалась: остальные заменены.
        h.rewrite("closed.txt", "id3 §\n");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        swap(h);
        h.settle();
        let (text, tone) = h.notice().unwrap();
        assert!(text.contains("closed.txt") && tone == Tone::Error, "{text}");
        assert!(
            text.starts_with(&done(1, 1)),
            "итог после упавшей записи: {text}"
        );
        assert_eq!(h.on_disk("closed.txt"), "id3 §\n");
        assert_eq!(h.on_disk("skipped.txt"), "n5\n");
        assert_eq!(h.see::<WorkIndicators>(&()).unwrap().len(), 0);
    });
}

/// `Search` и `Disk` паникуют посреди замены: каждый файл или заменён целиком, или прежний, правки
/// открытых отменяются, итог сказан.
#[test]
fn panics_amid_the_replace_leave_whole_files() {
    for component in [ComponentId::Search, ComponentId::Disk, ComponentId::Texts] {
        for turn in 0..3 {
            in_both_orders(SWAPS, |h| {
                swapping(h);
                swap(h);
                for at in 0..6 {
                    let works = h.run_works();
                    if at == turn {
                        h.exec.panic_component(component);
                    }
                    h.finish(works);
                }
                h.settle();
                let closed = h.on_disk("closed.txt");
                assert!(
                    ["x id3\r\nid4\n", "x n3\r\nn4\n"].contains(&&*closed),
                    "{closed}"
                );
                let skipped = h.on_disk("skipped.txt");
                assert!(["id5\n", "n5\n"].contains(&&*skipped), "{skipped}");
                assert_eq!(h.on_disk("a-open.txt"), "id1 id2\n");
                assert_eq!(
                    h.see::<WorkIndicators>(&()).unwrap().len(),
                    0,
                    "{component:?} {turn}"
                );
                if component == ComponentId::Disk && turn > 0 {
                    assert_eq!(closed, "x n3\r\nn4\n");
                    assert_eq!(h.notice().map(|it| it.1), Some(Tone::Done), "{turn}");
                }
            });
        }
    }
}

#[test]
fn nothing_is_replaced_while_searching_or_found_nothing() {
    in_both_orders(SWAPS, |h| {
        swapping(h);
        h.type_in("x");
        swap(h);
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(selected_row(h).0, 0);
        swap(h);
        h.settle();
        assert_eq!(h.on_disk("closed.txt"), "x id3\r\nid4\n");
        assert_eq!(h.text("a-open.txt"), "id1 id2\n");
    });
}

/// Окно закрывают посреди замены: записи начатой доходят до конца.
#[test]
fn window_waits_for_the_files_being_replaced() {
    in_both_orders(SWAPS, |h| {
        swapping(h);
        swap(h);
        let planned = h.run_works();
        h.finish(planned);
        h.quit();
        let modal = AreaKey::new(ComponentId::Popup, AreaId::Modal);
        h.click_label(&modal, t(UiText::DontSave));
        assert!(!h.exec.should_close());
        h.work();
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("closed.txt"), "x n3\r\nn4\n");
        assert_eq!(h.on_disk("skipped.txt"), "n5\n");
    });
}

/// Файл в предпросмотре - открытый: он правлен и остаётся вкладкой.
#[test]
fn replaced_in_the_preview_stays_open() {
    in_both_orders(&SWAPS[1..], |h| {
        h.open("shown.txt", false);
        h.key("Ctrl+Shift+R");
        h.type_in("z");
        h.key("Tab");
        h.type_in("id");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(peek(h).as_deref(), Some("closed.txt"));
        swap(h);
        h.settle();
        h.key("Esc");
        assert_eq!(
            (h.text("closed.txt"), h.dirty("closed.txt")),
            ("x z3\r\nz4\n".into(), true)
        );
        assert_eq!(h.on_disk("closed.txt"), "x id3\r\nid4\n");
        assert_eq!(h.on_disk("skipped.txt"), "z5\n");
    });
}

// Паника.

#[test]
fn panicked_search_closes_its_line_and_opens_again() {
    fn opened(h: &mut Harness) {
        h.open("c.txt", false);
    }
    fn all(h: &mut Harness) {
        h.key("Ctrl+R");
        h.key("Tab");
        h.type_in("sh");
        h.work();
        h.key("Enter");
        h.key("Ctrl+Shift+N");
        h.work();
        h.key("b");
        h.work();
        h.key("Esc");
        h.grep("foo");
        h.work();
        h.key("Down");
        h.work();
        h.key("Esc");
    }
    for at in [
        ComponentCall::Handle,
        ComponentCall::Input,
        ComponentCall::Changed,
        ComponentCall::ComputeView,
        ComponentCall::OnEvent,
        ComponentCall::Deadline,
    ] {
        let fell = panic_at_every_point_in(
            PROJECT,
            (ComponentId::Search, at),
            (opened, all),
            |h, name| {
                h.settle();
                h.key("Esc");
                h.key("Esc");
                assert!(h.prompt().is_none(), "{name}");
                assert_eq!(h.text("a.txt"), "<закрыт>", "{name}");
                assert_eq!(peek(h), None, "{name}");
                h.key("Ctrl+A");
                h.type_in("own");
                find(h, "own");
                assert_eq!(caret(h, "c.txt"), ((0, 0), (0, 3)), "{name}");
                h.key("Esc");
            },
        );
        assert!(fell > 0, "{at:?}");
    }
}

/// Переключатели переживают панику `Search`, открыта строка или закрыта.
#[test]
fn switches_survive_a_panicked_search() {
    in_both_orders(FOO, |h| {
        h.open("a.txt", false);
        find(h, "foo");
        h.key("Alt+C");
        h.exec.panic_component(ComponentId::Search);
        h.settle();
        h.key("Ctrl+F");
        assert_eq!(h.prompt().unwrap().switches, [true, false, false]);
        h.key("Alt+W");
        h.key("Esc");
        h.exec.panic_component(ComponentId::Search);
        h.settle();
        h.key("Ctrl+F");
        assert_eq!(h.prompt().unwrap().switches, [true, true, false]);
    });
}

/// Предпросмотр и вкладка того же файла под затемнением рисуются оба.
#[test]
fn text_below_the_window_stays_drawn() {
    in_both_orders(PROJECT, |h| {
        h.open("a.txt", false);
        h.grep("foo");
        h.work();
        let area = text_area(h.path("a.txt"));
        assert_eq!(h.exec.drawn(&area).count(), 2);
        let shown = h.see::<ShownFiles>(&()).unwrap().active();
        assert_eq!(shown, Some(&h.path("a.txt")));
        let window: Rect = place_of(&h.exec, &INPUT_LINE).unwrap();
        let inner = place_of(&h.exec, &area).unwrap();
        assert!(window.contains(Point {
            x: inner.x,
            y: inner.y
        }));
        assert_eq!(h.focus(), INPUT_LINE);
    });
}
