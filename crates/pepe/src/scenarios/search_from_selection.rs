//! Искомое из выделенного: каждая строка и каждое окошко поиска открываются с выделенным в тексте.

use lsp_types::request::{DocumentSymbolRequest, Request as _};
use serde_json::json;

use super::{
    harness::{Harness, in_both_orders},
    project_symbols,
};
use crate::{
    exec::input::{Button, DOUBLE_CLICK_TIME},
    search::view::{INPUT_LINE, SearchKind, TYPING_DELAY},
    texts::view::Caret,
};

/// В `a.rs` за функцией каждая строка - то, что выделяют: имя файла, класс, путь, пробелы.
const FILES: &[(&str, &str)] = &[
    (
        "a.rs",
        "fn run() {}\nUser.php\nApp\\Models\\User\napp/Models/User.php:2\n    \n",
    ),
    ("app/Models/User.php", "<?php\nclass User {}\n"),
    ("app/Http/User.php", "<?php\n"),
    ("src/run.rs", "struct Runner;\nfn run() {}\n"),
];

const NAME: usize = 1;
const CLASS: usize = 2;
const PATH: usize = 3;
const BLANK: usize = 4;

/// Сочетания, которыми открывают поиск, и что они открывают.
const WINDOWS: [(&str, SearchKind); 5] = [
    ("Ctrl+F", SearchKind::Find),
    ("Ctrl+Shift+F", SearchKind::Grep),
    ("Ctrl+Shift+N", SearchKind::File),
    ("Ctrl+T", SearchKind::Symbol),
    ("Ctrl+Shift+O", SearchKind::FileSymbol),
];

fn open_text(h: &mut Harness) {
    project_symbols::prepare_server(h);
    h.answers_with(DocumentSymbolRequest::METHOD, |_| {
        let range = json!({"start": {"line": 0, "character": 3},
            "end": {"line": 0, "character": 6}});

        json!([{"name": "run", "kind": 12, "range": range, "selectionRange": range}])
    });
    h.open("a.rs", false);
}

/// Выделяет строку `line` файла `a.rs` без перевода строки.
fn select_line(h: &mut Harness, line: usize) {
    h.click(&h.text_area("a.rs"), line, 0);
    h.key("Home");
    h.key("Shift+End");
}

/// Выделяет имя функции `run`.
fn select_word(h: &mut Harness) {
    h.click(&h.text_area("a.rs"), 0, 3);
    (0..3).for_each(|_| h.key("Shift+Right"));
}

/// Набранное в поле открытой строки поиска `kind` и что в нём выделено.
fn query(h: &Harness, kind: SearchKind) -> (&str, Option<(usize, usize)>) {
    let prompt = h.prompt().unwrap();
    assert_eq!(prompt.kind, kind);

    (&prompt.text, prompt.selection)
}

/// Пережидает паузу после набора и исполняет поиск.
fn finish_search(h: &mut Harness) {
    h.advance_and_wake(TYPING_DELAY);
    h.settle();
}

#[test]
fn every_search_starts_with_the_selection_and_typing_replaces_it() {
    in_both_orders(FILES, |h| {
        open_text(h);
        for (key, kind) in WINDOWS {
            select_word(h);
            h.key(key);
            assert_eq!(h.focus(), INPUT_LINE, "{key}");
            assert_eq!(query(h, kind), ("run", Some((0, 3))), "{key}");
            finish_search(h);
            let rows = h.prompt().unwrap().rows;
            assert!(rows.is_none_or(|it| it.count > 0), "{key}: ищется сразу");
            assert_eq!(rows.is_none(), kind == SearchKind::Find);
            h.type_in("x");
            assert_eq!(query(h, kind), ("x", None), "{key}");
            finish_search(h);
            h.key("Esc");
        }
    });
}

#[test]
fn without_a_selection_every_search_opens_as_before() {
    in_both_orders(FILES, |h| {
        open_text(h);
        for (key, kind) in WINDOWS {
            h.click(&h.text_area("a.rs"), 0, 0);
            h.key(key);
            assert_eq!(query(h, kind), ("", None), "{key}");
            h.type_in("Runner");
            finish_search(h);
            h.key("Esc");
            h.click(&h.text_area("a.rs"), 0, 0);
            h.key(key);
            // Прежнее искомое помнит только поиск по проекту.
            let former_text = match kind {
                SearchKind::Grep => "Runner",
                _ => "",
            };
            assert_eq!(query(h, kind), (former_text, None), "{key}");
            h.key("Esc");
        }
    });
}

#[test]
fn selection_of_several_lines_is_not_searched() {
    in_both_orders(FILES, |h| {
        open_text(h);
        for (key, kind) in WINDOWS {
            h.click(&h.text_area("a.rs"), 0, 0);
            h.key("Shift+Down");
            h.key("Shift+End");
            h.key(key);
            assert_eq!(query(h, kind), ("", None), "{key}");
            h.key("Esc");
        }
    });
}

/// Пробелы ищут в тексте, а именем они не бывают.
#[test]
fn selected_spaces_are_not_a_name() {
    in_both_orders(FILES, |h| {
        open_text(h);
        for (key, kind) in WINDOWS {
            select_line(h, BLANK);
            h.key(key);
            let expected = match kind {
                SearchKind::Find | SearchKind::Grep => ("    ", Some((0, 4))),
                _ => ("", None),
            };
            assert_eq!(query(h, kind), expected, "{key}");
            h.key("Esc");
        }
    });
}

#[test]
fn file_is_found_by_the_selected_name_path_and_class() {
    in_both_orders(FILES, |h| {
        let cases = [
            (NAME, "User.php", "app/Http/User.php", 0),
            (CLASS, "/App/Models/User", "app/Models/User.php", 0),
            (PATH, "/app/Models/User.php:2", "app/Models/User.php", 1),
        ];
        for (line, expected_query, expected_file, caret_line) in cases {
            h.open("a.rs", false);
            select_line(h, line);
            h.key("Ctrl+Shift+N");
            let length = expected_query.chars().count();
            assert_eq!(
                query(h, SearchKind::File),
                (expected_query, Some((0, length)))
            );
            h.work();
            h.key("Enter");
            h.settle();
            assert!(h.prompt().is_none());
            assert_eq!(h.focus(), h.text_area(expected_file));
            let caret = h.see::<Caret>(&h.path(expected_file)).unwrap();
            assert_eq!(caret.position.line, caret_line, "{expected_query}");
        }
    });
}

/// Из поля поиска по проекту берётся выделенное пользователем, а не найденное: оно выделено в
/// предпросмотре само.
#[test]
fn found_in_the_preview_is_not_taken_for_a_selection() {
    in_both_orders(FILES, |h| {
        open_text(h);
        for (key, kind) in [WINDOWS[2], WINDOWS[3]] {
            h.grep("Runner");
            h.settle();
            h.key(key);
            assert_eq!(query(h, kind), ("", None), "{key}");
            h.key("Esc");
            h.grep("Runner");
            h.settle();
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.click_times(h.at(&h.text_area("src/run.rs"), 0, 2), Button::Left, 2);
            h.key(key);
            assert_eq!(query(h, kind), ("struct", Some((0, 6))), "{key}");
            h.key("Esc");
        }
    });
}
