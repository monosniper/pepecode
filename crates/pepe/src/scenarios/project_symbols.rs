//! Поиск символа по проекту: кого спрашивают и когда, как сводятся ответы, переход к символу, что
//! видно, когда искать некому.

use std::path::PathBuf;

use pepe_ui::{
    draw::{Icon, Item, parts::FinderSpot},
    keys::KeyAction,
    text::{Phrase, UiText, t},
};
use serde_json::{Value, json};

use super::{
    harness::{Harness, default_capabilities, in_both_orders},
    panics::panic_at_every_point_in,
};
use crate::{
    config::view::Language,
    exec::{
        ComponentCall, ComponentId,
        input::{Action, Button, CursorIcon, HitSpot},
        view::{OpenCause, Point, PointerTarget},
    },
    popup::{msg::ItemIcon, view::OpenMenu},
    search::view::{INPUT_LINE, ResultsView, SearchKind, TYPING_DELAY},
    session::msg::SessionMsg,
    system::ServerEvent,
    texts::view::Caret,
};

const METHOD: &str = "workspace/symbol";

const FILES: &[(&str, &str)] = &[
    ("a.rs", "fn start() {}\n"),
    ("b.py", "start = 1\n"),
    (
        "src/run.rs",
        "// 😀 run\nstruct Runner;\n    /* 😀 */ fn run(x: u8) {\n    }\n",
    ),
];

fn range(start: (usize, usize), end: (usize, usize)) -> Value {
    json!({"start": {"line": start.0, "character": start.1},
           "end": {"line": end.0, "character": end.1}})
}

/// Возможности сервера, который ищет символы по проекту, если `can_search`.
fn capabilities(can_search: bool) -> Value {
    let mut result = default_capabilities();
    result["result"]["capabilities"]["workspaceSymbolProvider"] = json!(can_search);

    result
}

/// Символы файла `src/run.rs`: тип назван диапазоном имени, функция - всем своим телом.
fn symbols(root: &str) -> Vec<Value> {
    let uri = format!("file://{root}src/run.rs");

    vec![
        json!({"name": "run", "kind": 12, "containerName": "run",
            "location": {"uri": uri, "range": range((2, 4), (3, 5))}}),
        json!({"name": "Runner", "kind": 23, "location":
            {"uri": uri, "range": range((1, 7), (1, 13))}}),
    ]
}

/// Сервер отвечает символами, имена которых содержат набранное.
pub(super) fn prepare_server(h: &mut Harness) {
    h.set_initialize_result(Some(capabilities(true)));
    let root = h.path("").display().to_string();
    h.answers_with(METHOD, move |params| {
        let typed = params["query"].as_str().unwrap().to_lowercase();
        let is_found = |symbol: &Value| {
            let name = symbol["name"].as_str().unwrap().to_lowercase();

            name.contains(&typed)
        };

        symbols(&root).into_iter().filter(is_found).collect()
    });
}

/// Открывает `a.rs` и окошко поиска символа.
fn open_window(h: &mut Harness) {
    prepare_server(h);
    h.open("a.rs", false);
    h.key("Ctrl+T");
}

/// Набирает `text` и пережидает паузу; вопрос серверу ещё не ушёл.
fn type_and_pause(h: &mut Harness, text: &str) {
    h.type_in(text);
    h.advance_and_wake(TYPING_DELAY);
}

/// Проходит поиск символа от начала до перехода.
pub(super) fn find_symbol(h: &mut Harness) {
    h.key("Ctrl+T");
    type_and_pause(h, "run");
    h.settle();
    h.key("Down");
    h.key("Up");
    h.key("Enter");
    h.settle();
}

fn window_texts(h: &Harness) -> Vec<String> {
    h.rows(&INPUT_LINE)
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

fn shows(h: &Harness, text: &str) -> bool {
    window_texts(h).iter().any(|it| it == text)
}

fn rows(h: &Harness) -> ResultsView {
    h.prompt().unwrap().rows.unwrap()
}

fn queries(h: &Harness) -> Vec<String> {
    let requests = h.take_requests(METHOD).into_iter();

    requests
        .map(|params| params["query"].as_str().unwrap().to_owned())
        .collect()
}

fn caret(h: &Harness, name: &str) -> (usize, usize) {
    let position = h.see::<Caret>(&h.path(name)).unwrap().position;

    (position.line, position.column)
}

fn is_open(h: &Harness) -> bool {
    h.prompt().is_some_and(|it| it.kind == SearchKind::Symbol)
}

#[test]
fn typed_name_is_found_and_enter_leads_to_it() {
    in_both_orders(FILES, |h| {
        open_window(h);
        assert_eq!(h.focus(), INPUT_LINE);
        assert!(shows(h, t(UiText::FindSymbol)) && shows(h, "Ctrl+T"));
        assert!(shows(h, t(UiText::SymbolNameHint)));
        type_and_pause(h, "run");
        assert!(shows(h, t(UiText::Searching)));
        h.settle();
        let texts = window_texts(h);
        let row = |name: &str| texts.iter().position(|it| it == name).unwrap();
        // Точное имя выше; за набранным - имя, его контейнер и файл.
        let expected = ["run", "run", "run", "src/run.rs"];
        assert!(texts.windows(4).any(|it| it == expected), "{texts:?}");
        assert!(row("Runner") > row("run"));
        assert!(shows(h, &Phrase::Symbols(2).to_string()));
        let drawn = h.exec.drawn(&INPUT_LINE).next().unwrap();
        let has_icon = |icon| {
            let mut items = drawn.items().iter();

            items.any(|item| matches!(item, Item::Icon { icon: drawn, .. } if *drawn == icon))
        };
        assert!(has_icon(Icon::SymbolMethod) && has_icon(Icon::Class));
        // Сервер назвал всё тело функции: курсор встаёт на её имя, хотя файл закрыт.
        h.key("Enter");
        h.settle();
        assert!(!is_open(h));
        assert_eq!(caret(h, "src/run.rs"), (2, 15));
        assert_eq!(h.focus(), h.text_area("src/run.rs"));
        h.key("Alt+Left");
        assert_eq!(h.focus(), h.text_area("a.rs"), "переход - в истории");
        // Файл открыт: имя ищется в его нынешнем тексте.
        h.key("Ctrl+T");
        type_and_pause(h, "run");
        h.settle();
        h.key("Down");
        assert_eq!(rows(h).selected, 1);
        h.key("Up");
        h.key("Enter");
        h.settle();
        assert_eq!(caret(h, "src/run.rs"), (2, 15));
        h.key("Ctrl+T");
        type_and_pause(h, "runner");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(caret(h, "src/run.rs"), (1, 7), "назван диапазон имени");
    });
}

/// Пока набирают, серверы не спрашиваются; новый набор отменяет вопрос, на который ещё не ответили.
#[test]
fn typing_asks_after_the_pause_and_drops_the_former_question() {
    in_both_orders(FILES, |h| {
        open_window(h);
        h.type_in("ru");
        h.exec.wake();
        h.work();
        assert!(queries(h).is_empty(), "пауза не кончилась");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        let request = json!({"query": "ru", "searchKind": "allSymbols"});
        assert_eq!(h.take_requests(METHOD), [request], "не только типы");
        let cancelled_count = h.cancelled_requests();
        h.type_in("n");
        h.work();
        assert_eq!(h.cancelled_requests(), cancelled_count + 1);
        h.settle();
        assert_eq!(rows(h).count, 0, "ответ на прежнее не показан");
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(queries(h), ["run"]);
        assert_eq!(rows(h).count, 2);
        // Закрытое окошко тоже отменяет вопрос.
        type_and_pause(h, "n");
        h.work();
        let cancelled_count = h.cancelled_requests();
        h.key("Esc");
        h.work();
        assert_eq!(h.cancelled_requests(), cancelled_count + 1);
        assert_eq!(h.focus(), h.text_area("a.rs"));
        // Стёртое набранное очищает список, пробелы - не имя.
        h.key("Ctrl+T");
        type_and_pause(h, "run");
        h.settle();
        queries(h);
        let version = rows(h).version;
        assert!(version > 0);
        h.key("Ctrl+A");
        type_and_pause(h, " ");
        h.settle();
        assert!(queries(h).is_empty());
        assert_eq!(rows(h).count, 0);
        assert!(rows(h).version > version, "список сменился");
        assert!(shows(h, t(UiText::SymbolNameHint)));
    });
}

/// На повторный вопрос отвечает сохранённый ответ, а свежий приходит следом; выбор остаётся.
#[test]
fn repeated_question_is_answered_at_once() {
    in_both_orders(FILES, |h| {
        open_window(h);
        type_and_pause(h, "run");
        h.settle();
        h.key("Esc");
        h.key("Ctrl+T");
        type_and_pause(h, "run");
        assert_eq!(rows(h).count, 2, "до ответа сервера");
        h.key("Down");
        let uri = format!("file://{}", h.path("a.rs").display());
        let mut found = vec![json!({"name": "run", "kind": 12,
            "location": {"uri": uri, "range": range((0, 3), (0, 6))}})];
        found.extend(symbols(&h.path("").display().to_string()));
        h.answers(METHOD, Ok(json!(found.clone())));
        h.settle();
        assert_eq!((rows(h).count, rows(h).selected), (3, 2), "свежий ответ");
        // Одноимённый символ другого файла выбор не перехватывает.
        let mut ask_again = |answer: Vec<Value>| {
            h.key("Esc");
            h.key("Ctrl+T");
            type_and_pause(h, "run");
            h.answers(METHOD, Ok(json!(answer)));
            h.settle();

            (rows(h).count, rows(h).selected)
        };
        ask_again(found[1..].to_vec());
        assert_eq!(ask_again(found), (3, 1));
    });
}

#[test]
fn servers_answers_are_joined_in_one_list() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("b.py", false);
        open_window(h);
        assert_eq!(h.servers().len(), 2);
        type_and_pause(h, "run");
        h.settle();
        assert_eq!(queries(h), ["run", "run"], "спрошены оба");
        assert_eq!(rows(h).count, 4);
        let names: Vec<_> = (window_texts(h).into_iter())
            .filter(|it| it == "run" || it == "Runner")
            .collect();
        // Набранное, две функции с контейнерами и тип: четвёртая строка не поместилась.
        assert_eq!(names, ["run", "run", "run", "run", "run", "Runner"]);
    });
}

/// Без сервера, который ищет символы, окошка нет: причина - в строке статуса.
#[test]
fn nobody_to_ask_is_told_instead_of_an_empty_window() {
    in_both_orders(FILES, |h| {
        h.key("Ctrl+T");
        assert!(!is_open(h));
        let notice = |h: &Harness| h.notice().map(|it| it.0.to_owned());
        assert_eq!(notice(h).as_deref(), Some(t(UiText::NoRunningServer)));
        h.set_initialize_result(Some(capabilities(false)));
        h.open("a.rs", false);
        h.key("Ctrl+T");
        assert!(!is_open(h));
        assert_eq!(
            notice(h).as_deref(),
            Some(t(UiText::ServerCannotFindSymbols))
        );
    });
}

#[test]
fn window_waits_for_the_server_that_is_getting_ready() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.set_initialize_result(None);
        h.open("a.rs", false);
        h.key("Ctrl+T");
        assert!(is_open(h));
        assert!(shows(h, t(UiText::ServerPreparing)));
        type_and_pause(h, "run");
        h.settle();
        assert!(queries(h).is_empty());
        assert!(shows(h, t(UiText::ServerPreparing)));
        h.signal(|| ServerEvent::from_initialize(&mut capabilities(true)));
        h.settle();
        assert_eq!(queries(h), ["run"], "спрошен, как только готов");
        assert_eq!(rows(h).count, 2);
    });
}

/// Сервер отказал, остановился или проект закрыли, пока окошко открыто.
#[test]
fn refusal_and_death_of_the_server_are_told_in_the_window() {
    in_both_orders(FILES, |h| {
        open_window(h);
        let root = h.path("").display().to_string();
        h.set_initialize_result(Some(capabilities(true)));
        h.answers(METHOD, Err("занят"));
        type_and_pause(h, "run");
        h.settle();
        assert!(shows(h, "занят"));
        h.answers(METHOD, Ok(json!([])));
        type_and_pause(h, "x");
        h.settle();
        assert!(shows(h, t(UiText::NothingFound)));
        h.key("Enter");
        assert!(is_open(h), "открывать нечего");
        h.answers(METHOD, Ok(json!(symbols(&root))));
        type_and_pause(h, "y");
        h.settle();
        assert_eq!(rows(h).count, 2);
        h.servers_die();
        h.settle();
        assert!(is_open(h));
        assert!(shows(h, t(UiText::NoRunningServer)));
        assert_eq!(rows(h).count, 0, "символы остановленного сервера забыты");
    });
}

#[test]
fn list_is_walked_by_keys_and_pressed_with_the_mouse() {
    in_both_orders(FILES, |h| {
        open_window(h);
        let uri = format!("file://{}", h.path("src/run.rs").display());
        let many: Vec<Value> = (0..40)
            .map(|number| {
                json!({"name": format!("run{number:02}"), "kind": 12, "location":
                    {"uri": uri, "range": range((1, 7), (1, 13))}})
            })
            .collect();
        h.answers_with(METHOD, move |_| json!(many));
        type_and_pause(h, "run");
        h.settle();
        h.key("PageDown");
        let page = rows(h).selected;
        assert!(page > 1 && rows(h).top > 0.0);
        h.type_in("0");
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(
            (rows(h).selected, rows(h).top),
            (0, 0.0),
            "новый список - сверху"
        );
        assert!(shows(h, "run00"), "и сразу, без движения");
        h.key("PageDown");
        h.key("PageUp");
        assert_eq!(rows(h).selected, 0);
        let row = h.label(&INPUT_LINE, "run02");
        h.exec.move_pointer(row);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
        let spot = HitSpot::Finder(FinderSpot::Line(2));
        assert_eq!(hovered, Some((INPUT_LINE, spot)));
        h.wheel(row, 1.0);
        h.wait(2000);
        assert_eq!(rows(h).top, 3.0);
        let row = h.label(&INPUT_LINE, "run04");
        h.click_at(row, Button::Left);
        h.settle();
        assert!(!is_open(h));
        assert_eq!(caret(h, "src/run.rs"), (1, 7));
        assert_eq!(h.tabs(), "!a.rs *run.rs|");
    });
}

#[test]
fn symbol_opens_in_the_other_pane_and_its_shortcut_closes_the_window() {
    in_both_orders(FILES, |h| {
        open_window(h);
        h.key("Ctrl+T");
        assert!(!is_open(h));
        h.key("Ctrl+T");
        type_and_pause(h, "run");
        h.settle();
        h.key("Shift+Enter");
        h.settle();
        assert_eq!(h.tabs(), "*a.rs|!*run.rs");
        // Щелчок мимо окошка закрывает его.
        h.key("Ctrl+T");
        assert!(is_open(h));
        h.click_at(Point { x: 20.0, y: 300.0 }, Button::Left);
        assert!(!is_open(h));
    });
}

/// Сервер назвал только файл: он открывается без перехода.
#[test]
fn symbol_without_a_place_opens_its_file() {
    in_both_orders(FILES, |h| {
        open_window(h);
        let uri = format!("file://{}", h.path("src/run.rs").display());
        h.answers(
            METHOD,
            Ok(json!([{"name": "run", "kind": 12, "location": {"uri": uri}}])),
        );
        type_and_pause(h, "run");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.focus(), h.text_area("src/run.rs"));
        assert_eq!(caret(h, "src/run.rs"), (0, 0));
    });
}

/// Пока сервер впервые читает проект, он знает не все символы: вопрос уходит, когда он дочитал.
#[test]
fn project_scan_delays_the_question() {
    in_both_orders(FILES, |h| {
        use pepe_lib::lsp::Progress;
        prepare_server(h);
        h.open("a.rs", false);
        h.signal(|| ServerEvent::Progress(Progress::Begin, "scan".into(), None));
        h.settle();
        h.key("Ctrl+T");
        type_and_pause(h, "run");
        h.settle();
        assert!(queries(h).is_empty(), "проект ещё читается");
        assert!(shows(h, t(UiText::ServerPreparing)));
        h.signal(|| ServerEvent::Progress(Progress::End, "scan".into(), None));
        h.settle();
        h.wait(2000);
        h.settle();
        assert_eq!(queries(h), ["run"]);
        assert_eq!(rows(h).count, 2);
        assert_eq!(h.servers(), [Language::Rust]);
    });
}

#[test]
fn search_survives_a_panic_at_every_point() {
    for call in [
        ComponentCall::Handle,
        ComponentCall::Changed,
        ComponentCall::Input,
        ComponentCall::Deadline,
        ComponentCall::ComputeView,
    ] {
        let panic_count = panic_at_every_point_in(
            FILES,
            (ComponentId::Search, call),
            (
                |h| {
                    prepare_server(h);
                    h.open("a.rs", false);
                },
                find_symbol,
            ),
            |h, panic_name| {
                h.settle();
                h.key("Esc");
                assert!(h.prompt().is_none(), "{panic_name}");
                h.exec.wake();
                find_symbol(h);
                assert_eq!(caret(h, "src/run.rs"), (2, 15), "{panic_name}");
            },
        );
        assert!(panic_count > 0, "{call:?}");
    }
}

/// Меню открытого проекта предлагает поиск символа, а без проекта такого пункта нет.
#[test]
fn project_menu_opens_the_search() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("a.rs", false);
        h.menu_button();
        h.settle();
        h.key("Down");
        let menu = h.see::<OpenMenu>(&()).unwrap();
        let item = &menu.items[menu.selected];
        assert_eq!(item.text, KeyAction::FindSymbol.name());
        assert!(matches!(item.icon, Some(ItemIcon::Search)));
        h.key("Enter");
        h.settle();
        assert!(is_open(h));
        assert_eq!(h.focus(), INPUT_LINE);
        h.key("Esc");
        assert_eq!(h.focus(), h.text_area("a.rs"));
        h.close("a.rs");
        h.settle();
        h.exec.set_project(PathBuf::new());
        h.settle();
        let origin = OpenCause {
            action: Action::MainMenu,
            spot: HitSpot::Keyboard,
        };
        h.exec.send(SessionMsg::Menu { origin, at: None });
        h.settle();
        let items = &h.see::<OpenMenu>(&()).unwrap().items;
        let mut actions = items.iter().filter_map(|item| item.key);
        assert!(!actions.any(|action| action == KeyAction::FindSymbol));
    });
}

/// Прежний список ещё плавно едет, а вопрос о набранном уходит серверу в свой срок.
#[test]
fn question_goes_in_time_while_the_list_still_moves() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(Some(capabilities(true)));
        let uri = format!("file://{}", h.path("src/run.rs").display());
        let found: Vec<Value> = (0..60)
            .map(|line| {
                let range = range((line, 0), (line, 3));

                json!({"name": format!("run{line}"), "kind": 12,
                    "location": {"uri": uri, "range": range}})
            })
            .collect();
        h.answers(METHOD, Ok(json!(found)));
        h.open("a.rs", false);
        h.key("Ctrl+T");
        type_and_pause(h, "ru");
        h.settle();
        assert_eq!(rows(h).count, 60);
        assert_eq!(queries(h), ["ru"]);
        let row = h.label(&INPUT_LINE, "run1");
        h.key("n");
        h.advance_and_wake(TYPING_DELAY - std::time::Duration::from_millis(1));
        h.wheel(row, 3.0);
        assert!(h.exec.is_animating(), "список едет");
        h.wait(1);
        assert!(h.exec.is_animating(), "и ещё не доехал");
        h.work();
        assert_eq!(queries(h), ["run"]);
    });
}
