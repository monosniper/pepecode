//! Подсказки: о слове после паузы указателя, карточка, параметры у курсора, подсказки в коде.

use pepe_lib::hints::hover::HOVER_DELAY;
use serde_json::json;
use winit::event::{MouseScrollDelta, TouchPhase};

use super::harness::{self, Harness, in_both_orders};
use crate::{
    config::view::Language,
    exec::{
        ComponentCall, ComponentId,
        input::{Button, KeyAction, Mods},
        view::{AreaId, AreaKey, Place, PlaceId, Point},
    },
    hints::view::{InlayHints, SignatureHint},
    popup::view::OpenMenu,
    servers::view::TYPING_DELAY,
    system::ServerEvent,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Text, Viewport},
    },
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha beta\ngamma\n"), ("b.rs", "b\n")];

const TIP: AreaKey = AreaKey {
    component: ComponentId::Hints,
    area: AreaId::InfoPopup,
};

/// Место карточки подсказки о слове.
fn card(h: &Harness) -> Option<crate::exec::view::Rect> {
    let id = PlaceId {
        area: TIP,
        parent: TIP,
    };

    h.see::<Place>(&id).map(|place| place.rect)
}

/// Подсказка о слове показана.
fn shown(h: &mut Harness) {
    h.open("a.rs", false);
    h.point("a.rs", 0, 0);
    h.settle();
    assert!(h.hint().is_some());
}

#[test]
fn hint_is_asked_when_the_pointer_rests_on_the_word() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.settle();
        let at = h.at(&h.text_area("a.rs"), 0, 0);
        h.exec.move_pointer(at);
        h.advance_and_wake(HOVER_DELAY - std::time::Duration::from_millis(1));
        h.settle();
        assert_eq!((h.hover_requests(), h.hint()), (0, None), "рано");
        // Указатель сдвинулся внутри слова: срок прежний.
        let inside = h.at(&h.text_area("a.rs"), 0, 2);
        h.exec.move_pointer(inside);
        h.wait(1);
        h.settle();
        assert_eq!(h.hover_requests(), 1);
        assert!(h.hint().unwrap().starts_with("alpha"));
    });
}

#[test]
fn sideways_scroll_takes_the_hint_off() {
    let long = format!("alpha {}\n", "x".repeat(400));
    in_both_orders(&[("a.rs", &long)], |h| {
        shown(h);
        let at = h.at(&h.text_area("a.rs"), 0, 3);
        h.exec.wheel(
            at,
            MouseScrollDelta::LineDelta(-3.0, 0.0),
            TouchPhase::Moved,
        );
        h.wait(1000);
        assert_eq!(h.hint(), None);
        h.settle();
        assert_eq!(h.hint(), None, "ответ о прежнем виде не вернул её");
    });
}

/// Сохранённый ответ показан, на нём `Hints` запаниковал: свежий всё же приходит.
#[test]
fn fresh_answer_after_a_panic_is_asked_again() {
    in_both_orders(FILES, |h| {
        shown(h);
        h.point("a.rs", 5, 0);
        h.set_reply_mark("!");
        h.panic_at(ComponentId::Hints, ComponentCall::Handle, 0);
        h.point("a.rs", 0, 1);
        h.assert_panicked();
        h.wait(HOVER_DELAY.as_millis() as u64);
        h.settle();
        let hint = h.hint().expect("подсказка после сброса");
        assert!(hint.starts_with("alpha!"), "{hint}");
    });
}

#[test]
fn card_holds_the_hint_under_the_pointer() {
    in_both_orders(FILES, |h| {
        shown(h);
        let rect = card(h).expect("карточка");
        let inside = Point {
            x: rect.x + rect.width / 2.0,
            y: rect.y + rect.height / 2.0,
        };
        h.exec.move_pointer(inside);
        h.settle();
        assert!(h.hint().is_some(), "над карточкой");
        // Мимо текста и карточки - убрана.
        h.exec.move_pointer(Point { x: 400.0, y: 5.0 });
        assert_eq!(h.hint(), None);
    });
}

#[test]
fn ctrl_takes_the_hint_off() {
    in_both_orders(FILES, |h| {
        shown(h);
        h.exec.modifiers(Mods::CTRL);
        assert_eq!(h.hint(), None);
        h.exec.modifiers(Mods::default());
        h.wait(HOVER_DELAY.as_millis() as u64);
        h.settle();
        assert!(h.hint().is_some(), "Ctrl отпущен - слово то же");
    });
}

/// Сервер PHP с подсказкой параметров по "(", курсор - в `a.php` на (0, `column`).
fn php(h: &mut Harness, column: usize) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.servers[module].command = "intelephense --stdio".into();
        settings.languages[module] = true;
        settings.inlays = false;
    });
    h.set_initialize_result(Some(json!({"result": {"capabilities": {
        "signatureHelpProvider": {"triggerCharacters": ["("]},
    }}})));
    let help = json!({"signatures": [{"label": "f($a)"}, {"label": "f($a, $b)",
        "parameters": [{"label": "$a"}, {"label": "$b"}]}], "activeParameter": 1});
    h.answers("textDocument/signatureHelp", Ok(help));
    h.open("a.php", false);
    let path = h.path("a.php");
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: (0, column).into(),
        cause: JumpCause::NoHistory,
    });
    h.settle();
}

const PHP: &[(&str, &str)] = &[("a.php", "<?php f\n")];

#[test]
fn signature_comes_by_the_call_sign_and_turns_its_overloads() {
    in_both_orders(PHP, |h| {
        php(h, 7);
        h.type_in("x");
        h.settle();
        assert!(
            h.take_requests("textDocument/signatureHelp").is_empty(),
            "знак не тот"
        );
        h.key("Backspace");
        h.type_in("(");
        h.settle();
        assert_eq!(h.take_requests("textDocument/signatureHelp").len(), 1);
        assert_eq!(h.signature_hint(), "f($a) 1 из 2");
        h.key("Down");
        assert_eq!(h.signature_hint(), "f($a, $b) 2 из 2");
        let active = h.see::<SignatureHint>(&()).and_then(|it| it.active.clone());
        assert_eq!(active, Some(6..8), "текущий параметр");
        h.key("Up");
        assert_eq!(h.signature_hint(), "f($a) 1 из 2");
        // Курсор сдвинулся - спрошено заново.
        h.type_in("1");
        h.settle();
        assert_eq!(h.take_requests("textDocument/signatureHelp").len(), 1);
        h.key("Esc");
        assert_eq!(h.signature_hint(), "");
        h.key("Up");
        assert_eq!(h.see::<SignatureHint>(&()), None, "стрелка - курсору");
    });
}

/// Одна перегрузка: стрелки - курсору текста, подсказка их не берёт.
#[test]
fn one_overload_leaves_the_arrows_to_the_text() {
    in_both_orders(&[("a.php", "<?php f\n\n")], |h| {
        php(h, 7);
        let help = json!({"signatures": [{"label": "f($a)"}]});
        h.answers("textDocument/signatureHelp", Ok(help));
        h.key("Ctrl+P");
        h.settle();
        assert_eq!(h.signature_hint(), "f($a) ", "без счёта перегрузок");
        h.key("Down");
        let caret = h.see::<Caret>(&h.path("a.php")).unwrap().position;
        assert_eq!(caret.line, 1, "стрелка - тексту");
    });
}

#[test]
fn signature_by_ctrl_p_and_its_answer_only_for_the_place_asked() {
    in_both_orders(PHP, |h| {
        php(h, 7);
        h.key("Ctrl+P");
        h.work();
        // Ответ ещё у сервера, курсор ушёл.
        h.key("Left");
        h.settle();
        assert_eq!(h.signature_hint(), "", "ответ о прежнем месте");
        h.key("Ctrl+P");
        h.settle();
        assert_eq!(h.signature_hint(), "f($a) 1 из 2");
        // Вызова нет - исчезает.
        h.answers("textDocument/signatureHelp", Ok(serde_json::Value::Null));
        h.key("Ctrl+P");
        h.settle();
        assert_eq!(h.signature_hint(), "");
    });
}

fn inlays_on(h: &mut Harness) {
    let module = Language::Rust.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = true;
    });
}

/// Поддельной сервер отвечает одной подсказкой в начале текста: сколько в нём байт.
fn inlays(h: &Harness, name: &str) -> Vec<(usize, usize, String)> {
    let list = h
        .see::<InlayHints>(&h.path(name))
        .map(|it| it.list.to_vec());
    let place = |it: pepe_core::Inlay| (it.at.line, it.at.column, it.label.into_string());

    list.unwrap_or_default().into_iter().map(place).collect()
}

#[test]
fn inlays_follow_edits_until_the_answer_and_go_with_the_setting() {
    in_both_orders(FILES, |h| {
        inlays_on(h);
        h.open("a.rs", false);
        h.settle();
        assert_eq!(inlays(h, "a.rs"), [(0, 0, "17 байт".into())]);
        let area = h.text_area("a.rs");
        let drawn: Vec<String> = (h.exec.drawn(&area).flat_map(harness::lines))
            .map(|(_, text)| text)
            .collect();
        assert!(
            drawn.iter().any(|text| text.contains("17")),
            "в тексте: {drawn:?}"
        );
        h.key("Right");
        h.type_in("xy");
        assert_eq!(inlays(h, "a.rs"), [(0, 0, "17 байт".into())], "до правки");
        h.key("Home");
        h.type_in("z");
        assert_eq!(
            inlays(h, "a.rs"),
            [(0, 1, "17 байт".into())],
            "едет за правкой"
        );
        h.settle();
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(inlays(h, "a.rs"), [(0, 0, "20 байт".into())], "новый ответ");
        h.configure(|settings| {
            settings.languages[Language::Rust.module()] = true;
            settings.inlays = false;
        });
        assert_eq!(inlays(h, "a.rs"), []);
    });
}

const DOCBLOCK: &str = "<?php\nclass A\n{\n    /**\n     * Описание.\n     *\n     * @param int $a первый\n     */\n    function a($a) {}\n}\n";

/// Строки 4-7 докблока свёрнуты в высокую строку 3.
fn rendered(h: &Harness, name: &str) -> bool {
    let rows = &h.see::<Viewport>(&h.path(name)).expect("вид").rows;
    assert!(
        rows.iter().any(|row| row.line == 8),
        "текст после блока виден"
    );

    !rows.iter().any(|row| (4..=7).contains(&row.line))
}

fn php_on(h: &mut Harness) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = false;
    });
}

fn menu_has(h: &Harness, act: KeyAction) -> Option<String> {
    let label = pepe_lib::popup::menu_label(act, false).0.to_owned();
    let menu = h.see::<OpenMenu>(&())?;

    menu.items
        .iter()
        .any(|item| item.text == label)
        .then_some(label)
}

#[test]
fn library_docblocks_are_rendered_and_toggled_by_click_and_menu() {
    in_both_orders(&[("vendor/lib.php", DOCBLOCK)], |h| {
        php_on(h);
        h.open("vendor/lib.php", false);
        h.settle();
        assert!(rendered(h, "vendor/lib.php"), "после открытия");
        h.click(&h.text_area("vendor/lib.php"), 3, 6);
        assert!(!rendered(h, "vendor/lib.php"), "щелчок - текстом");
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        let at = h.at(&h.text_area("vendor/lib.php"), 0, 1);
        h.click_at(at, Button::Right);
        let raw = menu_has(h, KeyAction::DocsRaw).expect("пункт `текстом`");
        h.click_label(&menu, &raw);
        h.click_at(at, Button::Right);
        assert_eq!(menu_has(h, KeyAction::DocsRaw), None);
        let all = menu_has(h, KeyAction::DocsRendered).expect("пункт `оформленными`");
        h.click_label(&menu, &all);
        assert!(rendered(h, "vendor/lib.php"), "весь файл оформлен");
    });
}

#[test]
fn project_files_keep_their_docblocks_as_text() {
    in_both_orders(&[("own.php", DOCBLOCK)], |h| {
        php_on(h);
        h.open("own.php", false);
        h.settle();
        assert!(!rendered(h, "own.php"));
        let at = h.at(&h.text_area("own.php"), 0, 1);
        h.click_at(at, Button::Right);
        assert_eq!(menu_has(h, KeyAction::DocsRaw), None);
    });
}

/// Сменился другой текст: подсказка о слове стоит.
#[test]
fn hint_stays_when_another_text_changes() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        shown(h);
        h.change_on_disk("b.rs", "bb\n");
        assert_eq!(h.text("b.rs"), "bb\n");
        assert!(h.hint().is_some());
    });
}

#[test]
fn moved_caret_asks_the_signature_again_and_a_refusal_takes_it_off() {
    in_both_orders(PHP, |h| {
        php(h, 7);
        h.key("Ctrl+P");
        h.settle();
        assert_eq!(h.take_requests("textDocument/signatureHelp").len(), 1);
        h.key("Left");
        h.settle();
        assert_eq!(
            h.take_requests("textDocument/signatureHelp").len(),
            1,
            "курсор сдвинулся"
        );
        assert_eq!(h.signature_hint(), "f($a) 1 из 2");
        h.answers("textDocument/signatureHelp", Err("сервер упал"));
        h.key("Right");
        h.settle();
        assert_eq!(h.signature_hint(), "", "отказ гасит");
    });
}

#[test]
fn single_signature_leaves_the_arrows_to_the_text() {
    in_both_orders(PHP, |h| {
        php(h, 7);
        h.answers(
            "textDocument/signatureHelp",
            Ok(json!({"signatures": [{"label": "f($a)"}]})),
        );
        h.key("Ctrl+P");
        h.settle();
        assert_eq!(h.signature_hint(), "f($a) ");
        h.key("Up");
        h.key("Esc");
        h.key("Left");
        let caret = h.see::<crate::texts::view::Caret>(&h.path("a.php"));
        assert_eq!(
            caret.map(|it| it.position.column),
            Some(6),
            "стрелка дошла до текста"
        );
    });
}

/// Ответ о прежнем тексте не ставится: подсказки стоят, где их сдвинули правки.
#[test]
fn inlays_of_the_former_text_are_not_shown() {
    in_both_orders(FILES, |h| {
        inlays_on(h);
        h.open("a.rs", false);
        h.settle();
        h.type_in("x");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        h.type_in("y");
        h.deliver_replies();
        assert_eq!(inlays(h, "a.rs"), [(0, 2, "17 байт".into())]);
        h.settle();
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(inlays(h, "a.rs"), [(0, 0, "19 байт".into())]);
    });
}

/// Ряды оформленного блока.
fn block_rows(h: &Harness, name: &str) -> usize {
    let view = h.see::<Viewport>(&h.path(name)).expect("вид");
    let rows = &view.rows;
    let at = rows
        .iter()
        .position(|row| row.line == 3)
        .expect("строка блока");

    (rows[at + 1].top - rows[at].top) as usize / view.grid.line
}

#[test]
fn docblock_height_follows_the_width_and_the_code_size() {
    let long = "Описание, которое при узкой области переносится на несколько строк. ".repeat(6);
    let spot = DOCBLOCK.replace("Описание.", long.trim());
    in_both_orders(&[("vendor/lib.php", &spot)], |h| {
        php_on(h);
        h.open("vendor/lib.php", false);
        h.settle();
        let wide = block_rows(h, "vendor/lib.php");
        h.resize(600.0, 800.0);
        h.settle();
        let narrow = block_rows(h, "vendor/lib.php");
        assert!(narrow > wide, "{narrow} > {wide}");
        h.exec.modifiers(Mods::CTRL);
        let at = h.at(&h.text_area("vendor/lib.php"), 0, 1);
        h.wheel(at, 3.0);
        h.exec.modifiers(Mods::default());
        h.settle();
        assert_ne!(block_rows(h, "vendor/lib.php"), narrow, "кегль другой");
    });
}

#[test]
fn link_of_the_card_opens_the_page() {
    in_both_orders(FILES, |h| {
        let hover =
            json!({"contents": {"kind": "markdown", "value": "[сайт](https://x.y) и текст"}});
        h.answers("textDocument/hover", Ok(hover));
        shown(h);
        let rect = card(h).expect("карточка");
        let link = Point {
            x: rect.x + 14.0,
            y: rect.y + 14.0,
        };
        h.click_at(link, Button::Left);
        h.settle();
        assert_eq!(h.browsed(), ["https://x.y"]);
        assert!(h.hint().is_some(), "карточка на месте");
    });
}

/// Строки, нарисованные окошком подсказки.
fn card_lines(h: &Harness) -> Vec<String> {
    let drawn = h.exec.drawn(&TIP).flat_map(harness::lines);

    drawn.map(|(_, text)| text).collect()
}

/// Замечания сервера о нынешнем тексте `a.rs`: ошибка на каждом слове строк 0 и 1.
fn faults(h: &mut Harness) {
    let path = h.path("a.rs");
    let revision = h.see::<Text>(&path).map(|text| text.revision());
    let problem = |line: usize, end: usize, message: &str| pepe_lib::diag::Problem {
        start: pepe_core::TextPosition { line, column: 0 },
        end: pepe_core::TextPosition { line, column: end },
        is_error: true,
        message: message.into(),
        code: None,
    };
    let problems = vec![problem(0, 5, "нет alpha"), problem(1, 5, "нет gamma")];
    h.signal(|| ServerEvent::Problems {
        path: path.clone(),
        revision,
        problems: problems.clone(),
    });
    while h.exec.receive_background() {}
}

/// Замечание под указателем рисует окошко подсказки о слове, одно на обоих: без
/// подсказки - одной своей строкой, с ней - первой строкой той же карточки; при открытом меню
/// окошка нет.
#[test]
fn problem_under_the_pointer_is_a_line_of_the_hint_card() {
    in_both_orders(FILES, |h| {
        h.answers("textDocument/hover", Ok(json!(null)));
        h.open("a.rs", false);
        faults(h);
        h.point("a.rs", 0, 1);
        h.settle();
        assert_eq!(h.hint(), None, "подсказки о слове нет");
        assert_eq!(card_lines(h), ["нет alpha"]);
        assert!(card(h).is_some());
        // Карточка у alpha лежит над gamma и держит указатель: сначала - слово без замечания.
        h.point("a.rs", 0, 7);
        h.settle();
        assert!(card(h).is_none(), "{:?}", card_lines(h));
        h.answers("textDocument/hover", Ok(json!({"contents": "про слово"})));
        h.point("a.rs", 1, 1);
        h.settle();
        assert!(h.hint().is_some());
        let lines = card_lines(h);
        assert_eq!(
            lines.first().map(String::as_str),
            Some("нет gamma"),
            "{lines:?}"
        );
        assert!(lines.iter().any(|line| line.contains("слово")), "{lines:?}");
        h.menu_at_caret("a.rs");
        assert!(card(h).is_none(), "при меню окошка нет");
        assert!(card_lines(h).is_empty());
    });
}
