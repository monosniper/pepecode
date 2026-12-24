//! Структура файла: окошко символов файла, откуда берутся символы, переходы.

use lsp_types::request::{DocumentSymbolRequest, Request as _};
use pepe_core::{Command, TextPosition};
use pepe_ui::{
    draw::parts::FinderSpot,
    keys::KeyAction,
    text::{UiText, t},
};
use serde_json::{Value, json};

use super::harness::{Harness, default_capabilities, in_both_orders};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, HitSpot},
        view::PointerTarget,
    },
    file_outline::view::FileSymbols,
    files::view::TREE,
    highlighting::view::ParsedTree,
    popup::view::OpenMenu,
    search::view::{INPUT_LINE, ResultsView, SearchKind},
    texts::{
        msg::TextsMsg,
        view::{Caret, Text},
    },
};

/// Объявления видны и без сервера: в `a.rs` их отдаёт сервер, в `b.php` - только дерево разбора.
const FILES: &[(&str, &str)] = &[
    (
        "a.rs",
        "struct Alpha;\nimpl Alpha {\n    fn run() {\n        go();\n    }\n    fn stop() {}\n}\nfn free() {}\n",
    ),
    (
        "b.php",
        "<?php\nclass Beta {\n    function one() {\n        go();\n    }\n    function two() {}\n}\n",
    ),
    ("c.txt", "просто текст\n"),
    ("empty.rs", "\n"),
];

fn range(start: (usize, usize), end: (usize, usize)) -> Value {
    json!({"start": {"line": start.0, "character": start.1},
           "end": {"line": end.0, "character": end.1}})
}

fn symbol(name: &str, kind: u8, lines: (usize, usize), name_column: usize) -> Value {
    let (first, last) = lines;
    let name_end = name_column + name.len();

    json!({"name": name, "kind": kind, "range": range((first, 0), (last, 20)),
        "selectionRange": range((first, name_column), (first, name_end))})
}

/// Сервер отдаёт структуру `a.rs`: имена в ней с припиской, чтобы отличить её от дерева разбора.
fn prepare_server(h: &mut Harness) {
    h.set_initialize_result(Some(default_capabilities()));
    h.answers_with(DocumentSymbolRequest::METHOD, |params| {
        let uri = params["textDocument"]["uri"].as_str().unwrap();
        if !uri.ends_with("a.rs") {
            return json!([]);
        }
        let mut methods = symbol("impl Alpha", 19, (1, 6), 5);
        methods["children"] = json!([symbol("run", 6, (2, 4), 7), symbol("stop", 6, (5, 5), 7)]);

        json!([
            symbol("Alpha", 23, (0, 0), 7),
            methods,
            symbol("free", 12, (7, 7), 3)
        ])
    });
}

fn open_php(h: &mut Harness) {
    h.configure(|settings| {
        let module = crate::config::view::Language::Php.module();
        settings.languages[module] = true;
        settings.servers[module].command = "нет".into();
    });
    h.no_server(Some("не установлен"));
    h.open("b.php", false);
}

fn is_window_open(h: &Harness) -> bool {
    h.prompt()
        .is_some_and(|it| it.kind == SearchKind::FileSymbol)
}

fn rows(h: &Harness) -> ResultsView {
    h.prompt().unwrap().rows.unwrap()
}

fn shows(h: &Harness, text: &str) -> bool {
    h.rows(&INPUT_LINE).iter().any(|it| it.1 == text)
}

fn caret(h: &Harness, name: &str) -> (usize, usize) {
    let position = h.see::<Caret>(&h.path(name)).unwrap().position;

    (position.line, position.column)
}

fn notice(h: &Harness) -> Option<String> {
    h.notice().map(|it| it.0.to_owned())
}

/// Открывает окошко и переходит из него к символу.
pub(super) fn use_outline(h: &mut Harness) {
    h.key("Ctrl+Shift+O");
    h.settle();
    h.key("Enter");
    h.settle();
}

#[test]
fn window_shows_the_tree_and_narrows_it_by_the_typed() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.click(&h.text_area("a.rs"), 3, 10);
        h.take_requests(DocumentSymbolRequest::METHOD);
        h.key("Ctrl+Shift+O");
        assert!(is_window_open(h));
        assert!(shows(h, "Ctrl+Shift+O"));
        assert_eq!(
            (rows(h).count, rows(h).selected),
            (5, 2),
            "символ у курсора"
        );
        let lefts: Vec<_> = (h.rows(&INPUT_LINE).into_iter())
            .filter(|(_, text)| ["Alpha", "impl Alpha", "run"].contains(&&**text))
            .map(|(rect, _)| rect.x)
            .collect();
        assert_eq!(lefts[0], lefts[1]);
        assert_eq!(lefts[2], lefts[0] + 16.0, "вложенный - с отступом");
        assert!(
            h.take_requests(DocumentSymbolRequest::METHOD).is_empty(),
            "структура уже есть у крошек"
        );
        let version = rows(h).version;
        h.type_in("st");
        assert_eq!((rows(h).count, rows(h).selected), (2, 1), "с внешним");
        assert!(rows(h).version > version, "список сменился");
        assert!(shows(h, "impl Alpha") && shows(h, "stop") && !shows(h, "run"));
        h.key("Up");
        assert_eq!(rows(h).selected, 0);
        h.key("Down");
        h.key("Enter");
        h.settle();
        assert!(!is_window_open(h));
        assert_eq!(caret(h, "a.rs"), (5, 7));
        assert_eq!(h.focus(), h.text_area("a.rs"));
        h.key("Alt+Left");
        assert_eq!(caret(h, "a.rs"), (3, 10), "переход - в истории");
        // Ничего не подошло: строка об этом, а Enter никуда не ведёт.
        h.key("Ctrl+Shift+O");
        h.type_in("zzz");
        assert!(shows(h, t(UiText::NothingFound)));
        h.key("Enter");
        assert!(is_window_open(h));
        h.key("Ctrl+Shift+O");
        assert!(!is_window_open(h), "своё сочетание закрывает");
    });
}

#[test]
fn symbol_is_pressed_and_opened_in_the_other_pane() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.key("Ctrl+Shift+O");
        let row = h.label(&INPUT_LINE, "impl Alpha");
        h.exec.move_pointer(row);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
        let spot = HitSpot::Finder(FinderSpot::Line(1));
        assert_eq!(hovered, Some((INPUT_LINE, spot)));
        h.click_at(row, Button::Left);
        h.settle();
        assert_eq!(caret(h, "a.rs"), (1, 5));
        h.key("Ctrl+Shift+O");
        h.type_in("free");
        h.key("Shift+Enter");
        h.settle();
        assert_eq!(h.tabs(), "!*a.rs|");
        assert_eq!(caret(h, "a.rs"), (7, 3));
        // Вкладка не одна: файл переезжает в соседнюю панель.
        h.open("c.txt", false);
        h.open("a.rs", false);
        h.key("Ctrl+Shift+O");
        h.key("Shift+Enter");
        h.settle();
        assert_eq!(h.tabs(), "*c.txt|!*a.rs");
        h.key("Ctrl+Shift+O");
        h.key("Enter");
        h.settle();
        assert_eq!(h.tabs(), "*c.txt|!*a.rs", "без Shift - на месте");
    });
}

/// Без сервера символы берутся из дерева разбора, и только пока их показывают.
#[test]
fn declarations_stand_in_for_the_server() {
    in_both_orders(FILES, |h| {
        open_php(h);
        let path = h.path("b.php");
        assert_eq!(h.see::<FileSymbols>(&path), Some(&None), "не показывают");
        h.key("Ctrl+Shift+O");
        assert!(is_window_open(h));
        assert!(shows(h, t(UiText::ParsingFile)));
        h.settle();
        assert!(shows(h, "Beta") && shows(h, "one") && shows(h, "two"));
        h.type_in("two");
        h.key("Enter");
        h.settle();
        assert_eq!(caret(h, "b.php"), (5, 13));
        // Правка: место сдвигается за ней, хотя структура ещё прежняя.
        h.key("Ctrl+Home");
        h.key("Ctrl+Shift+O");
        h.settle();
        h.key("Esc");
        h.key("End");
        h.key("Enter");
        h.key("Ctrl+Shift+O");
        h.type_in("two");
        h.key("Enter");
        h.settle();
        assert_eq!(caret(h, "b.php"), (6, 13));
    });
}

/// Без файла и у файла без структуры окошка нет: причина - в строке статуса.
#[test]
fn window_that_has_nothing_to_show_tells_why() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        let refusal = |h: &mut Harness| {
            h.key("Ctrl+Shift+O");
            assert!(!is_window_open(h));

            notice(h)
        };
        assert_eq!(refusal(h).as_deref(), Some(t(UiText::FileNotOpen)));
        h.open("empty.rs", false);
        assert_eq!(refusal(h).as_deref(), Some(t(UiText::NoSymbolsInFile)));
        h.open("c.txt", false);
        assert_eq!(refusal(h).as_deref(), Some(t(UiText::NoFileOutline)));
    });
}

/// Правка меняет структуру, собранную без сервера: и для открытого заново окошка, и для открытого
/// раньше, чем текст разобран.
#[test]
fn window_shows_the_symbols_typed_after_it_was_closed() {
    in_both_orders(FILES, |h| {
        open_php(h);
        h.key("Ctrl+Shift+O");
        h.settle();
        assert_eq!(rows(h).count, 3);
        h.key("Esc");
        h.key("Ctrl+End");
        h.type_in("function last() {}");
        h.key("Ctrl+Shift+O");
        assert!(!shows(h, "last"), "разбор ещё идёт");
        h.settle();
        assert!(shows(h, "last"));
        assert_eq!((rows(h).count, rows(h).selected), (4, 3));
    });
}

/// Паника, пока объявления собирают: их собирают заново.
#[test]
fn panic_does_not_lose_the_declarations_on_their_way() {
    in_both_orders(FILES, |h| {
        open_php(h);
        h.key("Ctrl+Shift+O");
        h.panic_at(ComponentId::FileOutline, ComponentCall::Handle, 0);
        h.settle();
        h.assert_panicked();
        h.key("Esc");
        h.key("Ctrl+Shift+O");
        h.settle();
        assert!(shows(h, "Beta") && shows(h, "one") && shows(h, "two"));
    });
}

/// После паники собранные объявления и разобранное дерево остаются.
#[test]
fn panic_keeps_what_is_already_found() {
    in_both_orders(FILES, |h| {
        open_php(h);
        h.key("Ctrl+Shift+O");
        h.settle();
        let path = h.path("b.php");
        let symbols = h.see::<FileSymbols>(&path).unwrap().clone();
        assert!(symbols.is_some());
        h.panic_at(ComponentId::FileOutline, ComponentCall::Changed, 0);
        h.key("Esc");
        h.assert_panicked();
        assert_eq!(h.see::<FileSymbols>(&path), Some(&symbols));
        h.panic_at(ComponentId::Highlighting, ComponentCall::Changed, 0);
        h.open("c.txt", false);
        h.assert_panicked();
        assert!(h.see::<ParsedTree>(&path).is_some());
    });
}

/// Alt+2 не занято: ни в тексте, ни в дереве файлов оно ничего не меняет.
#[test]
fn alt_2_opens_nothing() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        let text = h.text("a.rs");
        for area in [h.text_area("a.rs"), TREE] {
            assert_eq!(h.focus(), area);
            h.key("Alt+2");
            h.settle();
            assert_eq!(h.focus(), area);
            assert!(h.visible(&TREE) && h.prompt().is_none());
            h.key("Alt+1");
        }
        assert_eq!(h.text("a.rs"), text);
    });
}

#[test]
fn project_menu_offers_the_window() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.menu_button();
        h.settle();
        let menu = h.see::<OpenMenu>(&()).unwrap();
        let actions: Vec<_> = menu.items.iter().filter_map(|it| it.key).collect();
        let expected = [
            KeyAction::ProjectOpen,
            KeyAction::FindSymbol,
            KeyAction::FindSymbolInFile,
        ];
        assert_eq!(actions, expected);
        h.key("Down");
        h.key("Down");
        h.key("Enter");
        h.settle();
        assert!(is_window_open(h));
        assert_eq!(h.focus(), INPUT_LINE);
    });
}

/// Структура от сервера пришла вместо собранной из дерева, пока пользователь выбирал: выбран тот
/// же символ, хотя строк стало больше.
#[test]
fn chosen_symbol_stays_chosen_when_the_symbols_change() {
    in_both_orders(FILES, |h| {
        open_php(h);
        h.key("Ctrl+Shift+O");
        h.settle();
        h.key("Down");
        h.key("Down");
        assert_eq!((rows(h).count, rows(h).selected), (3, 2), "two");
        let path = h.path("b.php");
        let revision = h.see::<Text>(&path).unwrap().revision();
        h.exec.send(TextsMsg::Edit {
            path,
            revision,
            command: Command::Append("function last() {}\n".into()),
            reveal: false,
        });
        let path = h.path("b.php");
        let revision = h.see::<Text>(&path).unwrap().revision();
        let start = TextPosition { line: 1, column: 0 };
        h.exec.send(TextsMsg::Edit {
            path,
            revision,
            command: Command::Replace(vec![(start, start, "function first() {}\n".into())]),
            reveal: false,
        });
        h.settle();
        assert_eq!((rows(h).count, rows(h).selected), (5, 3), "two");
        h.key("Enter");
        h.settle();
        assert_eq!(caret(h, "b.php"), (6, 13));
    });
}

/// Текст правлен, а структура ещё прежняя: выбран символ, в котором курсор стоит сейчас.
#[test]
fn symbol_under_the_caret_is_found_in_a_stale_outline() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.settle();
        h.click(&h.text_area("a.rs"), 0, 0);
        (0..3).for_each(|_| h.key("Enter"));
        // Строка `go();` метода `run`, а в прежней структуре на её месте `stop`.
        h.click(&h.text_area("a.rs"), 6, 8);
        h.key("Ctrl+Shift+O");
        assert_eq!((rows(h).count, rows(h).selected), (5, 2), "run");
    });
}
