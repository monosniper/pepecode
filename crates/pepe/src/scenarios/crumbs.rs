//! Хлебные крошки под текстом: путь к курсору по структуре файла, переход по щелчку, место полосы.

use pepe_core::TextPosition;
use serde_json::{Value, json};

use super::harness::{Harness, default_capabilities, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::Button,
        place_of,
        view::{AreaId, AreaKey, Point},
    },
    hints::view::Breadcrumbs,
    servers::view::{Outline, TYPING_DELAY},
    texts::view::Caret,
};

const FILES: &[(&str, &str)] = &[
    (
        "a.rs",
        "struct A;\nimpl A {\n    fn run() {\n        go();\n    }\n}\n",
    ),
    ("b.rs", "fn b() {}\n"),
    ("c.txt", "просто текст\n"),
];

fn breadcrumbs_area(h: &Harness, name: &str) -> AreaKey {
    AreaKey {
        component: ComponentId::Hints,
        area: AreaId::Breadcrumbs(h.path(name)),
    }
}

/// Сервер отдаёт структуру файла: в `a.rs` - тип `A` с методом `run`, в остальных файлах - пустую.
fn answer_outline(h: &mut Harness) {
    h.set_initialize_result(Some(default_capabilities()));
    let range = |start: (u32, u32), end: (u32, u32)| json!({"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}});
    h.answers_with("textDocument/documentSymbol", move |params: &Value| {
        let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
        if !uri.ends_with("a.rs") {
            return json!([]);
        }
        let run = json!({"name": "run", "kind": 6, "range": range((2, 4), (4, 5)), "selectionRange": range((2, 7), (2, 10))});

        json!([{"name": "A", "kind": 5, "range": range((1, 0), (5, 1)), "selectionRange": range((1, 5), (1, 6)), "children": [run]}])
    });
}

fn caret(h: &Harness, name: &str) -> TextPosition {
    h.see::<Caret>(&h.path(name)).unwrap().position
}

/// Места ответа считаются по тексту, о котором спросили: до правки перед именем стоял знак из двух
/// единиц UTF-16.
#[test]
fn outline_is_read_by_the_text_it_was_asked_about() {
    in_both_orders(
        &[("a.rs", "/*😀😀😀😀*/fn run() { go(); }\n")],
        |h| {
            h.set_initialize_result(Some(default_capabilities()));
            let place = |start: u32, end: u32| json!({"start": {"line": 0, "character": start}, "end": {"line": 0, "character": end}});
            let run = json!({"name": "run", "kind": 12, "range": place(12, 29), "selectionRange": place(15, 18)});
            h.answers("textDocument/documentSymbol", Ok(json!([run])));
            h.open("a.rs", false);
            h.key("End");
            h.key(" ");
            h.key("Home");
            h.key("Right");
            h.key("Right");
            h.advance_and_wake(TYPING_DELAY);
            h.work();
            for _ in 0..4 {
                h.key("Delete");
            }
            assert!(h.deliver_replies() > 0);
            let outline = h.see::<Outline>(&h.path("a.rs")).unwrap();
            assert_eq!(
                outline.file_structure.symbols[0].name_start.column, 11,
                "{:?}",
                outline.file_structure.symbols
            );
        },
    );
}

/// Полоса стоит под текстом во всю его ширину и показывает части до курсора. Щелчок по внешней
/// части ставит курсор в её начало.
#[test]
fn press_on_a_part_leads_to_its_start() {
    in_both_orders(FILES, |h| {
        answer_outline(h);
        h.open("a.rs", false);
        h.settle();
        let area = h.text_area("a.rs");
        h.click(&area, 3, 9);
        h.settle();
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 3, column: 9 });
        let parts = h.see::<Breadcrumbs>(&h.path("a.rs")).cloned();
        assert_eq!(parts, Some(vec!["A".into(), "run".into()]));
        let text = place_of(&h.exec, &area).unwrap();
        let strip = place_of(&h.exec, &breadcrumbs_area(h, "a.rs")).unwrap();
        assert_eq!(strip.y, text.y + text.height, "полоса под текстом");
        assert_eq!(strip.height, 26.0);
        assert_eq!((strip.x, strip.width), (text.x, text.width));
        let outer = h.label(&breadcrumbs_area(h, "a.rs"), "A");
        h.click_at(outer, Button::Left);
        h.settle();
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 1, column: 0 });
        assert_eq!(
            h.see::<Breadcrumbs>(&h.path("a.rs")).cloned(),
            Some(vec!["A".into()])
        );
    });
}

/// Нажатие в полосу мимо частей курсор не двигает.
#[test]
fn press_beside_the_parts_does_nothing() {
    in_both_orders(FILES, |h| {
        answer_outline(h);
        h.open("a.rs", false);
        h.settle();
        let area = h.text_area("a.rs");
        h.click(&area, 3, 9);
        h.settle();
        let strip = place_of(&h.exec, &breadcrumbs_area(h, "a.rs")).unwrap();
        let point = Point {
            x: strip.x + strip.width - 4.0,
            y: strip.y + strip.height / 2.0,
        };
        h.click_at(point, Button::Left);
        h.settle();
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 3, column: 9 });
    });
}

/// Полоса есть и у текста, где курсор вне частей, если сервер отдаёт структуру файла. У текста без
/// языка её нет, и он занимает панель до низа.
#[test]
fn strip_stands_while_the_server_gives_the_outline() {
    in_both_orders(FILES, |h| {
        answer_outline(h);
        h.open("b.rs", false);
        h.settle();
        assert_eq!(h.see::<Breadcrumbs>(&h.path("b.rs")).cloned(), Some(vec![]));
        let above_strip = place_of(&h.exec, &h.text_area("b.rs")).unwrap();
        h.open("c.txt", false);
        h.settle();
        assert!(h.see::<Breadcrumbs>(&h.path("c.txt")).is_none());
        assert!(
            h.see::<Breadcrumbs>(&h.path("b.rs")).is_none(),
            "полоса только у показанного"
        );
        let full_text = place_of(&h.exec, &h.text_area("c.txt")).unwrap();
        assert_eq!(full_text.height, above_strip.height + 26.0);
    });
}

/// Если сервер не умеет отдавать структуру файла, полосы нет.
#[test]
fn server_without_outline_gives_no_strip() {
    in_both_orders(FILES, |h| {
        let mut capabilities = default_capabilities();
        capabilities["result"]["capabilities"]["documentSymbolProvider"] = json!(false);
        h.set_initialize_result(Some(capabilities));
        h.open("a.rs", false);
        h.settle();
        assert!(h.see::<Breadcrumbs>(&h.path("a.rs")).is_none());
    });
}

/// Окошко поиска по проекту убирает полосу у активной панели, но не у другой.
#[test]
fn grep_window_hides_the_strip_of_the_active_pane() {
    in_both_orders(FILES, |h| {
        answer_outline(h);
        h.open("b.rs", false);
        h.open("a.rs", true);
        h.settle();
        assert!(h.see::<Breadcrumbs>(&h.path("a.rs")).is_some());
        assert!(h.see::<Breadcrumbs>(&h.path("b.rs")).is_some());
        h.grep("go");
        h.settle();
        assert!(h.see::<Breadcrumbs>(&h.path("a.rs")).is_none(), "активная");
        assert!(h.see::<Breadcrumbs>(&h.path("b.rs")).is_some());
        h.key("Esc");
        h.settle();
        assert!(h.see::<Breadcrumbs>(&h.path("a.rs")).is_some());
    });
}

/// Полоса идёт и под колонкой авторов.
#[test]
fn strip_runs_under_the_authors_column() {
    super::vcs::both_repo(FILES, |h| {
        answer_outline(h);
        h.open("a.rs", false);
        h.work();
        h.key("Ctrl+Alt+A");
        h.work();
        let column = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Blame(h.path("a.rs")),
        };
        let (column, text) = (
            place_of(&h.exec, &column),
            place_of(&h.exec, &h.text_area("a.rs")),
        );
        let (column, text) = (column.unwrap(), text.unwrap());
        let strip = place_of(&h.exec, &breadcrumbs_area(h, "a.rs")).unwrap();
        assert_eq!(strip.x, column.x);
        assert_eq!(strip.x + strip.width, text.x + text.width);
        assert_eq!(column.y + column.height, strip.y, "колонка над полосой");
    });
}

/// Структура отстала от текста: нажатая часть ведёт туда, где её начало сейчас.
#[test]
fn press_before_the_fresh_outline_leads_to_the_moved_start() {
    in_both_orders(FILES, |h| {
        answer_outline(h);
        h.open("a.rs", false);
        h.settle();
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("Enter");
        h.click(&h.text_area("a.rs"), 4, 9);
        let outer = h.label(&breadcrumbs_area(h, "a.rs"), "A");
        h.click_at(outer, Button::Left);
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 2, column: 0 });
    });
}

/// Структура отстала от текста: части называются по месту, где курсор стоял бы в её тексте.
#[test]
fn parts_are_found_before_the_fresh_outline() {
    in_both_orders(FILES, |h| {
        answer_outline(h);
        h.open("a.rs", false);
        h.settle();
        let parts = |h: &Harness| h.see::<Breadcrumbs>(&h.path("a.rs")).cloned();
        h.click(&h.text_area("a.rs"), 0, 0);
        for _ in 0..3 {
            h.key("Enter");
        }
        assert_eq!(parts(h), Some(Vec::new()));
        h.click(&h.text_area("a.rs"), 6, 9);
        assert_eq!(parts(h), Some(vec!["A".into(), "run".into()]));
        h.key("x");
        assert_eq!(parts(h), Some(vec!["A".into(), "run".into()]));
        h.click(&h.text_area("a.rs"), 2, 0);
        assert_eq!(parts(h), Some(Vec::new()));
    });
}
