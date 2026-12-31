//! Дополнение: список вариантов сервера, а без сервера - слов файла; клавиши списка, вставка, место
//! списка у слова.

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

fn completion_list(h: &Harness) -> Option<&CompletionListView> {
    h.see::<CompletionList>(&())
}

/// Подписи строк открытого списка и номер выбранной.
fn labels(h: &Harness) -> Option<(Vec<&str>, usize)> {
    let list = completion_list(h)?;
    let labels = list.rows.iter().map(|row| row.label.as_str()).collect();

    Some((labels, list.selected))
}

fn caret(h: &Harness, name: &str) -> TextPosition {
    h.see::<Caret>(&h.path(name)).unwrap().position
}

/// Открывает файл `name` и ставит курсор на место `at`, не записывая переход в историю.
fn move_caret(h: &mut Harness, name: &str, at: (usize, usize)) {
    h.open(name, false);
    let path = h.path(name);
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: at.into(),
        cause: JumpCause::NoHistory,
    });
}

/// Отныне на вопрос о вариантах сервер отвечает `labels`.
fn set_server_items(h: &Harness, labels: &[&str]) {
    let items: Vec<_> = labels.iter().map(|label| json!({"label": label})).collect();
    h.answers("textDocument/completion", Ok(json!(items)));
}

/// Набирает "p" после "al" во второй строке `a.rs` и ждёт списка из "alpha" и "alpine".
pub(super) fn open_answered_list(h: &mut Harness) {
    set_server_items(h, &["alpha", "alpine"]);
    move_caret(h, "a.rs", (1, 2));
    h.key("p");
    h.settle();
    assert_eq!(labels(h), Some((vec!["alpha", "alpine"], 0)));
}

/// Открывает `a.rs`; на вопрос о вариантах сервер ответит "alpha" и "alpine".
pub(super) fn prepare_server(h: &mut Harness) {
    set_server_items(h, &["alpha", "alpine"]);
    h.open("a.rs", false);
}

/// Набирает букву и ждёт ответа сервера.
pub(super) fn type_letter(h: &mut Harness) {
    h.key("a");
    h.settle();
}

/// Открывает список у начала текста.
pub(super) fn open_list(h: &mut Harness) {
    prepare_server(h);
    type_letter(h);
    assert!(labels(h).is_some());
}

/// Наводит указатель на вторую строку списка.
pub(super) fn hover_list(h: &mut Harness) {
    let at = h.label(&LIST, "alpine");
    h.exec.move_pointer(at);
}

#[test]
fn typed_letter_opens_the_list_of_the_server_and_tab_inserts() {
    in_both_orders(FILES, |h| {
        set_server_items(h, &["alpha", "alpine"]);
        move_caret(h, "a.rs", (1, 2));
        h.key("p");
        assert_eq!(labels(h), None, "ответа ещё нет");
        h.settle();
        assert_eq!(labels(h), Some((vec!["alpha", "alpine"], 0)));
        assert!(h.is_visible(&LIST));
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpha\n");
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 1, column: 5 });
        assert_eq!(labels(h), None);
    });
}

/// Буквы и Backspace идут в текст, а не в список: он сужается по набранному слову.
#[test]
fn letter_reaches_the_text_and_narrows_the_list() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        h.key("h");
        assert_eq!(h.text("a.rs"), "alpha\nalph\n");
        assert_eq!(labels(h), Some((vec!["alpha"], 0)), "до ответа - прежние");
        h.settle();
        h.key("Backspace");
        assert_eq!(h.text("a.rs"), "alpha\nalp\n");
        assert!(labels(h).is_some());
    });
}

/// Прочие клавиши закрывают список, отменяют вопрос серверу и делают своё дело.
#[test]
fn other_key_closes_the_list_and_goes_on() {
    for key in ["Left", "Enter", "Ctrl+A", "Alt+A"] {
        in_both_orders(FILES, |h| {
            open_answered_list(h);
            h.key("h");
            let cancelled_before = h.cancelled_requests();
            h.work();
            h.key(key);
            assert_eq!(labels(h), None, "{key}");
            assert!(
                h.cancelled_requests() > cancelled_before,
                "{key}: вопрос снят"
            );
            h.settle();
            assert_eq!(labels(h), None, "{key}: ответ не открыл");
        });
    }
}

#[test]
fn down_picks_the_next_and_esc_closes() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        h.key("Down");
        assert_eq!(labels(h), Some((vec!["alpha", "alpine"], 1)));
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 1, column: 3 });
        h.key("Esc");
        assert_eq!(labels(h), None);
        assert_eq!(h.text("a.rs"), "alpha\nalp\n");
        retype_letter(h);
        h.key("Down");
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpine\n");
    });
}

/// Стирает букву и набирает её заново: закрытый список открывается снова.
fn retype_letter(h: &mut Harness) {
    h.key("Backspace");
    h.key("p");
    h.settle();
    assert_eq!(labels(h), Some((vec!["alpha", "alpine"], 0)));
}

/// Щелчок по строке списка вставляет её, щелчок мимо закрывает список.
#[test]
fn press_on_a_row_inserts_it_and_beside_closes() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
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

/// Текст уже изменил другой компонент: ответ о прежнем тексте списка не открывает.
#[test]
fn answer_about_the_former_text_is_dropped() {
    in_both_orders(FILES, |h| {
        set_server_items(h, &["alpha", "alpine"]);
        move_caret(h, "a.rs", (1, 2));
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

/// Вставка заменяет слово целиком, вместе с набранным после ответа.
#[test]
fn insertion_takes_the_word_typed_after_the_answer() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        set_server_items(h, &[]);
        h.key("i");
        assert_eq!(labels(h), Some((vec!["alpine"], 0)));
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpine\n");
        assert_eq!(caret(h, "a.rs"), TextPosition { line: 1, column: 6 });
    });
}

/// Текст изменил другой компонент: список закрыт, и Tab снова двигает строку, а по прежнему месту
/// слова ничего не вставляет.
#[test]
fn list_of_a_text_edited_aside_is_closed() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        let path = h.path("a.rs");
        let revision = h.see::<Text>(&path).unwrap().revision();
        let start = TextPosition { line: 1, column: 0 };
        h.exec.send(TextsMsg::Edit {
            path,
            revision,
            command: pepe_core::Command::Replace(vec![(start, start, "// ".into())]),
            reveal: false,
        });
        assert_eq!(labels(h), None);
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\n//     alp\n");
    });
}

/// Файл перечитан с диска: вариантов его прежнего текста на экране нет.
#[test]
fn list_of_a_reread_text_is_closed() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        let (path, revision) = (
            h.path("a.rs"),
            h.see::<Text>(&h.path("a.rs")).unwrap().revision(),
        );
        let buffer = pepe_core::Buffer::decoded(&path, "alpha\nal\n".as_bytes(), None);
        h.exec.send(TextsMsg::Reload {
            path,
            revision,
            buffer,
            detected_indentation: pepe_core::IndentationLayer::default(),
            stamp: None,
        });
        assert_eq!(labels(h), None);
    });
}

/// Без сервера в списке слова файла, а стоит он у начала слова.
#[test]
fn text_without_a_server_lists_its_words() {
    in_both_orders(FILES, |h| {
        move_caret(h, "c.txt", (1, 2));
        h.key("о");
        assert_eq!(labels(h), Some((vec!["слово", "словарь"], 0)));
        assert_eq!(completion_list(h).unwrap().at, (1, 0));
        h.key("Down");
        h.key("Tab");
        assert_eq!(h.text("c.txt"), "слово словарь\nсловарь\n");
    });
}

/// Когда по набранному ничего не подходит, список скрыт, но вопрос серверу остаётся: ответ на него
/// открывает список снова.
#[test]
fn folded_list_keeps_the_question_and_the_answer_opens_it() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        set_server_items(h, &["alpzen"]);
        h.key("z");
        assert_eq!(labels(h), None);
        h.settle();
        assert_eq!(labels(h), Some((vec!["alpzen"], 0)));
    });
}

/// Расстояние по высоте от строки `text` до строки "alpha" в списке под ней.
fn distance_to_list(h: &Harness, text: &str) -> f64 {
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
    let distance = row.y - line.y;
    assert!(
        distance > ROW_HEIGHT && distance < 3.0 * ROW_HEIGHT,
        "{row:?} {line:?}"
    );

    distance
}

/// Открывает текст из шестидесяти строк "alphaN" и набирает "p" после "al" в ряду, который назовёт
/// `choose_row`. Возвращает новый текст этой строки.
fn open_long_text(h: &mut Harness, choose_row: impl FnOnce(&Harness) -> usize) -> String {
    let text: String = (0..60).map(|index| format!("alpha{index}\n")).collect();
    std::fs::write(h.path("a.rs"), &text).unwrap();
    set_server_items(h, &["alpha", "alpine"]);
    h.open("a.rs", false);
    let row = choose_row(h);
    h.click(&h.text_area("a.rs"), row, 2);
    h.key("p");
    h.settle();
    assert!(labels(h).is_some());

    format!("alppha{row}")
}

#[test]
fn list_rides_with_the_text_while_it_scrolls() {
    in_both_orders(FILES, |h| {
        let text = open_long_text(h, |_| 8);
        let distance = distance_to_list(h, &text);
        let at = h.at(&h.text_area("a.rs"), 2, 2);
        let top = |h: &Harness| h.see::<Viewport>(&h.path("a.rs")).unwrap().top;
        let top_before = top(h);
        h.wheel(at, 1.0);
        for _ in 0..8 {
            h.wait(30);
            assert_eq!(distance_to_list(h, &text), distance);
        }
        assert!(top(h) > top_before, "текст ехал");
        assert!(h.is_visible(&LIST));
    });
}

/// У нижнего края экрана список открывается над словом.
#[test]
fn list_at_the_bottom_stands_above_the_word() {
    in_both_orders(FILES, |h| {
        let text = open_long_text(h, |h| h.rows(&h.text_area("a.rs")).len() - 2);
        let area = h.text_area("a.rs");
        let rows = h.rows(&area);
        let line = rows.iter().find(|(_, it)| *it == text).unwrap().0;
        let list = h.rows(&LIST);
        let list = list.iter().find(|(_, it)| it == "alpha").unwrap().0;
        assert!(list.y < line.y, "{list:?} {line:?}");
    });
}

/// В узком окне список остаётся у своего слова. Alt+1 закрывает его, как любая другая клавиша.
#[test]
fn narrowed_editor_keeps_the_list_at_its_word() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        let distance = distance_to_list(h, "alp");
        h.resize(500.0, 300.0);
        assert!(labels(h).is_some());
        assert_eq!(distance_to_list(h, "alp"), distance);
        let right_edge = |(rect, _): &(Rect, String)| rect.x + rect.width;
        assert!(
            h.rows(&LIST).iter().map(right_edge).all(|it| it <= 500.0),
            "в окне"
        );
        h.key("Alt+1");
        assert_eq!(labels(h), None);
    });
}

/// Список стоит поверх строки поиска, когда набирают в тексте, а она открыта.
#[test]
fn list_stands_over_the_find_line() {
    in_both_orders(FILES, |h| {
        let text = open_long_text(h, |_| 8);
        h.key("Ctrl+F");
        h.click(&h.text_area("a.rs"), 8, 2);
        h.key("p");
        h.settle();
        assert!(h.is_visible(&INPUT_LINE), "строки поиска нет");
        assert!(
            h.rows(&h.text_area("a.rs"))
                .iter()
                .any(|(_, it)| *it == text.replace("pp", "ppp"))
        );
        assert!(h.is_visible(&LIST), "списка нет: {:?}", labels(h));
        let order = &h.see::<crate::exec::view::Stack>(&()).unwrap().order;
        let order_index = |area| order.iter().position(|it| it == area).unwrap();
        assert!(order_index(&LIST) < order_index(&INPUT_LINE), "{order:?}");
    });
}

/// Окошко закрывает список, а пока оно открыто, список не открывается.
#[test]
fn window_over_the_list_takes_it_off() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        h.quit();
        assert!(h.title().is_some());
        assert_eq!(labels(h), None);
        h.settle();
        assert_eq!(labels(h), None);
    });
}

/// Ответ, который пришёл при открытом окошке, список не открывает.
#[test]
fn answer_under_a_window_opens_no_list() {
    in_both_orders(FILES, |h| {
        set_server_items(h, &["alpha", "alpine"]);
        move_caret(h, "a.rs", (1, 2));
        h.key("p");
        h.quit();
        assert!(h.title().is_some());
        h.settle();
        assert_eq!(labels(h), None);
    });
}

/// Вместе с текстом закрывается и список.
#[test]
fn closed_text_takes_the_list() {
    in_both_orders(FILES, |h| {
        open_answered_list(h);
        let path = h.path("a.rs");
        h.exec.send(TextsMsg::CloseDiscarding { paths: vec![path] });
        assert_eq!(labels(h), None);
        assert!(!h.is_visible(&LIST));
    });
}

/// После паники посреди набора теряется только список: буква попадает в текст, а следующая снова
/// спрашивает сервер. Если паника случилась на событии `UserInput`, спрашивает уже эта буква.
#[test]
fn panic_in_the_middle_of_typing_loses_only_the_list() {
    for (method, list_after_panic) in [
        (ComponentCall::OnEvent, Some((vec!["alpha"], 0))),
        (ComponentCall::Handle, None),
    ] {
        in_both_orders(FILES, |h| {
            open_answered_list(h);
            h.panic_at(ComponentId::Completion, method, 0);
            h.key("h");
            h.settle();
            h.assert_panicked();
            assert_eq!(h.text("a.rs"), "alpha\nalph\n");
            assert_eq!(labels(h), list_after_panic, "{method:?}");
            h.key("Backspace");
            h.key("h");
            h.settle();
            assert_eq!(labels(h), Some((vec!["alpha"], 0)), "{method:?}");
            h.key("Tab");
            assert_eq!(h.text("a.rs"), "alpha\nalpha\n");
        });
    }
}

/// Вместе со словом вставляется и правка сервера в другом месте, например импорт.
#[test]
fn edits_elsewhere_come_with_the_word() {
    in_both_orders(FILES, |h| {
        let edit = json!({"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 0}}, "newText": "use a;\n"});
        let items = json!([{"label": "alpine", "additionalTextEdits": [edit]}]);
        h.answers("textDocument/completion", Ok(items));
        move_caret(h, "a.rs", (1, 2));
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
        open_answered_list(h);
        let at = h.label(&LIST, "alpine");
        let fills = |h: &Harness| -> Vec<String> {
            let list = h.exec.drawn(&LIST).next().expect("список нарисован");
            let is_fill = |item: &&pepe_ui::draw::Item| {
                matches!(
                    item,
                    pepe_ui::draw::Item::Fill { .. } | pepe_ui::draw::Item::Round { .. }
                )
            };

            (list.items().iter().filter(is_fill))
                .map(|item| format!("{item:?}"))
                .collect()
        };
        let fills_before = fills(h);
        h.exec.move_pointer(at);
        assert_eq!(
            h.exec.cursor_icon(),
            crate::exec::input::CursorIcon::Pointer
        );
        assert_ne!(fills(h), fills_before, "строка подсвечена");
        h.click_at(at, Button::Left);
        assert_eq!(h.text("a.rs"), "alpha\nalpine\n");
    });
}

/// Короткому списку прокручиваться некуда: колесо над ним прокручивает текст.
#[test]
fn wheel_over_a_short_list_rolls_the_text() {
    in_both_orders(FILES, |h| {
        open_long_text(h, |_| 2);
        let at = h.label(&LIST, "alpine");
        let top = |h: &Harness| h.see::<Viewport>(&h.path("a.rs")).unwrap().top;
        let top_before = top(h);
        h.wheel(at, 1.0);
        h.wait(2000);
        assert!(top(h) > top_before, "текст прокручен");
    });
}

/// Правая кнопка в тексте закрывает список и открывает меню.
#[test]
fn right_press_in_the_text_closes_the_list() {
    in_both_orders(FILES, |h| {
        open_long_text(h, |_| 2);
        assert!(h.is_visible(&LIST));
        let at = h.at(&h.text_area("a.rs"), 8, 3);
        h.click_at(at, Button::Right);
        assert!(!h.is_visible(&LIST), "список закрыт");
        assert!(h.popup(AreaId::Menu), "меню открыто");
    });
}
