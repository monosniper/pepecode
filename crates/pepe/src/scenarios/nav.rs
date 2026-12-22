//! Переходы: определение, реализации, использования, список мест; ссылка под Ctrl; пространство
//! имён PHP; иерархия типов и значки у методов.

use crate::exec::input::CursorIcon;
use pepe_ui::draw::code::{FOLD, GIT, MARK, TEXT_PAD};
use std::time::Duration;

use pepe_core::TextPosition;
use pepe_lib::{lsp, nav::HINT_DURATION};
use serde_json::{Value, json};

use super::harness::{Harness, default_capabilities, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        view::{Area, AreaId, AreaKey},
    },
    nav::msg::NavMsg,
    panes::view::ShownFiles,
    popup::view::{OpenMenu, OpenMenuView},
    texts::view::{Caret, Decorations},
};

const FILES: &[(&str, &str)] = &[
    ("a.rs", "fn main() {\n    beta();\n}\n"),
    (
        "b.rs",
        "fn alpha() {}\n\nfn beta() {}\nfn gamma() { beta(); }\n",
    ),
    ("vendor/c.rs", "fn beta() {}\n"),
    ("a.md", "see https://example.com/x now\n"),
    (
        "a.php",
        "<?php\nnamespace Crm\\Bots;\nnamespace Nope\\Here;\n",
    ),
    ("Crm/Bots/x.txt", ""),
    ("n.rs", "fn main() {\n    new beta();\n}\n"),
    ("t.rs", "trait Run {\n    fn run();\n}\n"),
    ("long.rs", LONG),
];

/// Длинный текст, слово `beta` - в первой строке.
const LONG: &str =
    "beta();\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n";

const DEFINITION: &str = "textDocument/definition";
const IMPLEMENTATION: &str = "textDocument/implementation";
const REFERENCES: &str = "textDocument/references";

const TIP: AreaKey = AreaKey {
    component: ComponentId::Nav,
    area: AreaId::InfoPopup,
};

/// Место протокола в файле `name`.
fn place(h: &Harness, name: &str, line: usize, character: usize) -> Value {
    let at = json!({"line": line, "character": character});

    json!({"uri": lsp::uri(&h.path(name)), "range": {"start": at, "end": at}})
}

/// Курсор - на ряд и ячейку текста `name`.
fn caret(h: &mut Harness, name: &str, row: usize, cell: usize) {
    h.open(name, false);
    let area = h.text_area(name);
    h.click(&area, row, cell);
}

/// Показанный текст и курсор в нём.
fn shown(h: &Harness) -> (String, TextPosition) {
    let path = h.see::<ShownFiles>(&()).and_then(|it| it.active()).unwrap();
    let position = h.see::<Caret>(path).unwrap().position;
    let name = path.file_name().unwrap().to_string_lossy().into_owned();

    (name, position)
}

fn at(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

fn menu(h: &Harness) -> Option<OpenMenuView> {
    h.see::<OpenMenu>(&()).cloned()
}

fn is_tip_shown(h: &Harness) -> bool {
    h.see::<Area>(&TIP).is_some()
}

fn link(h: &Harness, name: &str) -> Option<(usize, usize, usize)> {
    h.see::<Decorations>(&(ComponentId::Nav, h.path(name)))?
        .link
}

/// Подписи строк меню и подписи под ними.
fn rows(menu: &OpenMenuView) -> Vec<(String, String)> {
    let row = |shown: &crate::popup::view::VisibleItem| {
        let item = &menu.items[shown.item];
        (item.text.clone(), item.detail.clone())
    };

    menu.visible_items.iter().map(row).collect()
}

/// Одно место - переход к нему; колонка от сервера - в единицах протокола.
#[test]
fn ctrl_b_with_one_place_goes_there() {
    in_both_orders(FILES, |h| {
        caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(shown(h), ("b.rs".into(), at(2, 3)));
        assert!(menu(h).is_none() && !is_tip_shown(h));
    });
}

/// Несколько мест - список у курсора: имя файла и путь, затем строки кода закрытого файла с диска;
/// выбор - переход.
#[test]
fn several_places_are_listed_with_lines_of_a_closed_file() {
    in_both_orders(FILES, |h| {
        caret(h, "a.rs", 1, 6);
        let places = json!([place(h, "b.rs", 2, 3), place(h, "b.rs", 3, 13)]);
        h.answers(DEFINITION, Ok(places));
        h.key("Ctrl+B");
        h.settle();
        let list = menu(h).expect("список мест");
        let head = list.places.clone().unwrap();
        assert!(head.title.starts_with("Определения"), "{}", head.title);
        assert_eq!((head.name.as_str(), head.hidden), ("beta", None));
        let lines = [
            ("fn beta() {}".to_owned(), "b.rs:3".to_owned()),
            ("fn gamma() { beta(); }".into(), "b.rs:4".into()),
        ];
        assert_eq!(rows(&list), lines);
        let found: Vec<_> = (list.items.iter())
            .map(|it| it.code.as_ref().unwrap().found)
            .collect();
        assert_eq!(found, [(3, 7), (13, 17)]);
        h.key("Down");
        h.key("Enter");
        h.settle();
        assert_eq!(shown(h), ("b.rs".into(), at(3, 13)));
        assert!(menu(h).is_none());
    });
}

/// Строки кода мест расцвечены по разбору их файла.
#[test]
fn place_lines_are_colored_after_the_list_is_shown() {
    in_both_orders(FILES, |h| {
        caret(h, "a.rs", 1, 6);
        let places = json!([place(h, "b.rs", 2, 3), place(h, "b.rs", 3, 13)]);
        h.answers(DEFINITION, Ok(places));
        h.key("Ctrl+B");
        h.settle();
        let list = menu(h).unwrap();
        let colored = list
            .items
            .iter()
            .all(|it| !it.code.as_ref().unwrap().spans.is_empty());
        assert!(colored, "{:?}", list.items);
    });
}

/// Ничего не найдено - подсказка у курсора: её убирают клавиша и срок.
#[test]
fn nothing_found_is_reported_at_the_cursor_until_a_key_or_its_time() {
    in_both_orders(FILES, |h| {
        caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([])));
        h.key("Ctrl+B");
        h.settle();
        assert!(is_tip_shown(h));
        assert_eq!(shown(h), ("a.rs".into(), at(1, 6)));
        h.key("Right");
        assert!(!is_tip_shown(h));
        h.key("Ctrl+B");
        h.settle();
        assert!(is_tip_shown(h));
        h.advance_and_wake(HINT_DURATION - Duration::from_millis(100));
        assert!(is_tip_shown(h));
        h.advance_and_wake(Duration::from_millis(200));
        assert!(!is_tip_shown(h));
        h.key("Ctrl+B");
        h.settle();
        // Без покоя указателя: подсказка исчезает от него, а не по сроку.
        let point = |h: &mut Harness, row, cell| {
            let at = h.at(&h.text_area("a.rs"), row, cell);
            h.exec.move_pointer(at);
            h.settle();
        };
        point(h, 0, 1);
        point(h, 0, 1);
        assert!(is_tip_shown(h), "первое место указателя");
        point(h, 2, 0);
        assert!(!is_tip_shown(h), "указатель ушёл");
    });
}

/// Определение называет само себя - спрашиваются использования: список с видами мест; скрытые
/// виды помнятся до следующего списка.
#[test]
fn own_definition_asks_for_usages_and_hidden_kinds_are_remembered() {
    in_both_orders(FILES, |h| {
        caret(h, "b.rs", 2, 5);
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        let usages = json!([place(h, "b.rs", 2, 3), place(h, "b.rs", 3, 13)]);
        h.answers(REFERENCES, Ok(usages));
        h.key("Ctrl+B");
        h.settle();
        let head = menu(h).expect("использования").places.unwrap();
        assert!(head.title.starts_with("Использования"), "{}", head.title);
        assert_eq!(head.hidden, Some(0));
        h.key("6");
        assert_eq!(menu(h).unwrap().places.unwrap().hidden, Some(1 << 5));
        h.key("Esc");
        assert!(menu(h).is_none());
        h.key("Alt+F7");
        h.settle();
        assert_eq!(menu(h).unwrap().places.unwrap().hidden, Some(1 << 5));
    });
}

/// Реализации в библиотеках из файла проекта не показаны: подсказка, сколько их там.
#[test]
fn implementations_only_in_libraries_are_reported_and_not_listed() {
    in_both_orders(FILES, |h| {
        caret(h, "a.rs", 1, 6);
        h.answers(IMPLEMENTATION, Ok(json!([place(h, "vendor/c.rs", 0, 3)])));
        h.key("Ctrl+Alt+B");
        h.settle();
        assert!(is_tip_shown(h) && menu(h).is_none());
        assert_eq!(shown(h).0, "a.rs");
        let places = json!([place(h, "vendor/c.rs", 0, 3), place(h, "b.rs", 2, 3)]);
        h.answers(IMPLEMENTATION, Ok(places));
        h.key("Right");
        h.key("Ctrl+Alt+B");
        h.settle();
        assert_eq!(shown(h), ("b.rs".into(), at(2, 3)), "одно своё - переход");
    });
}

/// Свежий ответ после сохранённого обновляет открытый список.
#[test]
fn fresh_answer_replaces_the_rows_of_the_open_list() {
    in_both_orders(FILES, |h| {
        caret(h, "a.rs", 1, 6);
        let two = json!([place(h, "b.rs", 2, 3), place(h, "b.rs", 3, 13)]);
        h.answers(DEFINITION, Ok(two));
        h.key("Ctrl+B");
        h.settle();
        h.key("Esc");
        let three = json!([
            place(h, "b.rs", 0, 3),
            place(h, "b.rs", 2, 3),
            place(h, "b.rs", 3, 13)
        ]);
        h.answers(DEFINITION, Ok(three));
        h.key("Ctrl+B");
        assert_eq!(menu(h).expect("сохранённый - сразу").items.len(), 2);
        h.key("Down");
        h.settle();
        let list = menu(h).unwrap();
        assert_eq!(rows(&list)[0], ("fn alpha() {}".into(), "b.rs:1".into()));
        assert_eq!(list.items.len(), 3);
        let selected = &list.items[list.visible_items[list.selected].item];
        assert_eq!(
            selected.detail, "b.rs:4",
            "выбранное место остаётся выбранным"
        );
    });
}

/// Слово под указателем с Ctrl, у которого есть определение, - ссылка; Ctrl отпущен над тем же
/// местом - ссылки нет.
#[test]
fn word_under_ctrl_with_a_definition_is_a_link_until_ctrl_goes() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        h.point("a.rs", 1, 6);
        h.settle();
        assert_eq!(link(h, "a.rs"), None, "без Ctrl");
        h.hold("Ctrl");
        h.settle();
        assert_eq!(link(h, "a.rs"), Some((1, 4, 8)));
        h.hold("");
        assert_eq!(link(h, "a.rs"), None);
        h.answers(DEFINITION, Ok(json!([])));
        h.hold("Ctrl");
        h.point("a.rs", 0, 1);
        h.settle();
        assert_eq!(link(h, "a.rs"), None, "определения нет");
    });
}

/// Над ссылкой под Ctrl указатель - рука; без ссылки - текстовый.
#[test]
fn pointer_over_a_link_is_a_hand() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        h.point("a.rs", 1, 6);
        h.settle();
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text, "без Ctrl");
        h.hold("Ctrl");
        h.settle();
        assert_eq!(link(h, "a.rs"), Some((1, 4, 8)));
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Pointer,
            "ссылка под указателем"
        );
        h.point("a.rs", 1, 12);
        h.settle();
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text, "мимо ссылки");
        h.point("a.rs", 1, 6);
        h.settle();
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.hold("");
        h.settle();
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text, "Ctrl отпущен");
    });
}

/// Ссылка в тексте под Ctrl подчёркнута сразу, сервер не спрошен; Ctrl+B открывает её браузером.
#[test]
fn address_in_the_text_is_a_link_at_once_and_ctrl_b_opens_it() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        h.hold("Ctrl");
        h.point("a.md", 0, 8);
        assert_eq!(link(h, "a.md"), Some((0, 4, 25)));
        h.hold("");
        assert_eq!(link(h, "a.md"), None);
        caret(h, "a.md", 0, 8);
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(h.browsed(), ["https://example.com/x"]);
        assert!(h.take_requests(DEFINITION).is_empty());
    });
}

/// Ctrl+B на пространстве имён PHP - его каталог в дереве; каталога нет - подсказка.
#[test]
fn php_namespace_is_shown_in_the_tree_or_reported_missing() {
    in_both_orders(FILES, |h| {
        caret(h, "a.php", 1, 11);
        h.key("Ctrl+B");
        h.settle();
        assert!(
            h.tree().iter().any(|row| row.contains("Bots")),
            "{:?}",
            h.tree()
        );
        assert!(!is_tip_shown(h));
        caret(h, "a.php", 2, 11);
        h.key("Ctrl+B");
        h.settle();
        assert!(is_tip_shown(h));
    });
}

/// Поддельной сервер иерархии: `A` в `a.rs` наследует `B` из `b.rs`, у обоих метод `run`.
fn hierarchy(h: &mut Harness) {
    let mut able = default_capabilities();
    able["result"]["capabilities"]["typeHierarchyProvider"] = json!(true);
    h.set_initialize_result(Some(able));
    let (a, b) = (lsp::uri(&h.path("h/a.rs")), lsp::uri(&h.path("h/b.rs")));
    let range = |line: u32, column: u32| json!({"start": {"line": line, "character": column}, "end": {"line": line, "character": column + 1}});
    let item = move |name: &str| {
        let (uri, at) = match name {
            "A" => (&a, range(0, 7)),
            _ => (&b, range(0, 7)),
        };
        json!({"name": name, "kind": 5, "uri": uri, "range": at, "selectionRange": at})
    };
    let symbols = move |uri: &Value| {
        let (name, method) = match uri.as_str().unwrap().ends_with("a.rs") {
            true => ("A", 2),
            false => ("B", 1),
        };
        let run = json!({"name": "run", "kind": 6, "range": range(method, 7), "selectionRange": range(method, 7)});
        let whole =
            json!({"start": {"line": 0, "character": 0}, "end": {"line": 9, "character": 0}});

        json!([{"name": name, "kind": 5, "range": whole, "selectionRange": range(0, 7), "children": [run]}])
    };
    h.answers_with("textDocument/documentSymbol", move |params| {
        symbols(&params["textDocument"]["uri"])
    });
    let named = item.clone();
    h.answers_with("textDocument/prepareTypeHierarchy", move |params| {
        let uri = params["textDocument"]["uri"].as_str().unwrap();
        json!([named(if uri.ends_with("a.rs") { "A" } else { "B" })])
    });
    let named = item.clone();
    h.answers_with(
        "typeHierarchy/supertypes",
        move |params| match params["item"]["name"].as_str() {
            Some("A") => json!([named("B")]),
            _ => json!([]),
        },
    );
    h.answers_with(
        "typeHierarchy/subtypes",
        move |params| match params["item"]["name"].as_str() {
            Some("B") => json!([item("A")]),
            _ => json!([]),
        },
    );
}

const TYPES: &[(&str, &str)] = &[
    ("h/a.rs", "struct A;\nimpl A {\n    fn run() {}\n}\n"),
    ("h/b.rs", "struct B;\n    fn run() {}\n"),
];

fn signs(h: &Harness, name: &str) -> Vec<(usize, bool)> {
    let decor = h.see::<Decorations>(&(ComponentId::Nav, h.path(name)));
    let signs = decor.map(|it| {
        it.method_icons
            .iter()
            .map(|sign| (sign.line, sign.to_parent))
            .collect()
    });

    signs.unwrap_or_default()
}

/// Значок у метода по иерархии сервера: у наследника - вверх, у родителя - вниз; значки
/// сдвигаются вслед за правкой.
#[test]
fn method_signs_come_from_the_hierarchy_and_follow_edits() {
    in_both_orders(TYPES, |h| {
        hierarchy(h);
        h.open("h/a.rs", false);
        h.settle();
        assert_eq!(signs(h, "h/a.rs"), [(2, true)]);
        h.open("h/b.rs", true);
        h.settle();
        assert_eq!(signs(h, "h/b.rs"), [(1, false)]);
        caret(h, "h/a.rs", 0, 0);
        h.key("Enter");
        assert_eq!(signs(h, "h/a.rs"), [(3, true)], "до нового строения");
    });
}

/// Значок у метода ведёт к методу родителя; родителя правили после ответа о его структуре
/// файла - место сдвигается вслед за правкой.
#[test]
fn sign_leads_to_the_parent_method_moved_by_edits() {
    in_both_orders(TYPES, |h| {
        hierarchy(h);
        h.open("h/a.rs", false);
        h.open("h/b.rs", true);
        h.settle();
        caret(h, "h/b.rs", 0, 0);
        h.key("Enter");
        let path = h.path("h/a.rs");
        h.exec.send(NavMsg::MethodIconPressed { path, line: 2 });
        h.settle();
        assert_eq!(shown(h), ("b.rs".into(), at(2, 7)));
    });
}

/// Нажатие значка у метода мышью ведёт туда же.
#[test]
fn press_on_the_sign_leads_to_the_parent_method() {
    in_both_orders(TYPES, |h| {
        hierarchy(h);
        h.open("h/a.rs", false);
        h.settle();
        let area = h.text_area("h/a.rs");
        let mut sign = h.at(&area, 2, 0);
        // Середина значка: левее места сворачивания и полосы git.
        sign.x -= f64::from(TEXT_PAD + FOLD + GIT + MARK / 2.0);
        h.click_at(sign, crate::exec::input::Button::Left);
        h.settle();
        assert_eq!(shown(h), ("b.rs".into(), at(1, 7)));
    });
}

/// Ctrl+щелчок по слову - переход к определению.
#[test]
fn ctrl_click_goes_to_the_definition() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        h.hold("Ctrl");
        let area = h.text_area("a.rs");
        h.click(&area, 1, 6);
        h.settle();
        assert_eq!(shown(h), ("b.rs".into(), at(2, 3)));
    });
}

/// Для имени после `new` сервер называет класс и конструктор: переход - к первому.
#[test]
fn name_after_new_goes_to_the_first_place() {
    in_both_orders(FILES, |h| {
        caret(h, "n.rs", 1, 9);
        let places = json!([place(h, "b.rs", 2, 3), place(h, "b.rs", 3, 13)]);
        h.answers(DEFINITION, Ok(places));
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(shown(h), ("b.rs".into(), at(2, 3)));
        assert!(menu(h).is_none());
    });
}

/// Текст правили, пока сервер готовился: вопрос заново - у курсора.
#[test]
fn text_edited_while_the_server_comes_asks_again_at_the_cursor() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(None);
        caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(shown(h).0, "a.rs", "сервер молчит");
        h.key("x");
        h.servers_ready();
        h.settle();
        assert_eq!(shown(h), ("b.rs".into(), at(2, 3)));
        let asked = h.take_requests(DEFINITION);
        assert_eq!(asked.last().unwrap()["position"]["character"], 7);
    });
}

/// Ответ о местах, пришедший, когда показан другой текст, отброшен.
#[test]
fn places_of_a_text_no_longer_shown_are_dropped() {
    in_both_orders(FILES, |h| {
        caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        h.key("Ctrl+B");
        h.work();
        h.open("vendor/c.rs", false);
        h.settle();
        assert_eq!(shown(h).0, "c.rs");
    });
}

/// Ctrl+Z под указателем с Ctrl: слово под ним спрошено заново, ссылка - на нынешнем месте.
#[test]
fn edit_under_ctrl_asks_about_the_word_again() {
    in_both_orders(FILES, |h| {
        caret(h, "a.rs", 1, 0);
        h.key("x");
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        h.hold("Ctrl");
        h.point("a.rs", 1, 7);
        h.settle();
        assert_eq!(link(h, "a.rs"), Some((1, 5, 9)));
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(link(h, "a.rs"), Some((1, 4, 8)));
    });
}

/// Содержимое сдвинулось из-под неподвижного указателя с Ctrl - ссылка исчезает.
#[test]
fn content_removed_from_under_the_pointer_takes_the_link() {
    in_both_orders(FILES, |h| {
        h.open("long.rs", false);
        h.answers(DEFINITION, Ok(json!([place(h, "b.rs", 2, 3)])));
        h.hold("Ctrl");
        h.point("long.rs", 0, 1);
        h.settle();
        assert_eq!(link(h, "long.rs"), Some((0, 0, 4)));
        h.key("Ctrl+End");
        h.settle();
        assert_eq!(link(h, "long.rs"), None);
    });
}

/// Значок интерфейса - его реализации от места имени.
#[test]
fn sign_of_an_interface_asks_for_its_implementations() {
    in_both_orders(FILES, |h| {
        h.open("t.rs", false);
        h.settle();
        let interfaces = h.see::<Decorations>(&(ComponentId::Highlighting, h.path("t.rs")));
        let line = interfaces.and_then(|it| it.interface_names.first().map(|place| place.line));
        let line = line.expect("знак интерфейса");
        h.answers(IMPLEMENTATION, Ok(json!([place(h, "b.rs", 2, 3)])));
        let path = h.path("t.rs");
        h.exec.send(NavMsg::MethodIconPressed { path, line });
        h.settle();
        assert_eq!(h.take_requests(IMPLEMENTATION).len(), 1);
        assert_eq!(shown(h), ("b.rs".into(), at(2, 3)));
    });
}

/// Структура файла, пришедшая о прежнем тексте, значков не ставит: они бы встали на прежние строки.
#[test]
fn outline_of_a_former_text_raises_no_signs() {
    in_both_orders(TYPES, |h| {
        hierarchy(h);
        h.ask_open("h/a.rs", false);
        h.work();
        caret_here(h, "h/a.rs");
        h.key("Enter");
        h.work_on_replies();
        assert_eq!(signs(h, "h/a.rs"), []);
    });
}

/// Курсор - в начало уже открытого текста.
fn caret_here(h: &mut Harness, name: &str) {
    let area = h.text_area(name);
    h.click(&area, 0, 0);
}
