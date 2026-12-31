//! Переходы из подсказки о слове: имя типа под указателем ведёт к объявлению, встроенный тип - нет,
//! а подсказка держится, пока указатель идёт к ней и стоит на ней.

use pepe_ui::draw::Item;
use serde_json::{Value, json};

use super::{
    diag,
    harness::{self, Harness, default_capabilities, in_both_orders},
    nav::{current_location, protocol_location},
    panics::panic_at_every_point_in,
};
use crate::{
    config::view::Language,
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, Mods},
        view::Point,
    },
    hints::view::HOVER_CARD,
    popup::view::OpenMenu,
};

const SYMBOL: &str = "workspace/symbol";

const FILES: &[(&str, &str)] = &[
    (
        "a.php",
        "<?php\nuse App\\Auth\\OriginContext;\n\n$service->getProfile();\n$other->load();\n",
    ),
    (
        "context.php",
        "<?php\nnamespace App\\Auth;\n\nfinal class OriginContext\n{\n}\n",
    ),
    ("old.php", "<?php\nclass OriginContext {}\n"),
    (
        "profile.php",
        "<?php\ninterface OriginProfileInterface {}\n",
    ),
    ("missing.php", "<?php\nclass OriginNotFoundException {}\n"),
];

const HOVER: &str = "```php\n<?php\nclass Service {\n    public function getProfile(string $token, \
                     ?OriginContext $context): OriginProfileInterface;\n}\n```\nНет токена - \
                     `OriginNotFoundException`, а `UnknownThing` неизвестно.";

const SIGNATURE: &str =
    "public function getProfile(string $token, ?OriginContext $context): OriginProfileInterface;";

/// Символ, который сервер назвал диапазоном от начала строки `line` до её конца.
fn symbol(
    h: &Harness,
    (name, kind, container): (&str, u32, &str),
    file: &str,
    line: usize,
) -> Value {
    let mut location = protocol_location(h, file, line, 0);
    location["range"]["end"] = json!({"line": line, "character": 100});

    json!({"name": name, "kind": kind, "containerName": container, "location": location})
}

/// Сервер PHP ищет символы по проекту, а о слове отвечает разметкой `hover`.
fn prepare_server(h: &mut Harness, hover: &str) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.servers[module].command = "intelephense --stdio".into();
        settings.languages[module] = true;
        settings.inlays = false;
    });
    let mut capabilities = default_capabilities();
    capabilities["result"]["capabilities"]["workspaceSymbolProvider"] = json!(true);
    h.set_initialize_result(Some(capabilities));
    let contents = json!({"contents": {"kind": "markdown", "value": hover}});
    h.answers("textDocument/hover", Ok(contents));
    let symbols = [
        symbol(h, ("OriginContext", 5, "App\\Auth"), "context.php", 3),
        symbol(h, ("OriginContext", 5, "Old"), "old.php", 1),
        symbol(h, ("OriginProfileInterface", 11, ""), "profile.php", 1),
        symbol(h, ("OriginNotFoundException", 5, ""), "missing.php", 1),
        symbol(h, ("getProfile", 12, ""), "profile.php", 1),
        symbol(h, ("string", 5, ""), "profile.php", 1),
    ];
    h.answers(SYMBOL, Ok(json!(symbols)));
}

/// Показывает подсказку `hover` о `getProfile`.
fn show_hint(h: &mut Harness, hover: &str) {
    prepare_server(h, hover);
    h.open("a.php", false);
    h.settle();
    h.point("a.php", 3, 12);
    h.settle();
    assert!(h.hint().is_some());
}

/// Подсказка о методе, а указатель - на имени типа в ней.
fn point_at_type(h: &mut Harness) {
    show_hint(h, HOVER);
    move_to(h, "OriginContext");
}

/// Точка на имени `name` в первой надписи карточки, где оно есть.
fn name_point(h: &Harness, name: &str) -> Point {
    let rows = h.rows(&HOVER_CARD);
    let row = rows.iter().find(|(_, text)| text.contains(name));
    let (rect, line) = row.unwrap_or_else(|| panic!("{name}: {rows:?}"));
    let start = line[..line.find(name).unwrap()].chars().count();
    let middle = start as f64 + name.chars().count() as f64 / 2.0;

    Point {
        x: rect.x + rect.width * middle / line.chars().count() as f64,
        y: rect.y + rect.height / 2.0,
    }
}

fn move_to(h: &mut Harness, name: &str) {
    let point = name_point(h, name);
    h.exec.move_pointer(point);
    h.settle();
}

/// Сколько черт под именами в карточке. Черта под замечанием идёт во всю её ширину.
fn underline_count(h: &Harness) -> usize {
    let is_underline = |item: &&Item| match item {
        Item::Fill { edges, height, .. } => *height == 1 && edges.1 - edges.0 < 250.0,
        _ => false,
    };
    let lists = h.exec.drawn(&HOVER_CARD);

    lists
        .map(|list| list.items().iter().filter(is_underline).count())
        .sum()
}

fn is_link_hovered(h: &Harness) -> bool {
    let is_underlined = underline_count(h) > 0;
    assert_eq!(
        is_underlined,
        h.exec.cursor_icon() == CursorIcon::Pointer,
        "рука и подчёркивание - вместе"
    );

    is_underlined
}

fn queries(h: &Harness) -> Vec<String> {
    let requests = h.take_requests(SYMBOL).into_iter();

    requests
        .map(|params| params["query"].as_str().unwrap().to_owned())
        .collect()
}

/// Имя типа под указателем ищется, подчёркивается и ведёт к объявлению: из одноимённых - к тому,
/// что подключено в файле.
#[test]
fn type_name_opens_its_declaration() {
    in_both_orders(FILES, |h| {
        show_hint(h, HOVER);
        assert!(queries(h).is_empty(), "до наведения ничего не ищется");
        assert_eq!(underline_count(h), 0);
        move_to(h, "OriginContext");
        assert_eq!(queries(h), ["OriginContext"]);
        assert!(is_link_hovered(h));
        let at = name_point(h, "OriginContext");
        h.click_at(at, Button::Left);
        h.settle();
        let (file, position) = current_location(h);
        assert_eq!(
            (&*file, position.line, position.column),
            ("context.php", 3, 12)
        );
        assert_eq!(h.hint(), None, "подсказка закрыта");
        assert_eq!(h.tabs(), "!a.php *context.php|");
        h.key("Ctrl+Alt+Left");
        h.settle();
        assert_eq!(
            current_location(h).0,
            "a.php",
            "к подсказке можно вернуться"
        );
    });
}

#[test]
fn builtin_type_and_own_name_and_unknown_name_are_plain_text() {
    in_both_orders(FILES, |h| {
        show_hint(h, HOVER);
        for name in ["string", "getProfile", "token", "function"] {
            move_to(h, name);
            assert!(!is_link_hovered(h), "{name}");
            let at = name_point(h, name);
            h.click_at(at, Button::Left);
            h.settle();
            assert!(h.hint().is_some(), "{name}");
        }
        assert!(queries(h).is_empty());
        move_to(h, "UnknownThing");
        assert_eq!(queries(h), ["UnknownThing"]);
        assert!(!is_link_hovered(h));
        let at = name_point(h, "UnknownThing");
        h.click_at(at, Button::Left);
        h.settle();
        assert_eq!(current_location(h).0, "a.php");
        assert!(h.hint().is_some());
    });
}

/// По пути от слова к подсказке указатель проходит зазор между ними, а внутри подсказки - любые
/// места.
#[test]
fn hint_stays_while_the_pointer_goes_to_it() {
    in_both_orders(FILES, |h| {
        show_hint(h, HOVER);
        let word = h.code("a.php", (3, 12));
        let target = name_point(h, "OriginProfileInterface");
        // Карточка и зазор стоят над словом или под ним: шаг меньше зазора.
        let steps = (target.y - word.y).abs().ceil() as usize;
        for step in 0..=steps {
            let share = step as f64 / steps as f64;
            h.exec.move_pointer(Point {
                x: word.x,
                y: word.y + (target.y - word.y) * share,
            });
            h.settle();
            assert!(h.hint().is_some(), "шаг {step} из {steps}");
        }
        h.wait(5000);
        h.settle();
        h.exec.move_pointer(target);
        h.settle();
        assert!(h.hint().is_some() && is_link_hovered(h));
        h.exec.move_pointer(Point { x: 400.0, y: 5.0 });
        assert_eq!(h.hint(), None, "ушёл и со слова, и с подсказки");
    });
}

#[test]
fn ctrl_click_opens_the_declaration_in_the_other_pane() {
    in_both_orders(FILES, |h| {
        point_at_type(h);
        h.hold("Ctrl");
        h.settle();
        assert!(h.hint().is_some(), "с Ctrl подсказка остаётся");
        assert!(is_link_hovered(h));
        let at = name_point(h, "OriginContext");
        h.click_at(at, Button::Left);
        h.hold("");
        h.settle();
        assert_eq!(h.tabs(), "*a.php|!*context.php");
        assert_eq!(h.hint(), None);
    });
}

#[test]
fn class_name_of_the_description_opens_its_declaration() {
    in_both_orders(FILES, |h| {
        show_hint(h, HOVER);
        let name = "OriginNotFoundException";
        move_to(h, name);
        assert!(is_link_hovered(h));
        h.click_label(&HOVER_CARD, name);
        h.settle();
        assert_eq!(current_location(h).0, "missing.php");
    });
}

/// Объявление, найденное однажды, второй раз не ищется, пока проект прежний.
#[test]
fn found_declaration_is_remembered() {
    in_both_orders(FILES, |h| {
        point_at_type(h);
        move_to(h, "OriginProfileInterface");
        assert_eq!(queries(h).len(), 2);
        move_to(h, "OriginContext");
        assert!(is_link_hovered(h));
        assert!(queries(h).is_empty(), "помнит подсказка");
        h.point("a.php", 0, 0);
        assert_eq!(h.hint(), None);
        h.point("a.php", 3, 12);
        h.settle();
        let at = name_point(h, "OriginContext");
        h.exec.move_pointer(at);
        let finished_works = h.run_works();
        h.finish(finished_works);
        assert!(is_link_hovered(h), "сохранённый ответ сервера");
    });
}

/// Файл не говорит, какое из одноимённых нужно: их показывает список, как у перехода к определению.
/// С Ctrl выбранное открывается в соседней панели.
#[test]
fn several_declarations_are_listed() {
    let hover = "```php\n<?php\nfunction getProfile(): Same;\n```";
    for is_ctrl_held in [false, true] {
        in_both_orders(FILES, |h| {
            show_hint(h, hover);
            let symbols = [
                symbol(h, ("Same", 5, "A"), "context.php", 3),
                symbol(h, ("Same", 5, "B"), "old.php", 1),
            ];
            h.answers(SYMBOL, Ok(json!(symbols)));
            move_to(h, "Same");
            assert!(is_link_hovered(h));
            if is_ctrl_held {
                h.hold("Ctrl");
            }
            let at = name_point(h, "Same");
            h.click_at(at, Button::Left);
            h.hold("");
            h.settle();
            assert_eq!(h.hint(), None);
            let menu = h.see::<OpenMenu>(&()).expect("список");
            assert_eq!(menu.items.len(), 2);
            h.key("Down");
            h.key("Enter");
            h.settle();
            let expected_tabs = match is_ctrl_held {
                true => "*a.php|!*old.php",
                false => "!a.php *old.php|",
            };
            assert_eq!(h.tabs(), expected_tabs);
        });
    }
}

/// Сервер назвал место ссылкой: символы проекта не спрашиваются, а сама ссылка выглядит текстом.
#[test]
fn link_given_by_the_server_goes_first() {
    in_both_orders(FILES, |h| {
        let address = pepe_lib::lsp::uri(&h.path("old.php"));
        let hover = format!(
            "```php\n<?php\nfunction getProfile(): OriginContext;\n```\nСм. [OriginContext]({}#L2).",
            address.as_str()
        );
        show_hint(h, &hover);
        assert_eq!(underline_count(h), 0, "без наведения - обычный текст");
        move_to(h, "OriginContext");
        assert!(is_link_hovered(h));
        let in_text = h.label(&HOVER_CARD, "OriginContext");
        h.exec.move_pointer(in_text);
        h.settle();
        assert!(is_link_hovered(h));
        assert!(queries(h).is_empty());
        h.click_label(&HOVER_CARD, "OriginContext");
        h.settle();
        let (file, position) = current_location(h);
        assert_eq!((&*file, position.line, position.column), ("old.php", 1, 6));
        assert!(h.browsed_links().is_empty());
    });
}

/// Файл из ссылки открыт с правками: место имени берётся из вкладки, а не с диска.
#[test]
fn link_into_an_edited_file_leads_to_the_shown_name() {
    in_both_orders(FILES, |h| {
        h.open("old.php", false);
        h.key("Down");
        h.type_in("final ");
        let address = pepe_lib::lsp::uri(&h.path("old.php"));
        let hover = format!(
            "```php\n<?php\nfunction getProfile(): OriginContext;\n```\nСм. [OriginContext]({}#L2).",
            address.as_str()
        );
        show_hint(h, &hover);
        move_to(h, "OriginContext");
        h.click_label(&HOVER_CARD, "OriginContext");
        h.settle();
        let (file, position) = current_location(h);
        assert_eq!((&*file, position.line, position.column), ("old.php", 1, 12));
    });
}

/// Сервер символов не ищет или отказал: имя остаётся текстом, а после отказа спрашивается снова.
#[test]
fn refused_name_is_plain_text_and_is_asked_again() {
    in_both_orders(FILES, |h| {
        show_hint(h, HOVER);
        h.answers(SYMBOL, Err("занят"));
        move_to(h, "OriginContext");
        assert!(!is_link_hovered(h));
        assert!(h.notice().is_none(), "вопрос был фоновым");
        let symbols = [symbol(h, ("OriginContext", 5, ""), "old.php", 1)];
        h.answers(SYMBOL, Ok(json!(symbols)));
        move_to(h, "string");
        move_to(h, "OriginContext");
        assert!(is_link_hovered(h));
    });
}

/// Замечание под указателем - часть подсказки: вместе с ней оно остаётся и уходит.
#[test]
fn problem_stays_with_the_hint_under_the_pointer() {
    in_both_orders(FILES, |h| {
        prepare_server(h, HOVER);
        h.open("a.php", false);
        h.settle();
        diag::send_problems(h, "a.php", &[diag::problem(3, (10, 20), "нет метода")]);
        h.point("a.php", 3, 12);
        h.settle();
        let has_problem = |h: &Harness| {
            let mut lines = h.exec.drawn(&HOVER_CARD).flat_map(harness::lines);

            lines.any(|(_, text)| text == "нет метода")
        };
        assert!(has_problem(h));
        move_to(h, "OriginContext");
        assert!(has_problem(h) && is_link_hovered(h));
        h.exec.modifiers(Mods::CTRL);
        assert!(has_problem(h));
        h.exec.modifiers(Mods::default());
        h.exec.move_pointer(Point { x: 400.0, y: 5.0 });
        h.settle();
        assert_eq!(h.exec.drawn(&HOVER_CARD).count(), 0);
        // Щелчок по имени закрывает подсказку вместе с замечанием.
        h.point("a.php", 3, 12);
        h.settle();
        let at = name_point(h, "OriginContext");
        h.exec.move_pointer(at);
        h.settle();
        h.click_at(at, Button::Left);
        assert_eq!(h.exec.drawn(&HOVER_CARD).count(), 0);
    });
}

/// Подпись, которая не помещается в редактор, стоит по параметру на строку, а в широком - одной
/// строкой.
#[test]
fn long_signature_is_split_by_its_parameters() {
    in_both_orders(FILES, |h| {
        let code_rows = |h: &Harness| -> Vec<String> {
            let rows = h.rows(&HOVER_CARD).into_iter().map(|row| row.1);

            rows.take_while(|text| !text.contains("токена")).collect()
        };
        show_hint(h, HOVER);
        assert_eq!(
            code_rows(h),
            [
                "public function getProfile(",
                "string $token,",
                "?OriginContext $context",
                "): OriginProfileInterface;",
            ]
        );
        h.resize(1600.0, 800.0);
        h.point("a.php", 0, 0);
        h.point("a.php", 3, 12);
        h.settle();
        assert_eq!(code_rows(h), [SIGNATURE]);
        move_to(h, "OriginContext");
        assert!(is_link_hovered(h));
    });
}

/// Паника при вопросе об имени, при ответе и при щелчке редактора не ломает: имя снова ведёт к
/// объявлению.
#[test]
fn panic_around_the_name_is_survived() {
    let follow_name = |h: &mut Harness| {
        let at = name_point(h, "OriginContext");
        h.exec.move_pointer(at);
        h.settle();
        h.click_at(at, Button::Left);
        h.settle();
    };
    for (component, call) in [
        (ComponentId::Hints, ComponentCall::Input),
        (ComponentId::Hints, ComponentCall::Handle),
        (ComponentId::Nav, ComponentCall::Handle),
    ] {
        let panic_count = panic_at_every_point_in(
            FILES,
            (component, call),
            (|h| show_hint(h, HOVER), follow_name),
            |h, point| {
                h.open("a.php", false);
                h.point("a.php", 0, 0);
                h.point("a.php", 3, 12);
                h.settle();
                assert!(h.hint().is_some(), "{point}");
                follow_name(h);
                assert_eq!(current_location(h).0, "context.php", "{point}");
            },
        );
        assert!(panic_count > 0, "{component:?} {call:?}");
    }
}
