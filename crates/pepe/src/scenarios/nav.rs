//! Переходы: определение, реализации, использования и список мест, ссылка под Ctrl, пространство
//! имён PHP, иерархия типов и значки у методов.

use crate::exec::input::CursorIcon;
use pepe_ui::draw::{
    Item,
    code::{FOLD, GIT, MARK, TEXT_PAD},
};
use std::time::Duration;

use pepe_core::TextPosition;
use pepe_lib::{lsp, nav::HINT_DURATION};
use serde_json::{Value, json};

use super::harness::{Harness, default_capabilities, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::HitSpot,
        view::{Area, AreaId, AreaKey, Point},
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

/// Длинный текст со словом `beta` в первой строке.
const LONG: &str =
    "beta();\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n";

const DEFINITION: &str = "textDocument/definition";
const OUTLINE: &str = "textDocument/documentSymbol";
const IMPLEMENTATION: &str = "textDocument/implementation";
const REFERENCES: &str = "textDocument/references";

const NAV_HINT: AreaKey = AreaKey {
    component: ComponentId::Nav,
    area: AreaId::InfoPopup,
};

/// Место в файле `name`, каким его присылает сервер.
pub(super) fn protocol_location(h: &Harness, name: &str, line: usize, character: usize) -> Value {
    let position = json!({"line": line, "character": character});

    json!({"uri": lsp::uri(&h.path(name)), "range": {"start": position, "end": position}})
}

/// Открывает текст `name` и ставит курсор щелчком.
fn place_caret(h: &mut Harness, name: &str, row: usize, cell: usize) {
    h.open(name, false);
    let area = h.text_area(name);
    h.click(&area, row, cell);
}

/// Имя показанного файла и место курсора в нём.
pub(super) fn current_location(h: &Harness) -> (String, TextPosition) {
    let path = h.see::<ShownFiles>(&()).and_then(|it| it.active()).unwrap();
    let position = h.see::<Caret>(path).unwrap().position;
    let name = path.file_name().unwrap().to_string_lossy().into_owned();

    (name, position)
}

fn position(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

fn open_menu(h: &Harness) -> Option<OpenMenuView> {
    h.see::<OpenMenu>(&()).cloned()
}

fn is_hint_shown(h: &Harness) -> bool {
    h.see::<Area>(&NAV_HINT).is_some()
}

fn link(h: &Harness, name: &str) -> Option<(usize, usize, usize)> {
    h.see::<Decorations>(&(ComponentId::Nav, h.path(name)))?
        .link
}

/// Текст строк меню и пояснения под ними.
fn menu_rows(menu: &OpenMenuView) -> Vec<(String, String)> {
    let row = |visible_item: &crate::popup::view::VisibleItem| {
        let item = &menu.items[visible_item.item];
        (item.text.clone(), item.detail.clone())
    };

    menu.visible_items.iter().map(row).collect()
}

/// Если место одно, Ctrl+B сразу переходит к нему. Столбец сервер считает в единицах протокола.
#[test]
fn ctrl_b_with_one_place_goes_there() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(current_location(h), ("b.rs".into(), position(2, 3)));
        assert!(open_menu(h).is_none() && !is_hint_shown(h));
    });
}

/// Если мест несколько, у курсора открывается их список. Когда файл закрыт, строки кода читаются с
/// диска. Выбор строки переходит к месту.
#[test]
fn several_places_are_listed_with_lines_of_a_closed_file() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 6);
        let places = json!([
            protocol_location(h, "b.rs", 2, 3),
            protocol_location(h, "b.rs", 3, 13)
        ]);
        h.answers(DEFINITION, Ok(places));
        h.key("Ctrl+B");
        h.settle();
        let menu = open_menu(h).expect("список мест");
        let header = menu.places.clone().unwrap();
        assert!(header.title.starts_with("Определения"), "{}", header.title);
        assert_eq!((header.name.as_str(), header.hidden_kinds), ("beta", None));
        let lines = [
            ("fn beta() {}".to_owned(), "b.rs:3".to_owned()),
            ("fn gamma() { beta(); }".into(), "b.rs:4".into()),
        ];
        assert_eq!(menu_rows(&menu), lines);
        let matches: Vec<_> = (menu.items.iter())
            .map(|it| it.code.as_ref().unwrap().match_range)
            .collect();
        assert_eq!(matches, [(3, 7), (13, 17)]);
        h.key("Down");
        h.key("Enter");
        h.settle();
        assert_eq!(current_location(h), ("b.rs".into(), position(3, 13)));
        assert!(open_menu(h).is_none());
    });
}

/// Строки кода в списке мест раскрашены по разбору своего файла.
#[test]
fn place_lines_are_colored_after_the_list_is_shown() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 6);
        let places = json!([
            protocol_location(h, "b.rs", 2, 3),
            protocol_location(h, "b.rs", 3, 13)
        ]);
        h.answers(DEFINITION, Ok(places));
        h.key("Ctrl+B");
        h.settle();
        let menu = open_menu(h).unwrap();
        let is_colored = menu
            .items
            .iter()
            .all(|it| !it.code.as_ref().unwrap().spans.is_empty());
        assert!(is_colored, "{:?}", menu.items);
    });
}

/// Если ничего не найдено, об этом говорит подсказка у курсора; она исчезает от клавиши, по сроку
/// или от движения указателя.
#[test]
fn nothing_found_is_reported_at_the_cursor_until_a_key_or_its_time() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([])));
        h.key("Ctrl+B");
        h.settle();
        assert!(is_hint_shown(h));
        assert_eq!(current_location(h), ("a.rs".into(), position(1, 6)));
        h.key("Right");
        assert!(!is_hint_shown(h));
        h.key("Ctrl+B");
        h.settle();
        assert!(is_hint_shown(h));
        h.advance_and_wake(HINT_DURATION - Duration::from_millis(100));
        assert!(is_hint_shown(h));
        h.advance_and_wake(Duration::from_millis(200));
        assert!(!is_hint_shown(h));
        h.key("Ctrl+B");
        h.settle();
        // Указатель двигается без паузы, чтобы подсказка исчезла от него, а не по сроку.
        let move_pointer = |h: &mut Harness, row, cell| {
            let point = h.at(&h.text_area("a.rs"), row, cell);
            h.exec.move_pointer(point);
            h.settle();
        };
        move_pointer(h, 0, 1);
        move_pointer(h, 0, 1);
        assert!(is_hint_shown(h), "первое место указателя");
        move_pointer(h, 2, 0);
        assert!(!is_hint_shown(h), "указатель ушёл");
    });
}

/// Ctrl+B на самом определении показывает использования. Скрытые в списке виды мест остаются
/// скрытыми и в следующем списке.
#[test]
fn own_definition_asks_for_usages_and_hidden_kinds_are_remembered() {
    in_both_orders(FILES, |h| {
        place_caret(h, "b.rs", 2, 5);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
        let usages = json!([
            protocol_location(h, "b.rs", 2, 3),
            protocol_location(h, "b.rs", 3, 13)
        ]);
        h.answers(REFERENCES, Ok(usages));
        h.key("Ctrl+B");
        h.settle();
        let header = open_menu(h).expect("использования").places.unwrap();
        assert!(
            header.title.starts_with("Использования"),
            "{}",
            header.title
        );
        assert_eq!(header.hidden_kinds, Some(0));
        h.key("6");
        assert_eq!(
            open_menu(h).unwrap().places.unwrap().hidden_kinds,
            Some(1 << 5)
        );
        h.key("Esc");
        assert!(open_menu(h).is_none());
        h.key("Alt+F7");
        h.settle();
        assert_eq!(
            open_menu(h).unwrap().places.unwrap().hidden_kinds,
            Some(1 << 5)
        );
    });
}

/// Реализации из библиотек для файла проекта не показываются: подсказка говорит, сколько их.
#[test]
fn implementations_only_in_libraries_are_reported_and_not_listed() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 6);
        h.answers(
            IMPLEMENTATION,
            Ok(json!([protocol_location(h, "vendor/c.rs", 0, 3)])),
        );
        h.key("Ctrl+Alt+B");
        h.settle();
        assert!(is_hint_shown(h) && open_menu(h).is_none());
        assert_eq!(current_location(h).0, "a.rs");
        let places = json!([
            protocol_location(h, "vendor/c.rs", 0, 3),
            protocol_location(h, "b.rs", 2, 3)
        ]);
        h.answers(IMPLEMENTATION, Ok(places));
        h.key("Right");
        h.key("Ctrl+Alt+B");
        h.settle();
        assert_eq!(
            current_location(h),
            ("b.rs".into(), position(2, 3)),
            "одно своё - переход"
        );
    });
}

/// Сохранённый ответ с одним местом переводит туда, а свежий с другими местами открывает список.
#[test]
fn fresh_answer_after_a_saved_jump_opens_the_list() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "a.rs", 0, 3)])));
        h.key("Ctrl+B");
        h.settle();
        place_caret(h, "a.rs", 1, 6);
        let fresh_places = json!([
            protocol_location(h, "a.rs", 0, 3),
            protocol_location(h, "b.rs", 2, 3)
        ]);
        h.answers(DEFINITION, Ok(fresh_places));
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(open_menu(h).expect("свежий - списком").items.len(), 2);
    });
}

/// Список открывается с сохранённым ответом, а пришедший свежий обновляет его строки.
#[test]
fn fresh_answer_replaces_the_rows_of_the_open_list() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 6);
        let saved_places = json!([
            protocol_location(h, "b.rs", 2, 3),
            protocol_location(h, "b.rs", 3, 13)
        ]);
        h.answers(DEFINITION, Ok(saved_places));
        h.key("Ctrl+B");
        h.settle();
        h.key("Esc");
        let fresh_places = json!([
            protocol_location(h, "b.rs", 0, 3),
            protocol_location(h, "b.rs", 2, 3),
            protocol_location(h, "b.rs", 3, 13)
        ]);
        h.answers(DEFINITION, Ok(fresh_places));
        h.key("Ctrl+B");
        assert_eq!(open_menu(h).expect("сохранённый - сразу").items.len(), 2);
        h.key("Down");
        h.settle();
        let menu = open_menu(h).unwrap();
        assert_eq!(
            menu_rows(&menu)[0],
            ("fn alpha() {}".into(), "b.rs:1".into())
        );
        assert_eq!(menu.items.len(), 3);
        let selected = &menu.items[menu.visible_items[menu.selected].item];
        assert_eq!(
            selected.detail, "b.rs:4",
            "выбранное место остаётся выбранным"
        );
    });
}

/// С Ctrl слово под указателем становится ссылкой, если у него есть определение, и перестаёт ею
/// быть, когда Ctrl отпущен.
#[test]
fn word_under_ctrl_with_a_definition_is_a_link_until_ctrl_goes() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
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

/// Над ссылкой с Ctrl указатель - рука, а в остальном тексте - обычный текстовый.
#[test]
fn pointer_over_a_link_is_a_hand() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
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

/// Адрес в тексте с Ctrl подчёркивается сразу, без вопроса серверу, а Ctrl+B открывает его в
/// браузере.
#[test]
fn address_in_the_text_is_a_link_at_once_and_ctrl_b_opens_it() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        h.hold("Ctrl");
        h.point("a.md", 0, 8);
        assert_eq!(link(h, "a.md"), Some((0, 4, 25)));
        h.hold("");
        assert_eq!(link(h, "a.md"), None);
        place_caret(h, "a.md", 0, 8);
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(h.browsed_links(), ["https://example.com/x"]);
        for (column, expected) in [(4, 1), (25, 1), (26, 0), (3, 0)] {
            h.key("Home");
            for _ in 0..column {
                h.key("Right");
            }
            assert_eq!(current_location(h).1.column, column);
            h.key("Ctrl+B");
            h.settle();
            assert_eq!(h.browsed_links().len(), expected, "курсор у {column}");
        }
        assert!(h.take_requests(DEFINITION).is_empty());
    });
}

/// Ctrl+B на пространстве имён PHP показывает его каталог в дереве, а если каталога нет -
/// подсказку.
#[test]
fn php_namespace_is_shown_in_the_tree_or_reported_missing() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.php", 1, 11);
        h.key("Ctrl+B");
        h.settle();
        assert!(
            h.tree().iter().any(|row| row.contains("Bots")),
            "{:?}",
            h.tree()
        );
        assert!(!is_hint_shown(h));
        place_caret(h, "a.php", 2, 11);
        h.key("Ctrl+B");
        h.settle();
        assert!(is_hint_shown(h));
    });
}

/// Запускает поддельный сервер, у которого `A` из `a.rs` наследует `B` из `b.rs` и у обоих есть
/// метод `run`.
fn start_hierarchy_server(h: &mut Harness) {
    let mut initialize_result = default_capabilities();
    initialize_result["result"]["capabilities"]["typeHierarchyProvider"] = json!(true);
    h.set_initialize_result(Some(initialize_result));
    let (child_uri, parent_uri) = (lsp::uri(&h.path("h/a.rs")), lsp::uri(&h.path("h/b.rs")));
    let range = |line: u32, column: u32| json!({"start": {"line": line, "character": column}, "end": {"line": line, "character": column + 1}});
    let item = move |name: &str| {
        let (uri, name_range) = match name {
            "A" => (&child_uri, range(0, 7)),
            _ => (&parent_uri, range(0, 7)),
        };
        json!({"name": name, "kind": 5, "uri": uri, "range": name_range, "selectionRange": name_range})
    };
    answer_outlines(h, 0);
    let hierarchy_item = item.clone();
    h.answers_with("textDocument/prepareTypeHierarchy", move |params| {
        let uri = params["textDocument"]["uri"].as_str().unwrap();
        json!([hierarchy_item(if uri.ends_with("a.rs") {
            "A"
        } else {
            "B"
        })])
    });
    let hierarchy_item = item.clone();
    h.answers_with(
        "typeHierarchy/supertypes",
        move |params| match params["item"]["name"].as_str() {
            Some("A") => json!([hierarchy_item("B")]),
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

/// Сервер отвечает структурой файлов `TYPES`; в `h/a.rs` она ниже на `shift` строк.
fn answer_outlines(h: &Harness, shift: u32) {
    h.answers_with(OUTLINE, move |params| {
        let uri = params["textDocument"]["uri"].as_str().unwrap();
        let (name, type_line, method_line) = match uri.ends_with("a.rs") {
            true => ("A", shift, shift + 2),
            false => ("B", 0, 1),
        };
        let range = |line: u32| json!({"start": {"line": line, "character": 7}, "end": {"line": line, "character": 8}});
        let file_range =
            json!({"start": {"line": 0, "character": 0}, "end": {"line": 9, "character": 0}});
        let method = json!({"name": "run", "kind": 6, "range": range(method_line), "selectionRange": range(method_line)});

        json!([{"name": name, "kind": 5, "range": file_range, "selectionRange": range(type_line), "children": [method]}])
    });
}

const TYPES: &[(&str, &str)] = &[
    ("h/a.rs", "struct A;\nimpl A {\n    fn run() {}\n}\n"),
    ("h/b.rs", "struct B;\n    fn run() {}\n"),
];

fn method_icons(h: &Harness, name: &str) -> Vec<(usize, bool)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Nav, h.path(name)));
    let decorations = decorations.expect("файл открыт, и его отметки опубликованы");
    let icons = decorations.method_icons.iter();

    icons.map(|icon| (icon.line, icon.to_parent)).collect()
}

/// Значок метода у наследника ведёт вверх, у родителя - вниз. Значки сдвигаются вслед за правкой.
#[test]
fn method_signs_come_from_the_hierarchy_and_follow_edits() {
    in_both_orders(TYPES, |h| {
        start_hierarchy_server(h);
        h.open("h/a.rs", false);
        h.settle();
        assert_eq!(method_icons(h, "h/a.rs"), [(2, true)]);
        h.open("h/b.rs", true);
        h.settle();
        assert_eq!(method_icons(h, "h/b.rs"), [(1, false)]);
        place_caret(h, "h/a.rs", 0, 0);
        h.key("Enter");
        assert_eq!(method_icons(h, "h/a.rs"), [(3, true)], "до нового строения");
    });
}

/// Значок ведёт к методу родителя, даже если файл родителя правили после ответа о его структуре:
/// место сдвигается вслед за правкой.
#[test]
fn sign_leads_to_the_parent_method_moved_by_edits() {
    in_both_orders(TYPES, |h| {
        start_hierarchy_server(h);
        h.open("h/a.rs", false);
        h.open("h/b.rs", true);
        h.settle();
        place_caret(h, "h/b.rs", 0, 0);
        h.key("Enter");
        let path = h.path("h/a.rs");
        h.exec.send(NavMsg::MethodIconPressed { path, line: 2 });
        h.settle();
        assert_eq!(current_location(h), ("b.rs".into(), position(2, 7)));
    });
}

/// Нажатие значка мышью ведёт к методу родителя.
#[test]
fn press_on_the_sign_leads_to_the_parent_method() {
    in_both_orders(TYPES, |h| {
        start_hierarchy_server(h);
        h.open("h/a.rs", false);
        h.settle();
        let area = h.text_area("h/a.rs");
        let mut icon_point = h.at(&area, 2, 0);
        // Значок стоит левее места сворачивания и полосы git; берётся его середина.
        icon_point.x -= f64::from(TEXT_PAD + FOLD + GIT + MARK / 2.0);
        h.click_at(icon_point, crate::exec::input::Button::Left);
        h.settle();
        assert_eq!(current_location(h), ("b.rs".into(), position(1, 7)));
    });
}

/// Щелчок с Ctrl по слову переходит к его определению.
#[test]
fn ctrl_click_goes_to_the_definition() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
        h.hold("Ctrl");
        let area = h.text_area("a.rs");
        h.click(&area, 1, 6);
        h.settle();
        assert_eq!(current_location(h), ("b.rs".into(), position(2, 3)));
    });
}

/// Для имени после `new` сервер называет и класс, и конструктор: переход ведёт к первому из них.
#[test]
fn name_after_new_goes_to_the_first_place() {
    in_both_orders(FILES, |h| {
        place_caret(h, "n.rs", 1, 9);
        let places = json!([
            protocol_location(h, "b.rs", 2, 3),
            protocol_location(h, "b.rs", 3, 13)
        ]);
        h.answers(DEFINITION, Ok(places));
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(current_location(h), ("b.rs".into(), position(2, 3)));
        assert!(open_menu(h).is_none());
    });
}

/// Текст правили, пока сервер запускался: вопрос задаётся о новом месте курсора.
#[test]
fn text_edited_while_the_server_comes_asks_again_at_the_cursor() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(None);
        place_caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(current_location(h).0, "a.rs", "сервер молчит");
        h.key("x");
        h.servers_ready();
        h.settle();
        assert_eq!(current_location(h), ("b.rs".into(), position(2, 3)));
        let requests = h.take_requests(DEFINITION);
        assert_eq!(requests.last().unwrap()["position"]["character"], 7);
    });
}

/// Ответ о местах отбрасывается, если к его приходу показан другой текст.
#[test]
fn places_of_a_text_no_longer_shown_are_dropped() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 6);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
        h.key("Ctrl+B");
        h.work();
        assert_eq!(h.take_requests(DEFINITION).len(), 1);
        h.open("vendor/c.rs", false);
        h.settle();
        assert_eq!(current_location(h).0, "c.rs");
        assert!(!h.tabs().contains("b.rs"), "{}", h.tabs());
    });
}

/// Правка под указателем с нажатым Ctrl: о слове спрошено заново, и ссылка стоит на его новом
/// месте.
#[test]
fn edit_under_ctrl_asks_about_the_word_again() {
    in_both_orders(FILES, |h| {
        place_caret(h, "a.rs", 1, 0);
        h.key("x");
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
        h.hold("Ctrl");
        h.point("a.rs", 1, 7);
        h.settle();
        assert_eq!(link(h, "a.rs"), Some((1, 5, 9)));
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(link(h, "a.rs"), Some((1, 4, 8)));
    });
}

/// Текст прокрутился под неподвижным указателем с нажатым Ctrl: ссылка исчезает.
#[test]
fn content_removed_from_under_the_pointer_takes_the_link() {
    in_both_orders(FILES, |h| {
        h.open("long.rs", false);
        h.answers(DEFINITION, Ok(json!([protocol_location(h, "b.rs", 2, 3)])));
        h.hold("Ctrl");
        h.point("long.rs", 0, 1);
        h.settle();
        assert_eq!(link(h, "long.rs"), Some((0, 0, 4)));
        h.key("Ctrl+End");
        h.settle();
        assert_eq!(link(h, "long.rs"), None);
    });
}

/// Значок интерфейса спрашивает реализации по месту его имени.
#[test]
fn sign_of_an_interface_asks_for_its_implementations() {
    in_both_orders(FILES, |h| {
        h.open("t.rs", false);
        h.settle();
        let decorations = h.see::<Decorations>(&(ComponentId::Highlighting, h.path("t.rs")));
        let line = decorations.and_then(|it| it.interface_names.first().map(|place| place.line));
        let line = line.expect("знак интерфейса");
        h.answers(
            IMPLEMENTATION,
            Ok(json!([protocol_location(h, "b.rs", 2, 3)])),
        );
        let path = h.path("t.rs");
        h.exec.send(NavMsg::MethodIconPressed { path, line });
        h.settle();
        assert_eq!(h.take_requests(IMPLEMENTATION).len(), 1);
        assert_eq!(current_location(h), ("b.rs".into(), position(2, 3)));
    });
}

/// Ответ о структуре прежнего текста не ставит значков: они встали бы не на свои строки.
#[test]
fn outline_of_a_former_text_raises_no_signs() {
    in_both_orders(TYPES, |h| {
        start_hierarchy_server(h);
        h.ask_open("h/a.rs", false);
        h.work();
        place_caret_at_start(h, "h/a.rs");
        assert_eq!(h.take_requests(OUTLINE).len(), 1, "структуру спросили");
        h.key("Enter");
        h.work_on_replies();
        assert_eq!(method_icons(h, "h/a.rs"), []);
        h.wait(1000);
        h.settle();
        let icons = [(2, true)];
        assert_eq!(method_icons(h, "h/a.rs"), icons, "ответ о нынешнем тексте");
    });
}

/// Ставит курсор в начало уже открытого текста.
fn place_caret_at_start(h: &mut Harness, name: &str) {
    let area = h.text_area(name);
    h.click(&area, 0, 0);
}

/// Из ответа об имени после `new` нужен один класс, только когда спрашивают определение:
/// использования и реализации показаны все.
#[test]
fn usages_and_implementations_after_new_are_all_listed() {
    for (method, key) in [(REFERENCES, "Alt+F7"), (IMPLEMENTATION, "Ctrl+Alt+B")] {
        in_both_orders(FILES, |h| {
            place_caret(h, "n.rs", 1, 9);
            let places = json!([
                protocol_location(h, "b.rs", 2, 3),
                protocol_location(h, "b.rs", 3, 13)
            ]);
            h.answers(method, Ok(places));
            h.key(key);
            h.settle();
            assert_eq!(h.take_requests(method).len(), 1, "{method}");
            let menu = open_menu(h).expect("список мест");
            assert_eq!(menu_rows(&menu).len(), 2, "{method}");
        });
    }
}

/// Файл переписали снаружи, и строк методов по прежней структуре уже не узнать: значков нет, пока
/// не придёт новая, даже если иерархия тем временем стала известна.
#[test]
fn signs_wait_for_a_fresh_outline_when_the_edits_are_unknown() {
    in_both_orders(TYPES, |h| {
        start_hierarchy_server(h);
        h.open("h/a.rs", false);
        h.settle();
        assert_eq!(method_icons(h, "h/a.rs"), [(2, true)]);
        let text = format!("\n\n\n{}", h.text("h/a.rs"));
        answer_outlines(h, 3);
        h.rewrite("h/a.rs", &text);
        h.watched_as(&[("h/a.rs", false)]);
        h.work();
        assert_eq!(method_icons(h, "h/a.rs"), []);
        // После сброса `Nav` составляет значки всех текстов заново.
        h.exec.panic_component(ComponentId::Nav);
        h.work();
        assert_eq!(method_icons(h, "h/a.rs"), []);
        h.advance_and_wake(crate::servers::view::TYPING_DELAY);
        h.settle();
        assert_eq!(method_icons(h, "h/a.rs"), [(5, true)], "структура пришла");
    });
}

/// Наведение на значок свёртки подсвечивает его, а не соседний значок реализаций.
#[test]
fn only_the_pointed_icon_of_the_line_is_lit() {
    in_both_orders(FILES, |h| {
        h.open("t.rs", false);
        h.settle();
        let area = h.text_area("t.rs");
        // Места подсвеченных кружков: левый и правый край.
        let lit_edges = |h: &Harness| -> Vec<(f64, f64)> {
            let active = h.exec.views().style().theme.active;
            let items = h.exec.drawn(&area).next().unwrap().items().to_vec();
            let lit_edges = |item: &Item| match item {
                Item::Round { edges, color, .. } if *color == active => {
                    Some((f64::from(edges.0), f64::from(edges.1)))
                }
                _ => None,
            };

            items.iter().filter_map(lit_edges).collect()
        };
        let text_start = h.at(&area, 0, 0);
        let area_left = crate::exec::place_of(&h.exec, &area).unwrap().x;
        for (offset, spot) in [
            (TEXT_PAD + FOLD / 2.0, HitSpot::Fold(0)),
            (
                TEXT_PAD + FOLD + GIT + MARK / 2.0,
                HitSpot::ImplementationIcon(0),
            ),
        ] {
            // `h.at` даёт точку внутри ячейки, а не её край.
            let x = text_start.x - f64::from(offset) - 3.0;
            h.exec.move_pointer(Point { x, ..text_start });
            assert_eq!(h.exec.views().hovered_spot(&area), Some(spot));
            let lit = lit_edges(h);
            assert_eq!(lit.len(), 1);
            assert!((lit[0].0..lit[0].1).contains(&(x - area_left)), "{lit:?}");
        }
    });
}
