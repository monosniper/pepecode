//! Дополнение: набор открывает список вариантов сервера, без сервера - слов файла; клавиши
//! списка, вставка, место у слова.

use pepe_core::TextPosition;
use serde_json::json;

use super::harness::{Harness, ROW_HEIGHT, in_both_orders};
use crate::{
    completion::view::{CompletionList, CompletionListView},
    exec::{
        ComponentCall, ComponentId,
        input::Button,
        view::{AreaId, AreaKey, Rect},
    },
    search::view::INPUT_LINE,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Text, Viewport},
    },
};

pub(super) const FILES: &[(&str, &str)] = &[
    ("a.rs", "alpha\nal\n"),
    ("b.rs", "beta\n"),
    ("c.txt", "слово словарь\nсл\n"),
];

pub(super) const LIST: AreaKey = AreaKey {
    component: ComponentId::Completion,
    area: AreaId::Completion,
};

fn offer(h: &Harness) -> Option<&CompletionListView> {
    h.see::<CompletionList>(&())
}

/// Подписи строк открытого списка и выбранная.
fn labels(h: &Harness) -> Option<(Vec<&str>, usize)> {
    let offer = offer(h)?;
    let labels = offer.rows.iter().map(|row| row.label.as_str()).collect();

    Some((labels, offer.selected))
}

fn caret(h: &Harness, name: &str) -> TextPosition {
    h.see::<Caret>(&h.path(name)).unwrap().position
}

/// Курсор в тексте `name` на месте `at` без следа в истории.
fn go(h: &mut Harness, name: &str, at: (usize, usize)) {
    h.open(name, false);
    let path = h.path(name);
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: at.into(),
        cause: JumpCause::NoHistory,
    });
}

/// Сервер на вопрос о вариантах отвечает `labels`.
fn serves(h: &Harness, labels: &[&str]) {
    let items: Vec<_> = labels.iter().map(|label| json!({"label": label})).collect();
    h.answers("textDocument/completion", Ok(json!(items)));
}

/// Набрано "p" после "al" второй строки `a.rs`, сервер ответил "alpha", "alpine".
pub(super) fn listed(h: &mut Harness) {
    serves(h, &["alpha", "alpine"]);
    go(h, "a.rs", (1, 2));
    h.key("p");
    h.settle();
    assert_eq!(labels(h), Some((vec!["alpha", "alpine"], 0)));
}

/// Текст `a.rs` открыт, сервер на вопрос о вариантах отвечает "alpha", "alpine".
pub(super) fn served(h: &mut Harness) {
    serves(h, &["alpha", "alpine"]);
    h.open("a.rs", false);
}

/// Набрана буква, ответ получен.
pub(super) fn typed(h: &mut Harness) {
    h.key("a");
    h.settle();
}

/// Список открыт у начала текста.
pub(super) fn offered(h: &mut Harness) {
    served(h);
    typed(h);
    assert!(labels(h).is_some());
}

/// Указатель над второй строкой списка.
pub(super) fn over_list(h: &mut Harness) {
    let at = h.label(&LIST, "alpine");
    h.exec.move_pointer(at);
}

#[test]
fn typed_letter_opens_the_list_of_the_server_and_tab_inserts() {
    in_both_orders(FILES, |h| {
        serves(h, &["alpha", "alpine"]);
        go(h, "a.rs", (1, 2));
        h.key("p");
        assert_eq!(labels(h), None, "ответа ещё нет");
        h.settle();
        assert_eq!(labels(h), Some((vec!["alpha", "alpine"], 0)));
        assert!(h.visible(&LIST));
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpha\n");
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 1, column: 5 });
        assert_eq!(labels(h), None);
    });
}

/// Нажатие идёт мимо списка в текст: слово сужает список, Backspace - тоже.
#[test]
fn letter_reaches_the_text_and_narrows_the_list() {
    in_both_orders(FILES, |h| {
        listed(h);
        h.key("h");
        assert_eq!(h.text("a.rs"), "alpha\nalph\n");
        assert_eq!(labels(h), Some((vec!["alpha"], 0)), "до ответа - прежние");
        h.settle();
        h.key("Backspace");
        assert_eq!(h.text("a.rs"), "alpha\nalp\n");
        assert!(labels(h).is_some());
    });
}

/// Прочие клавиши снимают список и делают своё; вопрос отменён.
#[test]
fn other_key_closes_the_list_and_goes_on() {
    for key in ["Left", "Enter", "Ctrl+A", "Alt+A"] {
        in_both_orders(FILES, |h| {
            listed(h);
            h.key("h");
            let withdrawn = h.cancelled_requests();
            h.work();
            h.key(key);
            assert_eq!(labels(h), None, "{key}");
            assert!(h.cancelled_requests() > withdrawn, "{key}: вопрос снят");
            h.settle();
            assert_eq!(labels(h), None, "{key}: ответ не открыл");
        });
    }
}

#[test]
fn down_picks_the_next_and_esc_closes() {
    in_both_orders(FILES, |h| {
        listed(h);
        h.key("Down");
        assert_eq!(labels(h), Some((vec!["alpha", "alpine"], 1)));
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 1, column: 3 });
        h.key("Esc");
        assert_eq!(labels(h), None);
        assert_eq!(h.text("a.rs"), "alpha\nalp\n");
        listed_again(h);
        h.key("Down");
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpine\n");
    });
}

/// Ещё буква после закрытого списка.
fn listed_again(h: &mut Harness) {
    h.key("Backspace");
    h.key("p");
    h.settle();
    assert_eq!(labels(h), Some((vec!["alpha", "alpine"], 0)));
}

/// Щелчок по строке вставляет её, мимо списка - снимает его.
#[test]
fn press_on_a_row_inserts_it_and_beside_closes() {
    in_both_orders(FILES, |h| {
        listed(h);
        h.click_label(&LIST, "alpine");
        assert_eq!(h.text("a.rs"), "alpha\nalpine\n");
        h.key("Backspace");
        h.key("Backspace");
        h.key("n");
        h.settle();
        assert!(labels(h).is_some());
        h.click(&h.text_area("a.rs"), 0, 0);
        assert_eq!(labels(h), None);
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 0, column: 0 });
    });
}

/// Ответ о тексте, который другой владелец уже поправил, - не о нынешнем: списка нет.
#[test]
fn answer_about_the_former_text_is_dropped() {
    in_both_orders(FILES, |h| {
        serves(h, &["alpha", "alpine"]);
        go(h, "a.rs", (1, 2));
        h.key("p");
        h.work();
        let path = h.path("a.rs");
        let revision = h.see::<Text>(&path).unwrap().revision();
        h.exec.send(TextsMsg::Edit {
            path,
            revision,
            command: pepe_core::Command::Replace(vec![(
                TextPosition { line: 0, column: 0 },
                TextPosition { line: 0, column: 0 },
                "// ".into(),
            )]),
            reveal: false,
        });
        h.settle();
        assert_eq!(labels(h), None);
    });
}

/// Вставка - в нынешний текст: набранное после ответа заменяется целиком.
#[test]
fn insertion_takes_the_word_typed_after_the_answer() {
    in_both_orders(FILES, |h| {
        listed(h);
        serves(h, &[]);
        h.key("i");
        assert_eq!(labels(h), Some((vec!["alpine"], 0)));
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpine\n");
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 1, column: 6 });
    });
}

/// Текст поправлен мимо списка (другим владельцем): Tab не вставляет по прежнему месту слова.
#[test]
fn insertion_into_a_text_edited_aside_does_not_take_the_old_place() {
    in_both_orders(FILES, |h| {
        listed(h);
        let path = h.path("a.rs");
        let revision = h.see::<Text>(&path).unwrap().revision();
        let start = TextPosition { line: 1, column: 0 };
        h.exec.send(TextsMsg::Edit {
            path,
            revision,
            command: pepe_core::Command::Replace(vec![(start, start, "// ".into())]),
            reveal: false,
        });
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\n// alp\n");
    });
}

/// Без сервера - слова файла; список стоит у начала слова.
#[test]
fn text_without_a_server_lists_its_words() {
    in_both_orders(FILES, |h| {
        go(h, "c.txt", (1, 2));
        h.key("о");
        assert_eq!(labels(h), Some((vec!["слово", "словарь"], 0)));
        assert_eq!(offer(h).unwrap().at, (1, 0));
        h.key("Down");
        h.key("Tab");
        assert_eq!(h.text("c.txt"), "слово словарь\nсловарь\n");
    });
}

/// Пустой после набора список свёрнут, но вопрос стоит: ответ его открывает.
#[test]
fn folded_list_keeps_the_question_and_the_answer_opens_it() {
    in_both_orders(FILES, |h| {
        listed(h);
        serves(h, &["alpzen"]);
        h.key("z");
        assert_eq!(labels(h), None);
        h.settle();
        assert_eq!(labels(h), Some((vec!["alpzen"], 0)));
    });
}

/// От строки `text` до строки "alpha" списка под ней.
fn under_its_line(h: &Harness, text: &str) -> f64 {
    let list = h.rows(&LIST);
    let row = list
        .iter()
        .find(|(_, it)| it == "alpha")
        .expect("списка нет")
        .0;
    let rows = h.rows(&h.text_area("a.rs"));
    let line = rows
        .iter()
        .find(|(_, it)| it == text)
        .expect("строки нет")
        .0;
    let way = row.y - line.y;
    assert!(
        way > ROW_HEIGHT && way < 3.0 * ROW_HEIGHT,
        "{row:?} {line:?}"
    );

    way
}

/// Шестьдесят строк "alphaN", набрано "p" после "al" строки `row` экрана: её текст.
fn long(h: &mut Harness, row: impl FnOnce(&Harness) -> usize) -> String {
    let text: String = (0..60).map(|at| format!("alpha{at}\n")).collect();
    std::fs::write(h.path("a.rs"), &text).unwrap();
    serves(h, &["alpha", "alpine"]);
    h.open("a.rs", false);
    let row = row(h);
    h.click(&h.text_area("a.rs"), row, 2);
    h.key("p");
    h.settle();
    assert!(labels(h).is_some());

    format!("alppha{row}")
}

#[test]
fn list_rides_with_the_text_while_it_scrolls() {
    in_both_orders(FILES, |h| {
        let text = long(h, |_| 8);
        let way = under_its_line(h, &text);
        let at = h.at(&h.text_area("a.rs"), 2, 2);
        let top = |h: &Harness| h.see::<Viewport>(&h.path("a.rs")).unwrap().top;
        let before = top(h);
        h.wheel(at, 1.0);
        for _ in 0..8 {
            h.wait(30);
            assert_eq!(under_its_line(h, &text), way);
        }
        assert!(top(h) > before, "текст ехал");
        assert!(h.visible(&LIST));
    });
}

/// У нижнего края список встаёт над словом.
#[test]
fn list_at_the_bottom_stands_above_the_word() {
    in_both_orders(FILES, |h| {
        let text = long(h, |h| h.rows(&h.text_area("a.rs")).len() - 2);
        let area = h.text_area("a.rs");
        let rows = h.rows(&area);
        let line = rows.iter().find(|(_, it)| *it == text).unwrap().0;
        let list = h.rows(&LIST);
        let list = list.iter().find(|(_, it)| it == "alpha").unwrap().0;
        assert!(list.y < line.y, "{list:?} {line:?}");
    });
}

/// Alt+1 снимает список, как любая другая клавиша; окно поуже - список у своего слова.
#[test]
fn narrowed_editor_keeps_the_list_at_its_word() {
    in_both_orders(FILES, |h| {
        listed(h);
        let way = under_its_line(h, "alp");
        h.resize(500.0, 300.0);
        assert!(labels(h).is_some());
        assert_eq!(under_its_line(h, "alp"), way);
        let right = |(rect, _): &(Rect, String)| rect.x + rect.width;
        assert!(
            h.rows(&LIST).iter().map(right).all(|it| it <= 500.0),
            "в окне"
        );
        h.key("Alt+1");
        assert_eq!(labels(h), None);
    });
}

/// Список поверх строки поиска; набор в тексте при открытой строке.
#[test]
fn list_stands_over_the_find_line() {
    in_both_orders(FILES, |h| {
        let text = long(h, |_| 8);
        h.key("Ctrl+F");
        h.click(&h.text_area("a.rs"), 8, 2);
        h.key("p");
        h.settle();
        assert!(h.visible(&INPUT_LINE), "строки поиска нет");
        assert!(
            h.rows(&h.text_area("a.rs"))
                .iter()
                .any(|(_, it)| *it == text.replace("pp", "ppp"))
        );
        assert!(h.visible(&LIST), "списка нет: {:?}", labels(h));
        let order = &h.see::<crate::exec::view::Stack>(&()).unwrap().order;
        let at = |area| order.iter().position(|it| it == area).unwrap();
        assert!(at(&LIST) < at(&INPUT_LINE), "{order:?}");
    });
}

/// Окошко поверх списка снимает его; под окошком список не открывается.
#[test]
fn window_over_the_list_takes_it_off() {
    in_both_orders(FILES, |h| {
        listed(h);
        h.quit();
        assert!(h.title().is_some());
        assert_eq!(labels(h), None);
        h.settle();
        assert_eq!(labels(h), None);
    });
}

/// Ответ, пришедший под окошко, списка не открывает.
#[test]
fn answer_under_a_window_opens_no_list() {
    in_both_orders(FILES, |h| {
        serves(h, &["alpha", "alpine"]);
        go(h, "a.rs", (1, 2));
        h.key("p");
        h.quit();
        assert!(h.title().is_some());
        h.settle();
        assert_eq!(labels(h), None);
    });
}

/// Закрытый текст уносит список.
#[test]
fn closed_text_takes_the_list() {
    in_both_orders(FILES, |h| {
        listed(h);
        let path = h.path("a.rs");
        h.exec.send(TextsMsg::CloseDiscarding { paths: vec![path] });
        assert_eq!(labels(h), None);
        assert!(!h.visible(&LIST));
    });
}

/// Паника посреди набора: список потерян, набор дошёл до текста, следующая буква снова
/// спрашивает. Запаниковавший на событии ввода (`UserInput`) спрашивает уже о нём.
#[test]
fn panic_in_the_middle_of_typing_loses_only_the_list() {
    for (at, after) in [
        (ComponentCall::OnEvent, Some((vec!["alpha"], 0))),
        (ComponentCall::Handle, None),
    ] {
        in_both_orders(FILES, |h| {
            listed(h);
            h.panic_at(ComponentId::Completion, at, 0);
            h.key("h");
            h.settle();
            h.assert_panicked();
            assert_eq!(h.text("a.rs"), "alpha\nalph\n");
            assert_eq!(labels(h), after, "{at:?}");
            h.key("Backspace");
            h.key("h");
            h.settle();
            assert_eq!(labels(h), Some((vec!["alpha"], 0)), "{at:?}");
            h.key("Tab");
            assert_eq!(h.text("a.rs"), "alpha\nalpha\n");
        });
    }
}

/// Правка сервера в другом месте (импорт) встаёт вместе со словом.
#[test]
fn edits_elsewhere_come_with_the_word() {
    in_both_orders(FILES, |h| {
        let edit = json!({"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 0}}, "newText": "use a;\n"});
        let items = json!([{"label": "alpine", "additionalTextEdits": [edit]}]);
        h.answers("textDocument/completion", Ok(items));
        go(h, "a.rs", (1, 2));
        h.key("p");
        h.settle();
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "use a;\nalpha\nalpine\n");
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 2, column: 6 });
    });
}

#[test]
fn pointer_over_a_row_lights_it_and_is_a_hand() {
    in_both_orders(FILES, |h| {
        listed(h);
        let at = h.label(&LIST, "alpine");
        h.exec.move_pointer(at);
        assert_eq!(
            h.exec.cursor_icon(),
            crate::exec::input::CursorIcon::Pointer
        );
        h.click_at(at, Button::Left);
        assert_eq!(h.text("a.rs"), "alpha\nalpine\n");
    });
}

/// Короткий список колесом не листается: колесо над ним - тексту.
#[test]
fn wheel_over_a_short_list_rolls_the_text() {
    in_both_orders(FILES, |h| {
        long(h, |_| 2);
        let over = h.label(&LIST, "alpine");
        let top = |h: &Harness| h.see::<Viewport>(&h.path("a.rs")).unwrap().top;
        h.wheel(over, 1.0);
        h.wait(2000);
        assert!(top(h) > 0.0, "текст прокручен");
    });
}

/// Правая кнопка в текст закрывает список: открывается меню текста.
#[test]
fn right_press_in_the_text_closes_the_list() {
    in_both_orders(FILES, |h| {
        long(h, |_| 2);
        assert!(h.visible(&LIST));
        let at = h.at(&h.text_area("a.rs"), 8, 3);
        h.click_at(at, Button::Right);
        assert!(!h.visible(&LIST), "список закрыт");
    });
}
