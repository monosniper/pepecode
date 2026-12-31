//! Вкладка "Клавиши" экрана настроек: запись сочетания и её прерывание, кнопка "+", поиск по
//! нажатию, сброс и снятие сочетаний, поле поиска и вставка в него.

use std::fs;

use pepe_lib::{
    config::settings,
    editor::input_field::Field,
    keymap::{
        Bindings,
        key_press::press,
        keys_page::{KeymapInfo, KeysPage},
    },
};
use pepe_ui::{
    draw::parts::{KeySpot, SettingsPart, SettingsSpot},
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::{
    harness::{BOUND_SHORTCUT, HEIGHT, Harness, WIDTH, in_both_orders},
    vcs::both_repo,
};
use crate::{
    config::view::{CurrentSettings, Keymap},
    exec::{
        input::{Button, HitSpot},
        view::{Point, PointerTarget},
    },
    file_ops::view::NAME,
    files::view::TREE,
    settings_screen::view::{SCREEN, SettingsState},
};

/// Настройки, в которых изменены два сочетания.
const CHANGED_SHORTCUTS: &str = "key.edit.duplicate = Alt+D\nkey.find.file = Ctrl+P\n";

const FILES: &[(&str, &str)] = &[("a.txt", "а\n")];

/// Точка на высоте поля поиска: рядом с ней переключатель поиска по нажатию и "Сбросить все".
const HEADER_POINT: Point = Point { x: 0.0, y: 110.0 };

/// Записывает `CHANGED_SHORTCUTS` в файл настроек и применяет их.
fn apply_changed_shortcuts(h: &mut Harness) {
    let file = h.settings_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, CHANGED_SHORTCUTS).unwrap();
    h.configure(|current| {
        *current = settings::parse(CHANGED_SHORTCUTS).0;
        current.inlays = false;
    });
}

/// Открывает текст, а поверх него - вкладку "Клавиши".
fn open_keys_tab(h: &mut Harness) {
    h.open("a.txt", false);
    h.key("Ctrl+Comma");
    h.key("Tab");
    assert_eq!(selected_section(h), Some(1));
}

fn selected_section(h: &Harness) -> Option<usize> {
    h.see::<SettingsState>(&()).map(|it| it.selected.0)
}

fn shortcuts(h: &Harness, action: KeyAction) -> Vec<String> {
    let keymap = h.see::<Keymap>(&()).unwrap();

    keymap
        .shortcuts(action)
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn settings_text(h: &Harness) -> String {
    fs::read_to_string(h.settings_file()).unwrap_or_default()
}

/// Надписи экрана с верхом и левым краем; соседние куски одной строки слиты в одну надпись.
fn screen_texts(h: &Harness) -> Vec<(String, i32, f32)> {
    let mut texts: Vec<(String, i32, f32)> = Vec::new();
    for draw_list in h.exec.drawn(&SCREEN) {
        let mut last_right = f32::MIN;
        for item in draw_list.texts() {
            match texts.last_mut() {
                Some((text, top, _))
                    if *top == item.top && (item.left - last_right).abs() < 1.0 =>
                {
                    text.push_str(item.text);
                }
                _ => texts.push((item.text.to_owned(), item.top, item.left)),
            }
            last_right = item.left + item.width;
        }
    }

    texts
}

fn is_drawn(h: &Harness, text: &str) -> bool {
    screen_texts(h).iter().any(|(it, ..)| it == text)
}

/// Действия, чьи имена видны в списке: он правее разделов и ниже поля поиска.
fn visible_actions(h: &Harness) -> Vec<KeyAction> {
    let texts = screen_texts(h);
    let names: Vec<&String> = (texts.iter())
        .filter(|(_, top, left)| *left > 300.0 && *top > 140)
        .map(|(it, ..)| it)
        .collect();
    let is_visible = |action: &&KeyAction| names.iter().any(|it| *it == action.name());

    KeyAction::ALL.iter().filter(is_visible).copied().collect()
}

/// Что на экране настроек под точкой.
fn spot_under(h: &mut Harness, at: Point) -> Option<SettingsSpot> {
    h.exec.move_pointer(at);
    let hovered = h
        .see::<PointerTarget>(&())
        .and_then(|target| target.hovered.clone());

    match hovered {
        Some((_, HitSpot::Settings(spot))) => Some(spot),
        _ => None,
    }
}

/// Ищет точку, под которой стоит `wanted_spot`, не дальше 120 точек по высоте от `last_point`.
fn find_spot(h: &mut Harness, wanted_spot: KeySpot, last_point: Point) -> Option<Point> {
    let wanted_spot = SettingsSpot::Spot(SettingsPart::Keys(wanted_spot));
    let rows =
        (last_point.y - 120.0).max(2.0) as usize..(last_point.y + 120.0).min(HEIGHT) as usize;
    for y in rows.step_by(5) {
        for x in (2..WIDTH as usize).step_by(5) {
            let at = Point {
                x: x as f64 + 0.5,
                y: y as f64 + 0.5,
            };
            if spot_under(h, at) == Some(wanted_spot) {
                return Some(at);
            }
        }
    }

    None
}

/// Ищет в строке действия `action` место, которое подходит `is_wanted`, и возвращает его точку.
fn spot_in_row(
    h: &mut Harness,
    action: KeyAction,
    is_wanted: fn(KeySpot) -> bool,
) -> (KeySpot, Point) {
    let texts = screen_texts(h);
    let (_, top, _) = texts
        .iter()
        .find(|(it, ..)| it == action.name())
        .unwrap_or_else(|| panic!("строки {action:?} нет: {texts:?}"));
    for dy in [4.0, 8.0, 12.0] {
        for x in (2..WIDTH as usize).step_by(2) {
            let at = Point {
                x: x as f64 + 0.5,
                y: f64::from(*top) + dy,
            };
            if let Some(SettingsSpot::Spot(SettingsPart::Keys(spot))) = spot_under(h, at)
                && is_wanted(spot)
            {
                return (spot, at);
            }
        }
    }

    panic!("места на строке {action:?} нет")
}

fn click(h: &mut Harness, at: Point) {
    h.click_at(at, Button::Left);
    h.settle();
}

fn click_spot(h: &mut Harness, wanted_spot: KeySpot, last_point: Point) {
    let at = find_spot(h, wanted_spot, last_point)
        .unwrap_or_else(|| panic!("{wanted_spot:?} не нашлось"));
    click(h, at);
}

/// Сочетание другого действия: показано, чьё оно, и предложена замена, которая пишет обе строки
/// файла. Своё же сочетание: "Уже назначено". Запись прерывают Esc и потеря фокуса окном, а окошко
/// записи закрывают второй Esc и повторное нажатие "+".
#[test]
fn collision_offers_replace_and_writes_both_lines() {
    in_both_orders(FILES, |h| {
        apply_changed_shortcuts(h);
        open_keys_tab(h);
        h.type_in(KeyAction::CodeSignature.name());
        let (_, add_button) = spot_in_row(h, KeyAction::CodeSignature, |it| {
            matches!(it, KeySpot::Add(_))
        });
        click(h, add_button);
        h.key("Ctrl+B");
        let taken_message = Phrase::ShortcutTakenBy([KeyAction::CodeDefinition].into()).to_string();
        assert!(is_drawn(h, &taken_message), "{:?}", screen_texts(h));
        assert!(is_drawn(h, t(UiText::Replace)));
        h.key("Esc");
        assert!(!is_drawn(h, &taken_message), "запись не остановлена");
        let popup_button =
            find_spot(h, KeySpot::PopupAdd, add_button).expect("поверхность закрыта");
        let is_popup_open = |h: &mut Harness| {
            spot_under(h, popup_button)
                == Some(SettingsSpot::Spot(SettingsPart::Keys(KeySpot::PopupAdd)))
        };
        h.key("Esc");
        assert!(!is_popup_open(h), "поверхность осталась");
        assert_eq!(selected_section(h), Some(1));
        click(h, add_button);
        h.key("Ctrl+P");
        assert!(is_drawn(h, t(UiText::AlreadySet)), "{:?}", screen_texts(h));
        assert!(!is_drawn(h, t(UiText::Replace)) && !is_drawn(h, t(UiText::Assign)));
        h.focus_window(false);
        h.settle();
        assert!(!is_drawn(h, t(UiText::AlreadySet)), "запись не прервана");
        assert!(is_popup_open(h));
        h.focus_window(true);
        h.settle();
        click(h, add_button);
        assert!(!is_popup_open(h), "\"+\" не закрыл поверхность");
        click(h, add_button);
        h.key("Ctrl+B");
        click_spot(h, KeySpot::Confirm, add_button);
        h.work();
        assert!(shortcuts(h, KeyAction::CodeDefinition).is_empty());
        assert_eq!(shortcuts(h, KeyAction::CodeSignature), ["Ctrl+P", "Ctrl+B"]);
        let stored_keymap = settings::parse(&settings_text(h)).0.keymap;
        assert!(
            stored_keymap
                .shortcuts(KeyAction::CodeDefinition)
                .is_empty()
        );
        let stored_shortcuts: Vec<String> =
            (stored_keymap.shortcuts(KeyAction::CodeSignature).iter())
                .map(ToString::to_string)
                .collect();
        assert_eq!(stored_shortcuts, ["Ctrl+P", "Ctrl+B"]);
    });
}

/// Поиск по нажатию показывает действия последнего нажатого сочетания, но самих действий не
/// исполняет. Выключают его повторный щелчок и Esc, а вкладка остаётся открытой.
#[test]
fn search_by_press_finds_the_last_stroke_and_toggles_off() {
    in_both_orders(FILES, |h| {
        apply_changed_shortcuts(h);
        open_keys_tab(h);
        let tabs = h.tabs();
        let all_actions = visible_actions(h);
        assert!(all_actions.len() > 1);
        click_spot(h, KeySpot::ByPress, HEADER_POINT);
        h.key("Ctrl+W");
        h.key("Alt+D");
        let with_shortcut = [KeyAction::EditDuplicate, KeyAction::FindDirectory];
        assert_eq!(visible_actions(h), with_shortcut);
        assert_eq!(h.tabs(), tabs, "Ctrl+W исполнено");
        click_spot(h, KeySpot::ByPress, HEADER_POINT);
        assert_eq!(
            visible_actions(h),
            all_actions,
            "поиск по нажатию не выключен"
        );
        click_spot(h, KeySpot::ByPress, HEADER_POINT);
        h.key("Esc");
        h.key("Alt+D");
        assert_eq!(
            visible_actions(h),
            all_actions,
            "Esc не выключил поиск по нажатию"
        );
        assert_eq!(selected_section(h), Some(1));
        assert_eq!(h.tabs(), tabs);
    });
}

/// Клавиша без сочетания ничего не ищет, и прокрученный список остаётся на месте.
#[test]
fn press_without_a_shortcut_does_not_scroll_the_list() {
    in_both_orders(FILES, |h| {
        open_keys_tab(h);
        click_spot(h, KeySpot::ByPress, HEADER_POINT);
        let all_texts = screen_texts(h);
        let middle = Point {
            x: WIDTH / 2.0,
            y: HEIGHT / 2.0,
        };
        h.wheel(middle, 3.0);
        h.wait(1000);
        let scrolled_texts = screen_texts(h);
        assert_ne!(scrolled_texts, all_texts);
        h.exec.key(&press::unnamed('ろ'));
        h.wait(1000);
        assert_eq!(screen_texts(h), scrolled_texts);
    });
}

/// Изменённых сочетаний нет, есть только строка с ошибкой: "Сбросить все" убирает и её.
#[test]
fn broken_shortcut_alone_can_be_reset() {
    in_both_orders(FILES, |h| {
        let text = "key.edit.duplicate = Ctrl+Нет\n";
        let file = h.settings_file();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        h.configure(|current| *current = settings::parse(text).0);
        open_keys_tab(h);
        click_spot(h, KeySpot::ResetAll, HEADER_POINT);
        assert_eq!(h.title().as_deref(), Some(t(UiText::ResetAllQuestion)));
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert!(!settings_text(h).contains("key."), "{}", settings_text(h));
    });
}

/// "Сбросить" у строки пишет файл сразу, "Сбросить все" - после вопроса. Крестик у второго
/// сочетания снимает только его.
#[test]
fn reset_of_a_line_and_the_chip_cross_are_stored_at_once() {
    in_both_orders(FILES, |h| {
        apply_changed_shortcuts(h);
        open_keys_tab(h);
        h.type_in(KeyAction::EditDuplicate.name());
        let (_, reset_button) = spot_in_row(h, KeyAction::EditDuplicate, |it| {
            matches!(it, KeySpot::Reset(_))
        });
        click(h, reset_button);
        assert_eq!(h.title(), None, "окошко у сброса строки");
        let defaults = Bindings::default();
        let default_shortcuts = |action: KeyAction| -> Vec<String> {
            defaults
                .shortcuts(action)
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            shortcuts(h, KeyAction::EditDuplicate),
            default_shortcuts(KeyAction::EditDuplicate)
        );
        assert!(
            !settings_text(h).contains("key.edit.duplicate"),
            "{}",
            settings_text(h)
        );
        assert!(
            h.see::<Keymap>(&())
                .unwrap()
                .is_changed(KeyAction::FindFile)
        );
        click_spot(h, KeySpot::ResetAll, HEADER_POINT);
        assert_eq!(h.title().as_deref(), Some(t(UiText::ResetAllQuestion)));
        h.key("Left");
        h.key("Enter");
        h.work();
        assert!(
            !h.see::<Keymap>(&())
                .unwrap()
                .is_changed(KeyAction::FindFile)
        );
        assert!(
            !settings_text(h).contains("key.find.file"),
            "{}",
            settings_text(h)
        );
        h.key("Ctrl+A");
        h.type_in(KeyAction::EditRedo.name());
        let (_, remove_button) = spot_in_row(h, KeyAction::EditRedo, |it| {
            matches!(it, KeySpot::Remove(_, 1))
        });
        click(h, remove_button);
        assert_eq!(shortcuts(h, KeyAction::EditRedo), ["Ctrl+Shift+Z"]);
        assert!(
            settings_text(h).contains("key.edit.redo"),
            "{}",
            settings_text(h)
        );
    });
}

/// Tab и Shift+Tab переключают разделы, стрелка вниз выбирает следующую строку, и записанное
/// сочетание достаётся ей. Ctrl+, закрывает экран.
#[test]
fn tab_switches_sections_and_down_picks_the_next_line() {
    in_both_orders(FILES, |h| {
        apply_changed_shortcuts(h);
        open_keys_tab(h);
        h.key("Tab");
        assert_eq!(selected_section(h), Some(2));
        h.key("Shift+Tab");
        assert_eq!(selected_section(h), Some(1));
        let keymap = h.see::<Keymap>(&()).unwrap().clone();
        let problems = h
            .see::<CurrentSettings>(&())
            .unwrap()
            .settings
            .key_problems
            .clone();
        let info = KeymapInfo {
            keymap: &keymap,
            problems: &problems,
        };
        let lines = KeysPage::<Field>::default().lines(info);
        let actions: Vec<KeyAction> = lines.iter().filter_map(|it| it.act()).collect();
        h.key("Down");
        h.key("Enter");
        h.key("Enter");
        h.key("Alt+Shift+D");
        h.key("Enter");
        h.work();
        assert!(shortcuts(h, actions[1]).contains(&"Alt+Shift+D".to_owned()));
        assert!(!shortcuts(h, actions[0]).contains(&"Alt+Shift+D".to_owned()));
        assert_eq!(selected_section(h), Some(1));
        h.key("Ctrl+Comma");
        assert_eq!(selected_section(h), None);
    });
}

/// Поле поиска берёт буквы, Ctrl+A и Backspace. Alt+1 оно не берёт, но и вкладка не меняется.
#[test]
fn search_field_takes_its_keys_and_alt_1_keeps_the_tab() {
    in_both_orders(FILES, |h| {
        apply_changed_shortcuts(h);
        open_keys_tab(h);
        let all_actions = visible_actions(h);
        h.key("A");
        assert!(is_drawn(h, "A"), "{:?}", screen_texts(h));
        assert_ne!(visible_actions(h), all_actions);
        h.key("Ctrl+A");
        h.key("Backspace");
        assert!(!is_drawn(h, "A"));
        assert_eq!(visible_actions(h), all_actions);
        h.key("Alt+1");
        assert_eq!(selected_section(h), Some(1));
        assert_eq!(visible_actions(h), all_actions);
        assert_eq!(h.text("a.txt"), "а\n");
        h.key("B");
        assert!(is_drawn(h, "B"), "{:?}", screen_texts(h));
    });
}

/// Ctrl+V вставляет текст в поле поиска, и список показывает найденное.
#[test]
fn paste_goes_into_the_search_field() {
    in_both_orders(FILES, |h| {
        apply_changed_shortcuts(h);
        h.copy_from_outside("дубл");
        open_keys_tab(h);
        h.key("Ctrl+V");
        h.work();
        assert!(is_drawn(h, "дубл"), "{:?}", screen_texts(h));
        let actions = visible_actions(h);
        assert!(actions.contains(&KeyAction::EditDuplicate), "{actions:?}");
        assert!(!actions.contains(&KeyAction::CodeDefinition), "{actions:?}");
        assert_eq!(h.text("a.txt"), "а\n");
    });
}

/// Сочетание, записанное в настройках для действия дерева, работает в дереве, хотя с лишним Alt
/// подходит и сочетание окна Ctrl+K. Прочие клавиши дерева работают, как раньше.
#[test]
fn shortcut_recorded_for_the_tree_works_in_it() {
    both_repo(FILES, |h| {
        open_keys_tab(h);
        h.type_in(KeyAction::TreeNewFolder.name());
        let (_, add_button) = spot_in_row(h, KeyAction::TreeNewFolder, |it| {
            matches!(it, KeySpot::Add(_))
        });
        click(h, add_button);
        h.key(BOUND_SHORTCUT);
        click_spot(h, KeySpot::Confirm, add_button);
        assert_eq!(shortcuts(h, KeyAction::TreeNewFolder), [BOUND_SHORTCUT]);
        for _ in 0..3 {
            h.key("Esc");
        }
        h.settle();
        assert!(!h.is_visible(&SCREEN));

        h.choose("a.txt");
        for shortcut in [BOUND_SHORTCUT, "Shift+F6"] {
            h.key(shortcut);
            h.settle();
            assert_eq!(h.focus(), NAME, "{shortcut}");
            h.key("Esc");
            assert_eq!(h.focus(), TREE, "{shortcut}");
        }
    });
}

/// Правый край списка: дальше него строка действия `action` на указатель не отвечает.
fn list_right(h: &mut Harness, action: KeyAction) -> f64 {
    let (_, at) = spot_in_row(h, action, |_| true);
    let is_in_list = |h: &mut Harness, x: &usize| {
        let at = Point { x: *x as f64, ..at };

        matches!(
            spot_under(h, at),
            Some(SettingsSpot::Spot(SettingsPart::Keys(_)))
        )
    };
    let right = (0..WIDTH as usize).rev().find(|x| is_in_list(h, x));

    right.expect("строка списка") as f64 + 1.0
}

/// В узком окне заголовок группы не вылезает за край списка.
#[test]
fn title_of_a_group_stays_in_the_list() {
    in_both_orders(FILES, |h| {
        h.resize(560.0, 700.0);
        open_keys_tab(h);
        h.type_in(KeyAction::CodeSignature.name());
        let rows = h.rows(&SCREEN);
        let is_context = |text: &str| text.starts_with("в редакторе") && text.ends_with('…');
        let title = rows.iter().find(|(_, text)| is_context(text));
        let title = title.unwrap_or_else(|| panic!("{rows:?}")).0;
        let list_right = list_right(h, KeyAction::CodeSignature);
        assert!(
            title.x + title.width <= list_right,
            "{title:?} {list_right}"
        );
    });
}

/// Нажатие в пустое место окошка записи его не закрывает: набранное ждёт согласия.
#[test]
fn press_in_an_empty_place_keeps_the_record() {
    in_both_orders(FILES, |h| {
        open_keys_tab(h);
        h.type_in(KeyAction::CodeSignature.name());
        let (_, add_button) = spot_in_row(h, KeyAction::CodeSignature, |it| {
            matches!(it, KeySpot::Add(_))
        });
        click(h, add_button);
        h.key("Ctrl+B");
        let taken_message = Phrase::ShortcutTakenBy([KeyAction::CodeDefinition].into()).to_string();
        let message_point = h.label(&SCREEN, &taken_message);
        click(h, message_point);
        assert!(is_drawn(h, &taken_message), "{:?}", screen_texts(h));
        // В ряду с набранным сочетанием справа от него пусто.
        let rows = h.rows(&SCREEN).into_iter();
        let above = rows.filter(|(rect, text)| text == "Ctrl+B" && rect.y < message_point.y);
        let chips = above.map(|(rect, _)| rect);
        let chip = (chips.max_by(|a, b| a.y.total_cmp(&b.y))).expect("набранное сочетание");
        let empty_place = Point {
            x: chip.x + chip.width + 60.0,
            y: chip.y + chip.height / 2.0,
        };
        click(h, empty_place);
        assert!(is_drawn(h, &taken_message), "{:?}", screen_texts(h));
    });
}
