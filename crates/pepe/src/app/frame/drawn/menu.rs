//! Меню действий в кадре.

use super::{color, frame, project};
use crate::editor::texts::msg::{Exchange, On, ScrollAfter, TextsMsg};
use crate::paint::{self, Target, drawn};
use crate::text::{Text, t};

/// Меню действий текста: клавиша пункта - из раскладки (после переопределения - новая), пункт,
/// который сейчас не сработает (буфер обмена занят чтением), серый.
#[test]
fn action_menu_rows_take_keys_from_the_keymap_and_grey_what_would_not_work() {
    let (_dir, mut app, _events) = project(1400, &["a.txt"], &["a.txt"], "one two\n");
    // Сочетание собрано из частей: строки с клавишами - только в раскладке.
    let chord = ["Ctrl", "Alt", "K"].join("+");
    let keys = format!("key.edit.copy = {chord}\n");
    crate::app::tests::settings_on_disk(&mut app, &keys);
    let all = TextsMsg::Apply {
        on: On::Shown,
        command: pepe_core::Command::SelectAll,
        scroll: ScrollAfter::Stay,
    };
    app.send(all);
    app.send(TextsMsg::Exchange(Exchange::Paste));
    crate::app::tests::right_click(&mut app, paint::Zone::Pane, Target::Text);
    let (_, list) = frame(&mut app);
    assert!(
        drawn::text(&list, &chord).is_some(),
        "клавиша - из раскладки"
    );
    let copy = drawn::text_color(&list, t(Text::Copy));
    assert_eq!(copy, Some(color(&app, "disabled")));
    let blame = drawn::text_color(&list, "Git Blame");
    assert_eq!(blame, Some(color(&app, "text")));
}
