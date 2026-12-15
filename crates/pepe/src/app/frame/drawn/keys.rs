//! Вкладка "Клавиши" экрана настроек.

use super::*;
use crate::chrome::setup::settings_dialog::KEYS;
use crate::paint::{KeyLine, KeySpot, Spot};
use crate::text::{Text, t};
use pepe_ui::keys::{Act, KeyName, Mods, Stroke};

/// Строка действия `act` в списке показанной вкладки.
fn line(app: &App, act: Act) -> usize {
    let setup = crate::app::component::Has::<crate::chrome::setup::Setup>::part(&app.parts);
    let view = setup.keys_view(app.parts.config.settings());
    let view = view.unwrap();
    let found = (view.lines.iter()).position(|line| match line {
        KeyLine::Act(row) => row.name == act.name(),
        KeyLine::Group { .. } => false,
    });

    found.unwrap()
}

/// Поле поиска показанной вкладки - пустое, затем набрано `text`.
fn search(app: &mut App, text: &str) {
    crate::app::tests::press(app, "Ctrl+A");
    crate::app::tests::press(app, "Backspace");
    crate::app::tests::deliver(app, &pepe_lib::keymap::pressed::press::text(text));
}

fn keys(spot: KeySpot) -> Target {
    Target::Form(Spot::Keys(spot))
}

#[test]
fn keys_tab_shows_groups_changed_names_and_taken_chips() {
    let (mut app, _events) = sized(1400);
    let (p, b) = (KeyName::Letter(b'P'), KeyName::Letter(b'B'));
    let (ctrl_p, ctrl_b) = (Stroke::new(Mods::CTRL, p), Stroke::new(Mods::CTRL, b));
    let text = format!(
        "key.find.file = {}\nkey.code.signature = {}\n",
        ctrl_p.file_name(),
        ctrl_b.file_name()
    );
    crate::app::tests::settings_on_disk(&mut app, &text);
    app.send(crate::chrome::setup::msg::SetupMsg::Open(KEYS));
    let (_, list) = frame(&mut app);
    let general = pepe_ui::keys::Group::General.name();
    assert!(drawn::text(&list, general).is_some());
    let changed = Phrase::ChangedActs(2).to_string();
    assert!(drawn::text(&list, &changed).is_some());
    assert!(drawn::text(&list, t(Text::ResetAll)).is_some());
    // Изменённое - имя цветом `accent`, прочие - цветом текста.
    assert_eq!(
        drawn::text_color(&list, Act::FindFile.name()),
        Some(color(&app, "accent"))
    );
    assert_eq!(
        drawn::text_color(&list, Act::FileSave.name()),
        Some(color(&app, "text"))
    );
    let find = line(&app, Act::FindFile);
    let chip = drawn::text(&list, &ctrl_p.to_string()).expect("плашка");
    assert!(chip.place.within(&hit(&app, keys(KeySpot::Chip(find, 0)))));
    let ctrl_shift_n = Stroke::new(Mods::CTRL.with(Mods::SHIFT), KeyName::Letter(b'N'));
    assert!(drawn::text(&list, &ctrl_shift_n.to_string()).is_none());
    // Умолчание, отданное другому действию, - приглушённая плашка с предупреждением.
    let definition = Act::CodeDefinition.name();
    search(&mut app, definition);
    let (_, list) = frame(&mut app);
    let taken = drawn::text(&list, &ctrl_b.to_string()).expect("плашка");
    assert_eq!(taken.color, color(&app, "dim"));
    assert_eq!(drawn::icon_at(&list, taken), Some(Icon::Warning));
    // Поиск без совпадений - надпись пустого списка.
    search(&mut app, "zzzz");
    let (_, list) = frame(&mut app);
    assert!(drawn::text(&list, t(Text::NothingFound)).is_some());
}

#[test]
fn record_surface_shows_the_candidate_the_verdict_and_both_buttons() {
    let (mut app, _events) = sized(1400);
    app.send(crate::chrome::setup::msg::SetupMsg::Open(KEYS));
    let duplicate = Act::EditDuplicate.name();
    search(&mut app, duplicate);
    let at = line(&app, Act::EditDuplicate);
    let chip = Spot::Keys(KeySpot::Chip(at, 0));
    app.send(crate::chrome::setup::msg::SetupMsg::Click(Some(chip)));
    let ctrl_w = Stroke::new(Mods::CTRL, KeyName::Letter(b'W'));
    crate::app::tests::press(&mut app, "Ctrl+W");
    let (_, list) = frame(&mut app);
    let assign = drawn::text(&list, t(Text::Assign)).expect("основная кнопка");
    assert!(assign.place.within(&hit(&app, keys(KeySpot::Confirm))));
    let cancel = drawn::text(&list, t(Text::Cancel)).expect("кнопка отмены");
    let cancel_place = hit(&app, keys(KeySpot::Cancel));
    assert!(cancel.place.within(&cancel_place));
    assert!(cancel.place.right <= assign.place.left);
    // Клавиши кнопок - из раскладки неизменяемых действий.
    let esc = app.painter.key(Act::CommonCancel).to_owned();
    let esc = drawn::text(&list, &esc).expect("клавиша");
    assert!(esc.place.within(&cancel_place));
    let why = Phrase::WorksHere {
        context: &pepe_ui::keys::Context::Editor.name(),
        act: &Act::TabsClose.name(),
    };
    // Итог переносится по словам: его строки подряд дают всю фразу.
    let why = why.to_string();
    let texts: Vec<&str> = (list.iter())
        .filter_map(|drawn| match &drawn.kind {
            Kind::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let start = (texts.iter())
        .rposition(|text| !text.is_empty() && why.starts_with(text))
        .expect("первая строка итога");
    let mut joined = String::new();
    for text in &texts[start..] {
        if joined.len() >= why.len() {
            break;
        }
        joined.push_str(text);
    }
    assert_eq!(joined, why);
    let candidate = drawn::text(&list, &ctrl_w.to_string()).expect("плашка записи");
    assert_eq!(candidate.color, color(&app, "dim"));
    // Поверхность - под плашкой, у которой открыта.
    let chip = hit(&app, keys(KeySpot::Chip(at, 0)));
    assert!(assign.place.top > chip.bottom);
    // Неопознанная клавиша - итог красным, запись продолжается.
    let unknown = pepe_lib::keymap::pressed::press::unknown();
    crate::app::tests::deliver(&mut app, &unknown);
    let (_, list) = frame(&mut app);
    assert_eq!(
        drawn::text_color(&list, t(Text::UnknownKey)),
        Some(color(&app, "error"))
    );
}
