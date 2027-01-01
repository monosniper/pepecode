//! Подсказка о слове после паузы указателя, подсказка параметров у курсора, подсказки в коде и
//! оформленные докблоки.

use pepe_lib::hints::hover::HOVER_DELAY;
use serde_json::json;
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    diag,
    harness::{self, Harness, in_both_orders},
};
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
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Row, Viewport},
    },
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha beta\ngamma\n"), ("b.rs", "b\n")];

const HINT_POPUP: AreaKey = AreaKey {
    component: ComponentId::Hints,
    area: AreaId::InfoPopup,
};

/// Прямоугольник карточки подсказки о слове.
fn card_rect(h: &Harness) -> Option<crate::exec::view::Rect> {
    let id = PlaceId {
        area: HINT_POPUP,
        parent: HINT_POPUP,
    };

    h.see::<Place>(&id).map(|place| place.rect)
}

/// Открывает `a.rs` и показывает подсказку о его первом слове.
fn show_hint(h: &mut Harness) {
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
        let word_start = h.at(&h.text_area("a.rs"), 0, 0);
        h.exec.move_pointer(word_start);
        h.advance_and_wake(HOVER_DELAY - std::time::Duration::from_millis(1));
        h.settle();
        assert_eq!((h.hover_requests(), h.hint()), (0, None), "рано");
        // Движение внутри слова не продлевает паузу.
        let word_middle = h.at(&h.text_area("a.rs"), 0, 2);
        h.exec.move_pointer(word_middle);
        h.wait(1);
        h.settle();
        assert_eq!(h.hover_requests(), 1);
        assert!(h.hint().unwrap().starts_with("alpha"));
    });
}

#[test]
fn sideways_scroll_takes_the_hint_off() {
    let long_line = format!("alpha {}\n", "x".repeat(400));
    in_both_orders(&[("a.rs", &long_line)], |h| {
        show_hint(h);
        let point = h.at(&h.text_area("a.rs"), 0, 3);
        h.exec.wheel(
            point,
            MouseScrollDelta::LineDelta(-3.0, 0.0),
            TouchPhase::Moved,
        );
        h.wait(1000);
        assert_eq!(h.hint(), None);
        h.settle();
        assert_eq!(h.hint(), None, "ответ о прежнем виде не вернул её");
    });
}

/// `Hints` запаниковал, показывая сохранённый ответ: свежий ответ всё равно приходит.
#[test]
fn fresh_answer_after_a_panic_is_asked_again() {
    in_both_orders(FILES, |h| {
        show_hint(h);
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
        show_hint(h);
        let rect = card_rect(h).expect("карточка");
        let card_center = Point {
            x: rect.x + rect.width / 2.0,
            y: rect.y + rect.height / 2.0,
        };
        h.exec.move_pointer(card_center);
        h.settle();
        assert!(h.hint().is_some(), "над карточкой");
        // Указатель вне текста и карточки убирает подсказку.
        h.exec.move_pointer(Point { x: 400.0, y: 5.0 });
        assert_eq!(h.hint(), None);
    });
}

#[test]
fn ctrl_takes_the_hint_off() {
    in_both_orders(FILES, |h| {
        show_hint(h);
        h.exec.modifiers(Mods::CTRL);
        assert_eq!(h.hint(), None);
        h.exec.modifiers(Mods::default());
        h.wait(HOVER_DELAY.as_millis() as u64);
        h.settle();
        assert!(h.hint().is_some(), "Ctrl отпущен - слово то же");
    });
}

/// Запускает сервер PHP, который подсказывает параметры по "(", и ставит курсор на столбец `column`
/// первой строки `a.php`.
fn open_php_at(h: &mut Harness, column: usize) {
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

const PHP_FILES: &[(&str, &str)] = &[("a.php", "<?php f\n")];

#[test]
fn signature_comes_by_the_call_sign_and_turns_its_overloads() {
    in_both_orders(PHP_FILES, |h| {
        open_php_at(h, 7);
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
        let active_parameter = h.see::<SignatureHint>(&()).and_then(|it| it.active.clone());
        assert_eq!(active_parameter, Some(6..8), "текущий параметр");
        h.key("Up");
        assert_eq!(h.signature_hint(), "f($a) 1 из 2");
        // Курсор сдвинулся, и сервер спрошен заново.
        h.type_in("1");
        h.settle();
        assert_eq!(h.take_requests("textDocument/signatureHelp").len(), 1);
        // Выбранная перегрузка остаётся и в новом ответе.
        h.key("Down");
        h.type_in("2");
        h.settle();
        assert_eq!(h.take_requests("textDocument/signatureHelp").len(), 1);
        assert_eq!(h.signature_hint(), "f($a, $b) 2 из 2");
        h.key("Esc");
        assert_eq!(h.signature_hint(), "");
        h.key("Up");
        assert_eq!(h.see::<SignatureHint>(&()), None, "стрелка - курсору");
    });
}

#[test]
fn line_is_moved_while_the_overloads_are_shown() {
    in_both_orders(PHP_FILES, |h| {
        open_php_at(h, 7);
        h.type_in("(");
        h.settle();
        assert_eq!(h.signature_hint(), "f($a) 1 из 2");
        h.key("Alt+Down");
        assert_eq!(h.text("a.php"), "\n<?php f()");
    });
}

/// Набирают быстрее, чем отвечает сервер: вызов, начатый скобкой или Ctrl+P, не остаётся без
/// подсказки, а буквы без вызова сервер не спрашивают.
#[test]
fn letters_typed_before_the_answer_do_not_lose_the_signature() {
    for call in ["(", "Ctrl+P"] {
        in_both_orders(PHP_FILES, |h| {
            open_php_at(h, 7);
            h.type_in("a");
            h.settle();
            assert!(h.take_requests("textDocument/signatureHelp").is_empty());
            match call {
                "(" => h.type_in("("),
                keys => h.key(keys),
            }
            h.type_in("$");
            h.type_in("b");
            h.settle();
            assert_eq!(h.signature_hint(), "f($a) 1 из 2", "{call}");
            h.key("Esc");
            h.take_requests("textDocument/signatureHelp");
            h.type_in("c");
            h.settle();
            assert!(h.take_requests("textDocument/signatureHelp").is_empty());
            assert_eq!(h.signature_hint(), "", "закрытая не возвращается");
        });
    }
}

/// Когда перегрузка одна, стрелки двигают курсор в тексте, а не листают подсказку.
#[test]
fn one_overload_leaves_the_arrows_to_the_text() {
    in_both_orders(&[("a.php", "<?php f\n\n")], |h| {
        open_php_at(h, 7);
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
    in_both_orders(PHP_FILES, |h| {
        open_php_at(h, 7);
        h.key("Ctrl+P");
        h.work();
        // Курсор уходит, пока сервер ещё не ответил.
        h.key("Left");
        h.settle();
        assert_eq!(h.signature_hint(), "", "ответ о прежнем месте");
        h.key("Ctrl+P");
        h.settle();
        assert_eq!(h.signature_hint(), "f($a) 1 из 2");
        // Вызова под курсором больше нет, и подсказка исчезает.
        h.answers("textDocument/signatureHelp", Ok(serde_json::Value::Null));
        h.key("Ctrl+P");
        h.settle();
        assert_eq!(h.signature_hint(), "");
    });
}

fn enable_inlays(h: &mut Harness) {
    let module = Language::Rust.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = true;
    });
}

/// Подсказки в коде текста `name`: строка, столбец и надпись. Поддельный сервер отвечает одной
/// подсказкой в начале текста - сколько в нём байт.
fn inlay_labels(h: &Harness, name: &str) -> Vec<(usize, usize, String)> {
    let inlays = h
        .see::<InlayHints>(&h.path(name))
        .map(|it| it.list.to_vec());
    let describe =
        |inlay: pepe_core::Inlay| (inlay.at.line, inlay.at.column, inlay.label.into_string());

    inlays
        .unwrap_or_default()
        .into_iter()
        .map(describe)
        .collect()
}

#[test]
fn inlays_follow_edits_until_the_answer_and_go_with_the_setting() {
    in_both_orders(FILES, |h| {
        enable_inlays(h);
        h.open("a.rs", false);
        h.settle();
        assert_eq!(inlay_labels(h, "a.rs"), [(0, 0, "17 байт".into())]);
        let area = h.text_area("a.rs");
        let drawn_texts: Vec<String> = (h.exec.drawn(&area).flat_map(harness::lines))
            .map(|(_, text)| text)
            .collect();
        assert!(
            drawn_texts.iter().any(|text| text.contains("17")),
            "в тексте: {drawn_texts:?}"
        );
        h.key("Right");
        h.type_in("xy");
        assert_eq!(
            inlay_labels(h, "a.rs"),
            [(0, 0, "17 байт".into())],
            "до правки"
        );
        h.key("Home");
        h.type_in("z");
        assert_eq!(
            inlay_labels(h, "a.rs"),
            [(0, 1, "17 байт".into())],
            "едет за правкой"
        );
        h.settle();
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(
            inlay_labels(h, "a.rs"),
            [(0, 0, "20 байт".into())],
            "новый ответ"
        );
        h.configure(|settings| {
            settings.languages[Language::Rust.module()] = true;
            settings.inlays = false;
        });
        assert_eq!(inlay_labels(h, "a.rs"), []);
    });
}

pub(super) const DOCBLOCK: &str = "<?php\nclass A\n{\n    /**\n     * Описание.\n     *\n     * @param int $a первый\n     */\n    function a($a) {}\n}\n";

/// Оформлен ли докблок: его строки 4-7 свёрнуты в высокую строку 3.
fn is_docblock_rendered(h: &Harness, name: &str) -> bool {
    let rows = &h.see::<Viewport>(&h.path(name)).expect("вид").rows;
    assert!(
        rows.iter().any(|row| row.line == 8),
        "текст после блока виден"
    );

    !rows.iter().any(|row| (4..=7).contains(&row.line))
}

pub(super) fn enable_php(h: &mut Harness) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = false;
    });
}

fn menu_label(h: &Harness, action: KeyAction) -> Option<String> {
    let label = pepe_lib::popup::menu_label(action, false).0.to_owned();
    let menu = h.see::<OpenMenu>(&())?;

    menu.items
        .iter()
        .any(|item| item.text == label)
        .then_some(label)
}

#[test]
fn library_docblocks_are_rendered_and_toggled_by_click_and_menu() {
    in_both_orders(&[("vendor/lib.php", DOCBLOCK)], |h| {
        enable_php(h);
        h.open("vendor/lib.php", false);
        h.settle();
        assert!(is_docblock_rendered(h, "vendor/lib.php"), "после открытия");
        h.click(&h.text_area("vendor/lib.php"), 3, 6);
        assert!(
            !is_docblock_rendered(h, "vendor/lib.php"),
            "щелчок - текстом"
        );
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        let point = h.at(&h.text_area("vendor/lib.php"), 0, 1);
        h.click_at(point, Button::Right);
        let raw_label = menu_label(h, KeyAction::DocsRaw).expect("пункт `текстом`");
        h.click_label(&menu, &raw_label);
        h.click_at(point, Button::Right);
        assert_eq!(menu_label(h, KeyAction::DocsRaw), None);
        let rendered_label = menu_label(h, KeyAction::DocsRendered).expect("пункт `оформленными`");
        h.click_label(&menu, &rendered_label);
        assert!(
            is_docblock_rendered(h, "vendor/lib.php"),
            "весь файл оформлен"
        );
    });
}

#[test]
fn project_files_keep_their_docblocks_as_text() {
    in_both_orders(&[("own.php", DOCBLOCK)], |h| {
        enable_php(h);
        h.open("own.php", false);
        h.settle();
        assert!(!is_docblock_rendered(h, "own.php"));
        let point = h.at(&h.text_area("own.php"), 0, 1);
        h.click_at(point, Button::Right);
        assert_eq!(menu_label(h, KeyAction::DocsRaw), None);
    });
}

/// Изменение другого текста не убирает подсказку о слове.
#[test]
fn hint_stays_when_another_text_changes() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        show_hint(h);
        h.change_on_disk("b.rs", "bb\n");
        assert_eq!(h.text("b.rs"), "bb\n");
        assert!(h.hint().is_some());
    });
}

#[test]
fn moved_caret_asks_the_signature_again_and_a_refusal_takes_it_off() {
    in_both_orders(PHP_FILES, |h| {
        open_php_at(h, 7);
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
    in_both_orders(PHP_FILES, |h| {
        open_php_at(h, 7);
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

/// Ответ о прежнем тексте не показывается: подсказки остаются там, куда их сдвинули правки.
/// Подсказка раздвигает строку перед своим символом и в продолжении перенесённой строки, и при
/// сдвиге вбок.
#[test]
fn inlay_opens_its_place_in_wrapped_and_shifted_lines() {
    in_both_orders(FILES, |h| {
        enable_inlays(h);
        h.open("a.rs", false);
        h.settle();
        h.type_in(&"z".repeat(190));
        assert_eq!(inlay_labels(h, "a.rs"), [(0, 190, "17 байт".into())]);
        for _ in ["без переноса", "с переносом"] {
            let viewport = h.see::<Viewport>(&h.path("a.rs")).unwrap();
            let is_here = |row: &&Row| row.line == 0 && (row.from + 1..row.to).contains(&190);
            let row = viewport.rows.iter().find(is_here).unwrap();
            assert!(row.from > 0, "строка сдвинута или перенесена");
            let gap = row.char_edge(190) - row.char_edge(189);
            let inlay_cells = h.see::<InlayHints>(&h.path("a.rs")).unwrap().list[0].cells();
            // Место подсказки и символ перед ней.
            let cells = (gap / viewport.grid.cell).round();
            assert_eq!(cells, (inlay_cells + 1) as f32);
            assert_eq!(
                (row.char_edge(191) - row.char_edge(190)).round(),
                viewport.grid.cell.round()
            );
            let area = h.text_area("a.rs");
            let place = crate::exec::place_of(&h.exec, &area).unwrap();
            let rows = h.rows(&area);
            let (label, _) = rows.iter().find(|(_, text)| text == "17 байт").unwrap();
            let end = viewport.find((0, 190)).unwrap().x;
            let start = end - f64::from(viewport.grid.cell) * inlay_cells as f64;
            let label_left = label.x - place.x;
            assert!(start <= label_left && label_left + label.width <= end);
            h.key("Alt+Z");
        }
    });
}

/// Надпись подсказки стоит посередине своего места, а щелчок по нему ставит курсор за подсказку.
#[test]
fn inlay_is_drawn_and_pressed_in_its_own_place() {
    in_both_orders(FILES, |h| {
        enable_inlays(h);
        h.open("a.rs", false);
        h.settle();
        h.type_in("zz");
        let viewport = h.see::<Viewport>(&h.path("a.rs")).unwrap();
        let cell = f64::from(viewport.grid.cell);
        let next_char_start = viewport.find((0, 2)).unwrap().x;
        let previous_char_end = viewport.find((0, 1)).unwrap().x + cell;
        let area = h.text_area("a.rs");
        let place = crate::exec::place_of(&h.exec, &area).unwrap();
        let rows = h.rows(&area);
        let (label, _) = rows.iter().find(|(_, text)| text == "17 байт").unwrap();
        let middle = label.x - place.x + label.width / 2.0;
        assert!((middle - (previous_char_end + next_char_start) / 2.0).abs() <= 1.0);
        let y = place.y + viewport.grid.line as f64 / 2.0;
        for (x, column) in [
            (previous_char_end - 0.9 * cell, 1),
            (previous_char_end + 1.0, 2),
            (middle, 2),
            (next_char_start - 1.0, 2),
            (next_char_start + 0.9 * cell, 3),
        ] {
            let point = Point { x: place.x + x, y };
            // Щелчки подряд выделили бы слово.
            h.wait(1000);
            h.click_at(point, Button::Left);
            let caret = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
            assert_eq!(caret.column, column, "{x}");
        }
    });
}

/// Левый и правый края нарисованного в `a.rs` текста, в котором есть `part`.
fn horizontal_span(h: &Harness, part: &str) -> (f64, f64) {
    let rows = h.rows(&h.text_area("a.rs"));
    let row = rows.iter().find(|(_, text)| text.contains(part));
    let (rect, _) = row.unwrap_or_else(|| panic!("{part}: {rows:?}"));

    (rect.x, rect.x + rect.width)
}

/// Набор через метод ввода у подсказки: неподтверждённый текст стоит между ней и символом.
#[test]
fn composed_text_stands_after_the_inlay() {
    in_both_orders(FILES, |h| {
        enable_inlays(h);
        h.open("a.rs", false);
        h.settle();
        assert_eq!(inlay_labels(h, "a.rs"), [(0, 0, "17 байт".into())]);
        let old_inlay = horizontal_span(h, "17 байт");
        h.key("Ctrl+Home");
        h.compose("ni", 2);
        let (inlay, preedit) = (horizontal_span(h, "17 байт"), horizontal_span(h, "ni"));
        assert_eq!(inlay, old_inlay, "подсказка не сдвинулась");
        assert!(preedit.0 >= inlay.1);
        let caret = h.exec.text_caret().unwrap();
        assert!((caret.x - preedit.1).abs() < 1.0, "{caret:?} {preedit:?}");
    });
}

/// Справа налево порядок тот же: подсказка, набираемое, буква - но читается он справа.
#[test]
fn composed_text_follows_the_inlay_of_a_right_to_left_line() {
    in_both_orders(&[("a.rs", "אבג\n"), ("b.rs", "b\n")], |h| {
        enable_inlays(h);
        h.open("a.rs", false);
        h.settle();
        let old_inlay = horizontal_span(h, "байт");
        h.compose("ni", 2);
        let (inlay, preedit) = (horizontal_span(h, "байт"), horizontal_span(h, "ni"));
        let area = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let viewport = h.see::<Viewport>(&h.path("a.rs")).unwrap();
        let cell = f64::from(viewport.grid.cell);
        let first_letter = area.x + viewport.find((0, 0)).unwrap().x;
        assert!(
            (preedit.0 - first_letter).abs() < 1.0,
            "{preedit:?} {first_letter}"
        );
        assert!(preedit.1 <= inlay.0);
        assert!((inlay.0 - old_inlay.0 - 2.0 * cell).abs() < 1.0);
    });
}

#[test]
fn inlays_of_the_former_text_are_not_shown() {
    in_both_orders(FILES, |h| {
        enable_inlays(h);
        h.open("a.rs", false);
        h.settle();
        h.type_in("x");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        h.type_in("y");
        h.deliver_replies();
        assert_eq!(inlay_labels(h, "a.rs"), [(0, 2, "17 байт".into())]);
        h.settle();
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(inlay_labels(h, "a.rs"), [(0, 0, "19 байт".into())]);
    });
}

/// Высота оформленного докблока в рядах текста.
pub(super) fn block_rows(h: &Harness, name: &str) -> usize {
    let viewport = h.see::<Viewport>(&h.path(name)).expect("вид");
    let rows = &viewport.rows;
    let block_index = rows
        .iter()
        .position(|row| row.line == 3)
        .expect("строка блока");

    (rows[block_index + 1].top - rows[block_index].top) as usize / viewport.grid.line
}

#[test]
fn docblock_height_follows_the_width_and_the_code_size() {
    let description =
        "Описание, которое при узкой области переносится на несколько строк. ".repeat(6);
    let docblock = DOCBLOCK.replace("Описание.", description.trim());
    in_both_orders(&[("vendor/lib.php", &docblock)], |h| {
        enable_php(h);
        h.open("vendor/lib.php", false);
        h.settle();
        let wide_rows = block_rows(h, "vendor/lib.php");
        h.resize(600.0, 800.0);
        h.settle();
        let narrow_rows = block_rows(h, "vendor/lib.php");
        assert!(narrow_rows > wide_rows, "{narrow_rows} > {wide_rows}");
        h.exec.modifiers(Mods::CTRL);
        let point = h.at(&h.text_area("vendor/lib.php"), 0, 1);
        h.wheel(point, 3.0);
        h.exec.modifiers(Mods::default());
        h.settle();
        let small_rows = block_rows(h, "vendor/lib.php");
        assert!(small_rows < narrow_rows, "{small_rows} < {narrow_rows}");
    });
}

#[test]
fn link_of_the_card_opens_the_page() {
    in_both_orders(FILES, |h| {
        let hover =
            json!({"contents": {"kind": "markdown", "value": "[сайт](https://x.y) и текст"}});
        h.answers("textDocument/hover", Ok(hover));
        show_hint(h);
        h.click_label(&HINT_POPUP, "сайт");
        h.settle();
        assert_eq!(h.browsed_links(), ["https://x.y"]);
        assert!(h.hint().is_some(), "карточка на месте");
    });
}

/// Строки, нарисованные в окошке подсказки.
fn card_lines(h: &Harness) -> Vec<String> {
    let lines = h.exec.drawn(&HINT_POPUP).flat_map(harness::lines);

    lines.map(|(_, text)| text).collect()
}

/// Сервер присылает замечания о нынешнем тексте `a.rs`: по ошибке на первом слове строк 0 и 1.
fn send_problems(h: &mut Harness) {
    let problems = [
        diag::problem(0, (0, 5), "нет alpha"),
        diag::problem(1, (0, 5), "нет gamma"),
    ];
    diag::send_problems(h, "a.rs", &problems);
}

/// Замечание под указателем показывается в том же окошке, что и подсказка о слове: без подсказки -
/// единственной строкой, с подсказкой - первой. При открытом меню окошка нет.
#[test]
fn problem_under_the_pointer_is_a_line_of_the_hint_card() {
    in_both_orders(FILES, |h| {
        h.answers("textDocument/hover", Ok(json!(null)));
        h.open("a.rs", false);
        send_problems(h);
        h.point("a.rs", 0, 1);
        h.settle();
        assert_eq!(h.hint(), None, "подсказки о слове нет");
        assert_eq!(card_lines(h), ["нет alpha"]);
        assert!(card_rect(h).is_some());
        // Карточка у alpha закрывает gamma и удерживает указатель, поэтому сначала указатель уходит
        // на слово без замечания.
        h.point("a.rs", 0, 7);
        h.settle();
        assert!(card_rect(h).is_none(), "{:?}", card_lines(h));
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
        assert!(card_rect(h).is_none(), "при меню окошка нет");
        assert!(card_lines(h).is_empty());
    });
}

/// Файл открыли в окне без проекта, а потом открыли директорию: подсказки в коде спрошены у её сервера.
#[test]
fn inlays_come_when_a_project_is_opened_after_the_file() {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let dir = Harness::folder(FILES);
        let window = harness::window(harness::WIDTH, harness::HEIGHT);
        let no_project = std::path::PathBuf::new();
        let mut h = Harness::with_root(dir.clone(), no_project, window, is_order_reversed);
        h.begin();
        enable_inlays(&mut h);
        h.open("a.rs", false);
        assert_eq!(inlay_labels(&h, "a.rs"), []);
        h.exec.set_project(dir);
        h.settle();
        h.open("a.rs", false);
        assert_eq!(inlay_labels(&h, "a.rs").len(), 1);
        h.check();
    }
}

/// Строк за последней в вопросе нет: сервер счёл бы такое место ошибкой.
#[test]
fn inlays_are_asked_within_the_text() {
    in_both_orders(&[("a.rs", "fn a() {}\nlet я")], |h| {
        enable_inlays(h);
        h.open("a.rs", false);
        h.settle();
        let requests = h.take_requests("textDocument/inlayHint");
        assert!(!requests.is_empty());
        for request in requests {
            assert_eq!(request["range"]["end"], json!({"line": 1, "character": 5}));
        }
    });
}

/// Серверу языка, которого не было, команду назвали в настройках: подсказки приходят в открытый файл.
#[test]
fn inlays_come_when_the_server_is_named_in_the_settings() {
    in_both_orders(&[("a.sql", "select 1;\n")], |h| {
        let module = Language::Sql.module();
        let turn_on = |settings: &mut pepe_lib::config::settings::Settings| {
            settings.languages[module] = true;
            settings.inlays = true;
        };
        h.configure(turn_on);
        h.open("a.sql", false);
        h.settle();
        assert_eq!(inlay_labels(h, "a.sql"), []);
        h.configure(|settings| {
            turn_on(settings);
            settings.servers[module].command = "sql-server".into();
        });
        h.settle();
        assert_eq!(inlay_labels(h, "a.sql").len(), 1);
    });
}

/// `Servers` запаниковал, пока вопрос о подсказках в коде ждал готовности сервера: после сброса они
/// спрошены снова.
#[test]
fn inlays_are_asked_again_after_a_reset_of_the_servers() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(None);
        enable_inlays(h);
        h.open("a.rs", false);
        h.exec.panic_component(ComponentId::Servers);
        h.work();
        h.set_initialize_result(Some(harness::default_capabilities()));
        h.servers_ready();
        h.settle();
        h.wait(1000);
        h.settle();
        assert_eq!(inlay_labels(h, "a.rs"), [(0, 0, "17 байт".into())]);
    });
}

/// Свежий ответ о слове пуст: подсказка из сохранённого ответа уходит.
#[test]
fn hint_goes_when_the_fresh_answer_is_empty() {
    // Код в подсказке красится в фоне: раскраска сохранённого ответа, готовая после свежего ответа,
    // не возвращает её.
    for (contents, has_code) in [("текст", false), ("```rust\nfn a()\n```", true)] {
        in_both_orders(FILES, |h| {
            h.answers("textDocument/hover", Ok(json!({ "contents": contents })));
            show_hint(h);
            h.point("a.rs", 5, 0);
            h.settle();
            assert_eq!(h.hint(), None);
            h.answers("textDocument/hover", Ok(json!(null)));
            h.point("a.rs", 0, 0);
            assert_eq!(h.hint().is_some(), !has_code, "код ещё красится");
            let finished_works = h.run_works();
            assert_eq!(h.deliver_replies(), 1);
            h.finish(finished_works);
            h.settle();
            assert_eq!(h.hint(), None);
            assert_eq!(card_rect(h), None);
        });
    }
}

/// После сброса `Texts` пункты меню о виде докблоков остаются.
#[test]
fn docblock_items_survive_a_reset_of_the_texts() {
    in_both_orders(&[("vendor/lib.php", DOCBLOCK)], |h| {
        enable_php(h);
        h.open("vendor/lib.php", false);
        h.settle();
        h.exec.panic_component(ComponentId::Texts);
        let point = h.at(&h.text_area("vendor/lib.php"), 0, 1);
        h.click_at(point, Button::Right);
        assert!(menu_label(h, KeyAction::DocsRaw).is_some());
    });
}

/// Вид докблоков, выбранный под прежним именем, к файлу, который снова так назвали, не относится:
/// пункт меню говорит о том, что показано.
#[test]
fn docblock_items_follow_the_renamed_file() {
    in_both_orders(&[("vendor/lib.php", DOCBLOCK)], |h| {
        enable_php(h);
        h.open("vendor/lib.php", false);
        h.settle();
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        let point = h.at(&h.text_area("vendor/lib.php"), 0, 1);
        h.click_at(point, Button::Right);
        let raw_label = menu_label(h, KeyAction::DocsRaw).unwrap();
        h.click_label(&menu, &raw_label);
        assert!(!is_docblock_rendered(h, "vendor/lib.php"));
        for (from, to) in [("lib", "new"), ("new", "lib")] {
            let (from, to) = (format!("vendor/{from}.php"), format!("vendor/{to}.php"));
            h.rename(&from, &to);
            h.settle();
            let point = h.at(&h.text_area(&to), 0, 1);
            h.click_at(point, Button::Right);
            let says_rendered = menu_label(h, KeyAction::DocsRaw).is_some();
            h.key("Esc");
            assert!(says_rendered && is_docblock_rendered(h, &to), "{to}");
        }
    });
}
