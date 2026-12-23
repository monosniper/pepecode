//! Структура файла: окошко символов файла и вкладка панели файлов, откуда берутся символы, свёртка,
//! переходы, символ под курсором.

use lsp_types::request::{DocumentSymbolRequest, Request as _};
use pepe_ui::{
    draw::{
        DEFAULT_STYLE,
        parts::{FinderSpot, row_height},
    },
    keys::KeyAction,
    text::{UiText, t},
};
use serde_json::{Value, json};

use super::harness::{Harness, default_capabilities, in_both_orders};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, HitSpot},
        place_of,
        view::{Point, PointerTarget},
    },
    file_outline::view::{FileSymbols, OUTLINE_PANEL},
    files::view::{PANEL, PanelList, PanelTab, TREE},
    highlighting::view::ParsedTree,
    layout::view::FilesPanelWidth,
    popup::view::OpenMenu,
    search::view::{INPUT_LINE, ResultsView, SearchKind},
    texts::view::Caret,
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

/// Надписи, нарисованные в области.
fn texts(h: &Harness, area: &crate::exec::view::AreaKey) -> Vec<String> {
    h.rows(area).into_iter().map(|(_, text)| text).collect()
}

fn panel(h: &Harness) -> Vec<String> {
    texts(h, &OUTLINE_PANEL)
}

fn shows(h: &Harness, text: &str) -> bool {
    texts(h, &INPUT_LINE).iter().any(|it| it == text)
}

fn caret(h: &Harness, name: &str) -> (usize, usize) {
    let position = h.see::<Caret>(&h.path(name)).unwrap().position;

    (position.line, position.column)
}

fn notice(h: &Harness) -> Option<String> {
    h.notice().map(|it| it.0.to_owned())
}

/// Цвет подложки строки `row` панели; `None` - подложки нет.
fn row_fill(h: &Harness, row: usize) -> Option<u32> {
    use pepe_ui::draw::Item;
    let top = (row * row_height(1.0)) as i32;
    let drawn = h.exec.drawn(&OUTLINE_PANEL).next()?;
    let mut items = drawn.items().iter();

    items.find_map(|item| match item {
        Item::Round {
            top: row_top,
            color,
            ..
        } if *row_top == top => Some(*color),
        _ => None,
    })
}

/// Строка, отмеченная подложкой цвета `color`.
fn marked_row(h: &Harness, color: u32) -> Option<usize> {
    (0..panel(h).len()).find(|&row| row_fill(h, row) == Some(color))
}

fn current_row(h: &Harness) -> Option<usize> {
    marked_row(h, DEFAULT_STYLE.theme.shown)
}

fn selected_row(h: &Harness) -> Option<usize> {
    marked_row(h, DEFAULT_STYLE.theme.picked)
}

/// Точка стрелки строки `row` с вложенностью `depth`.
fn arrow(h: &Harness, row: usize, depth: usize) -> Point {
    let place = place_of(&h.exec, &OUTLINE_PANEL).unwrap();
    let height = row_height(1.0) as f64;

    Point {
        x: place.x + 12.0 + 22.0 * depth as f64,
        y: place.y + (row as f64 + 0.5) * height,
    }
}

/// Проходит окошко и панель структуры.
pub(super) fn use_outline(h: &mut Harness) {
    h.key("Ctrl+Shift+O");
    h.settle();
    h.type_in("a");
    h.key("Enter");
    h.settle();
    h.key("Alt+2");
    h.settle();
    for key in ["Down", "Up", "Left", "Right", "Enter"] {
        h.key(key);
        h.settle();
    }
    h.key("Alt+2");
    let row = arrow(h, 0, 0);
    h.exec.move_pointer(row);
    h.wheel(row, 1.0);
    h.click_at(row, Button::Left);
    h.settle();
    h.key("Alt+1");
    h.settle();
    h.key("Esc");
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
        h.key("Alt+2");
        h.settle();
        h.key("Shift+Enter");
        h.settle();
        assert_eq!(h.tabs(), "*c.txt|!*a.rs");
        h.key("Alt+2");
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

/// У файла без структуры окошка нет: причина - в строке статуса, а в панели - на месте списка.
#[test]
fn file_without_symbols_tells_why() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.key("Ctrl+Shift+O");
        assert!(!is_window_open(h));
        assert_eq!(notice(h).as_deref(), Some(t(UiText::NoFileOutline)));
        h.open("empty.rs", false);
        h.key("Ctrl+Shift+O");
        assert!(!is_window_open(h));
        assert_eq!(notice(h).as_deref(), Some(t(UiText::NoSymbolsInFile)));
        h.key("Alt+2");
        h.settle();
        // Причина нарисована приглушённо, как номера строк, поэтому сравнивается весь список.
        assert_eq!(panel(h), [t(UiText::NoSymbolsInFile)]);
        h.open("c.txt", false);
        assert_eq!(panel(h), [t(UiText::NoFileOutline)]);
        h.key("Ctrl+Shift+O");
        assert!(!is_window_open(h));
        h.open("a.rs", false);
        assert_eq!(panel(h).len(), 5, "панель показывает активный файл");
    });
}

#[test]
fn panel_follows_the_caret_and_leads_to_symbols() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.click_label(&PANEL, t(UiText::Outline));
        h.settle();
        assert_eq!(panel(h), ["Alpha", "impl Alpha", "run", "stop", "free"]);
        assert_eq!(h.focus(), OUTLINE_PANEL);
        h.click(&h.text_area("a.rs"), 3, 10);
        assert_eq!((current_row(h), selected_row(h)), (Some(2), None));
        h.key("Ctrl+End");
        assert_eq!(current_row(h), None, "курсор вне символов");
        let row = h.label(&OUTLINE_PANEL, "stop");
        h.exec.move_pointer(row);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(row, Button::Left);
        h.settle();
        assert_eq!(caret(h, "a.rs"), (5, 7));
        assert_eq!(h.focus(), h.text_area("a.rs"));
        assert_eq!(current_row(h), Some(3));
        // Клавиши: выбор начинается с символа под курсором.
        h.key("Alt+2");
        assert_eq!((h.focus(), selected_row(h)), (OUTLINE_PANEL, Some(3)));
        h.key("Up");
        h.key("Enter");
        h.settle();
        assert_eq!(caret(h, "a.rs"), (2, 7));
        h.key("Alt+2");
        h.key("Esc");
        assert_eq!(h.focus(), h.text_area("a.rs"));
        assert!(!panel(h).is_empty(), "Esc оставляет панель");
        h.click_label(&PANEL, t(UiText::Files));
        assert!(h.see::<PanelList>(&ComponentId::FileOutline).is_none());
        assert!(h.visible(&TREE));
    });
}

/// Строка под указателем подсвечена, а у символа без вложенных стрелки нет.
#[test]
fn pointer_marks_the_row_and_finds_the_arrow_by_its_edge() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.key("Alt+2");
        h.settle();
        h.key("Esc");
        let hovered_spot = |h: &Harness| {
            let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
            hovered.map(|it| it.1)
        };
        let left = place_of(&h.exec, &OUTLINE_PANEL).unwrap().x;
        // Стрелка с зазором кончается в 25 пикселях от края панели.
        for (row, x, spot) in [
            (1, 24.5, HitSpot::RowArrow(1)),
            (1, 25.5, HitSpot::Row(1)),
            (4, 12.0, HitSpot::Row(4)),
        ] {
            assert_eq!(row_fill(h, row), None);
            let y = arrow(h, row, 0).y;
            h.exec.move_pointer(Point { x: left + x, y });
            assert_eq!(hovered_spot(h), Some(spot));
            assert!(row_fill(h, row).is_some(), "под указателем");
            h.exec.move_pointer(Point {
                x: left + x,
                y: 5.0,
            });
        }
    });
}

/// Правка меняет структуру: и показанную, и ту, что собрана без сервера.
#[test]
fn panel_shows_the_symbols_typed_after_it_was_opened() {
    in_both_orders(FILES, |h| {
        open_php(h);
        h.key("Alt+2");
        h.settle();
        assert_eq!(panel(h), ["Beta", "one", "two"]);
        h.key("Esc");
        h.key("Ctrl+End");
        h.type_in("function last() {}");
        h.settle();
        assert_eq!(panel(h), ["Beta", "one", "two", "last"]);
        assert_eq!(current_row(h), Some(3));
    });
}

#[test]
fn closed_project_takes_the_panel_with_it() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.key("Alt+2");
        h.settle();
        let root = h.path("");
        h.exec.set_project(std::path::PathBuf::new());
        h.settle();
        let has_tab = |h: &Harness| h.see::<PanelTab>(&ComponentId::FileOutline).is_some();
        assert!(!has_tab(h));
        assert!(h.see::<PanelList>(&ComponentId::FileOutline).is_none());
        h.key("Alt+2");
        assert_eq!(notice(h).as_deref(), Some(t(UiText::NoProject)));
        h.exec.set_project(root);
        h.settle();
        assert!(has_tab(h));
        assert!(h.see::<PanelList>(&ComponentId::FileOutline).is_none());
    });
}

/// Паника, пока объявления собирают: их собирают заново.
#[test]
fn panic_does_not_lose_the_declarations_on_their_way() {
    in_both_orders(FILES, |h| {
        open_php(h);
        h.key("Alt+2");
        h.panic_at(ComponentId::FileOutline, ComponentCall::Input, 0);
        h.key("Down");
        h.assert_panicked();
        h.settle();
        assert_eq!(panel(h), ["Beta", "one", "two"]);
    });
}

/// После паники показанное, свёртки и собранные объявления остаются.
#[test]
fn panic_keeps_the_panel_as_it_was() {
    in_both_orders(FILES, |h| {
        open_php(h);
        h.key("Alt+2");
        h.settle();
        h.key("Home");
        h.key("Left");
        assert_eq!(panel(h), ["Beta"]);
        let path = h.path("b.php");
        let symbols = h.see::<FileSymbols>(&path).unwrap().clone();
        h.panic_at(ComponentId::FileOutline, ComponentCall::Input, 0);
        h.key("Down");
        h.assert_panicked();
        assert_eq!(h.see::<FileSymbols>(&path), Some(&symbols));
        assert_eq!(panel(h), ["Beta"]);
        assert!(h.see::<PanelTab>(&ComponentId::FileOutline).is_some());
        h.open("c.txt", false);
        h.open("b.php", false);
        h.settle();
        assert_eq!(panel(h), ["Beta"], "свёрнутое помнится");
        // Разобранное дерево тоже переживает панику.
        h.click_label(&PANEL, t(UiText::Files));
        h.panic_at(ComponentId::Highlighting, ComponentCall::Changed, 0);
        h.open("c.txt", false);
        h.assert_panicked();
        assert!(h.see::<ParsedTree>(&path).is_some());
    });
}

#[test]
fn symbols_are_folded_by_keys_and_by_the_arrow() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.click(&h.text_area("a.rs"), 3, 10);
        h.key("Alt+2");
        h.settle();
        assert_eq!(selected_row(h), Some(2));
        h.key("Left");
        assert_eq!(selected_row(h), Some(1), "к внешнему");
        h.key("Left");
        assert_eq!(panel(h), ["Alpha", "impl Alpha", "free"]);
        h.key("Left");
        assert_eq!(selected_row(h), Some(1), "внешнего нет");
        h.click(&h.text_area("a.rs"), 7, 4);
        h.key("Alt+2");
        assert_eq!((current_row(h), selected_row(h)), (None, Some(2)));
        h.key("Up");
        assert_eq!((current_row(h), selected_row(h)), (Some(2), Some(1)));
        h.click(&h.text_area("a.rs"), 3, 10);
        h.key("Alt+2");
        h.key("Right");
        assert_eq!(panel(h).len(), 5);
        h.key("Right");
        assert_eq!(selected_row(h), Some(2), "внутрь");
        h.key("Right");
        assert_eq!(selected_row(h), Some(2), "внутри ничего нет");
        let at = arrow(h, 1, 0);
        h.exec.move_pointer(at);
        let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
        assert_eq!(hovered, Some((OUTLINE_PANEL, HitSpot::RowArrow(1))));
        h.click_at(at, Button::Left);
        assert_eq!(panel(h), ["Alpha", "impl Alpha", "free"]);
        assert_eq!(selected_row(h), Some(1), "выбранный скрылся");
        assert_eq!(caret(h, "a.rs"), (3, 10), "стрелка не переходит");
        h.key("Esc");
        assert_eq!(current_row(h), Some(1), "курсор внутри свёрнутого");
        // Свёрнутое помнится, пока файл открыт, и правку переживает.
        h.open("c.txt", false);
        h.open("a.rs", false);
        assert_eq!(panel(h).len(), 3);
        h.close("a.rs");
        h.settle();
        h.open("a.rs", false);
        assert_eq!(panel(h).len(), 5);
    });
}

/// Свёрнут один символ: соседние развёрнуты, а выбор клавишами идёт к своему внешнему.
#[test]
fn neighbours_of_the_folded_symbol_stay_open() {
    let text = "<?php\nclass A {\n function a() {}\n}\nclass B {\n function b() {}\n}\n";
    in_both_orders(&[("b.php", text)], |h| {
        open_php(h);
        h.key("Alt+2");
        h.settle();
        assert_eq!(panel(h), ["A", "a", "B", "b"]);
        h.key("End");
        h.key("Left");
        assert_eq!(selected_row(h), Some(2));
        h.key("Left");
        assert_eq!(panel(h), ["A", "a", "B"]);
        assert_eq!(selected_row(h), Some(2), "выбор на свёрнутом");
        // Свёртка стрелкой: выбор остаётся на своём символе, хотя строка его сдвинулась.
        h.click_at(arrow(h, 0, 0), Button::Left);
        assert_eq!(panel(h), ["A", "B"]);
        assert_eq!(selected_row(h), Some(1));
        // Свёрнутый узнаётся и после правки, которая добавила соседа перед ним.
        h.key("Esc");
        h.key("Ctrl+Home");
        h.key("End");
        h.key("Enter");
        h.type_in("class N {}");
        h.settle();
        assert_eq!(panel(h), ["N", "A", "B"]);
        // Символ под курсором выбора у панели с фокусом не отнимает.
        h.key("Alt+2");
        h.key("Down");
        h.key("Right");
        assert_eq!((panel(h).len(), selected_row(h)), (4, Some(1)));
    });
}

/// Одноимённые символы сворачиваются порознь, а вложенные в разные - не путаются.
#[test]
fn namesakes_are_folded_apart() {
    let text = "<?php\nclass A {\n function a() {}\n}\nclass A {\n function a() {}\n}\n";
    in_both_orders(&[("b.php", text)], |h| {
        open_php(h);
        h.key("Alt+2");
        h.settle();
        assert_eq!(panel(h), ["A", "a", "A", "a"]);
        h.click_at(arrow(h, 2, 0), Button::Left);
        assert_eq!(panel(h), ["A", "a", "A"]);
        h.click_at(arrow(h, 0, 0), Button::Left);
        assert_eq!(panel(h), ["A", "A"]);
        h.click_at(arrow(h, 1, 0), Button::Left);
        assert_eq!(panel(h), ["A", "A", "a"]);
    });
}

#[test]
fn shortcuts_switch_the_panel_between_files_and_outline() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        let width = |h: &Harness| *h.see::<FilesPanelWidth>(&()).unwrap();
        h.key("Alt+2");
        h.settle();
        h.key("Alt+2");
        assert_eq!(width(h), 0.0, "второй раз сворачивает");
        h.key("Alt+2");
        assert!(width(h) > 0.0);
        assert_eq!(h.focus(), OUTLINE_PANEL);
        h.key("Alt+1");
        assert_eq!(h.focus(), TREE, "дерево вместо структуры");
        h.key("Alt+2");
        h.key("Esc");
        h.key("Alt+1");
        assert_eq!(h.focus(), TREE, "и когда фокус в тексте");
        // Поиск файла закрывает другие списки панели, а структуру - нет.
        h.key("Alt+2");
        h.key("Ctrl+Shift+N");
        h.work();
        h.key("Esc");
        assert!(h.see::<PanelList>(&ComponentId::FileOutline).is_some());
    });
}

#[test]
fn long_outline_scrolls_to_the_symbol_under_the_caret() {
    let text: String = (0..60)
        .map(|number| format!("fn f{number:02}() {{}}\n"))
        .collect();
    in_both_orders(&[("a.rs", &text)], |h| {
        let functions: Vec<Value> = (0..60)
            .map(|number| symbol(&format!("f{number:02}"), 12, (number, number), 3))
            .collect();
        h.answers(DocumentSymbolRequest::METHOD, Ok(json!(functions)));
        h.open("a.rs", false);
        h.key("Alt+2");
        h.settle();
        assert_eq!(panel(h)[0], "f00");
        h.key("PageDown");
        h.key("End");
        assert!(panel(h).contains(&"f59".to_owned()));
        h.key("Esc");
        h.key("Ctrl+Home");
        assert_eq!(panel(h)[0], "f00", "за курсором");
        let place = place_of(&h.exec, &OUTLINE_PANEL).unwrap();
        let inside = Point {
            x: place.x + 50.0,
            y: place.y + 50.0,
        };
        h.wheel(inside, 1.0);
        assert_eq!(h.exec.sleep_until(), Some(h.exec.now()), "движение идёт");
        h.wait(2000);
        assert_eq!(panel(h)[0], "f03");
        h.key("Ctrl+Shift+O");
        assert_eq!(panel(h)[0], "f03", "окошко прокрутку не сбивает");
        h.key("Esc");
        let above = Point {
            x: place.x + 50.0,
            y: place.y - 5.0,
        };
        h.wheel(above, 1.0);
        h.wait(2000);
        assert_eq!(panel(h)[0], "f06", "над шапкой");
    });
}

#[test]
fn project_menu_offers_the_window_and_the_panel() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        let mut choose = |action: KeyAction| {
            h.menu_button();
            h.settle();
            let menu = h.see::<OpenMenu>(&()).unwrap();
            let row = menu.items.iter().position(|it| it.key == Some(action));
            for _ in 0..row.unwrap() {
                h.key("Down");
            }
            h.key("Enter");
            h.settle();

            (is_window_open(h), h.focus())
        };
        assert_eq!(choose(KeyAction::FindSymbolInFile), (true, INPUT_LINE));
        assert_eq!(choose(KeyAction::PanelOutline), (false, OUTLINE_PANEL));
    });
}
