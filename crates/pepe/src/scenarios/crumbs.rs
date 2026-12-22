//! Хлебные крошки под текстом: путь к курсору по структуре файла; щелчок по части - курсор в её
//! начало; полоса поднимает текст.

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

fn bar(h: &Harness, name: &str) -> AreaKey {
    AreaKey {
        component: ComponentId::Hints,
        area: AreaId::Breadcrumbs(h.path(name)),
    }
}

/// Сервер отдаёт структуру файла: в `a.rs` - `A` с методом `run`, в остальных - ничего.
fn outline(h: &mut Harness) {
    h.set_initialize_result(Some(default_capabilities()));
    let range = |from: (u32, u32), to: (u32, u32)| json!({"start": {"line": from.0, "character": from.1}, "end": {"line": to.0, "character": to.1}});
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

/// Части хлебных крошек у курсора, полоса - под текстом во всю его ширину; щелчок по внешней части
/// ведёт курсор в её начало.
#[test]
fn press_on_a_part_leads_to_its_start() {
    in_both_orders(FILES, |h| {
        outline(h);
        h.open("a.rs", false);
        h.settle();
        let area = h.text_area("a.rs");
        h.click(&area, 3, 9);
        h.settle();
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 3, column: 9 });
        let parts = h.see::<Breadcrumbs>(&h.path("a.rs")).cloned();
        assert_eq!(parts, Some(vec!["A".into(), "run".into()]));
        let text = place_of(&h.exec, &area).unwrap();
        let strip = place_of(&h.exec, &bar(h, "a.rs")).unwrap();
        assert_eq!(strip.y, text.y + text.height, "полоса под текстом");
        assert_eq!(strip.height, 26.0);
        assert_eq!((strip.x, strip.width), (text.x, text.width));
        let outer = h.label(&bar(h, "a.rs"), "A");
        h.click_at(outer, Button::Left);
        h.settle();
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 1, column: 0 });
        assert_eq!(
            h.see::<Breadcrumbs>(&h.path("a.rs")).cloned(),
            Some(vec!["A".into()])
        );
    });
}

/// Мимо частей полосы нажатие курсор не двигает.
#[test]
fn press_beside_the_parts_does_nothing() {
    in_both_orders(FILES, |h| {
        outline(h);
        h.open("a.rs", false);
        h.settle();
        let area = h.text_area("a.rs");
        h.click(&area, 3, 9);
        h.settle();
        let strip = place_of(&h.exec, &bar(h, "a.rs")).unwrap();
        let far = Point {
            x: strip.x + strip.width - 4.0,
            y: strip.y + strip.height / 2.0,
        };
        h.click_at(far, Button::Left);
        h.settle();
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 3, column: 9 });
    });
}

/// Полоса - и у текста без частей у курсора, пока сервер отдаёт структуру файла; у текста без
/// языка её нет, и текст до низа панели.
#[test]
fn strip_stands_while_the_server_gives_the_outline() {
    in_both_orders(FILES, |h| {
        outline(h);
        h.open("b.rs", false);
        h.settle();
        assert_eq!(h.see::<Breadcrumbs>(&h.path("b.rs")).cloned(), Some(vec![]));
        let with = place_of(&h.exec, &h.text_area("b.rs")).unwrap();
        h.open("c.txt", false);
        h.settle();
        assert!(h.see::<Breadcrumbs>(&h.path("c.txt")).is_none());
        assert!(
            h.see::<Breadcrumbs>(&h.path("b.rs")).is_none(),
            "полоса только у показанного"
        );
        let without = place_of(&h.exec, &h.text_area("c.txt")).unwrap();
        assert_eq!(without.height, with.height + 26.0);
    });
}

/// Сервер без структуры файла - полосы нет.
#[test]
fn server_without_outline_gives_no_strip() {
    in_both_orders(FILES, |h| {
        let mut said = default_capabilities();
        said["result"]["capabilities"]["documentSymbolProvider"] = json!(false);
        h.set_initialize_result(Some(said));
        h.open("a.rs", false);
        h.settle();
        assert!(h.see::<Breadcrumbs>(&h.path("a.rs")).is_none());
    });
}

/// Под окошком поиска по проекту у активной панели полосы нет, у другой - есть.
#[test]
fn grep_window_hides_the_strip_of_the_active_pane() {
    in_both_orders(FILES, |h| {
        outline(h);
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

/// Колонка авторов стоит над полосой: полоса начинается под ней.
#[test]
fn strip_runs_under_the_authors_column() {
    super::vcs::both_repo(FILES, |h| {
        outline(h);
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
        let strip = place_of(&h.exec, &bar(h, "a.rs")).unwrap();
        assert_eq!(strip.x, column.x);
        assert_eq!(strip.x + strip.width, text.x + text.width);
        assert_eq!(column.y + column.height, strip.y, "колонка над полосой");
    });
}
