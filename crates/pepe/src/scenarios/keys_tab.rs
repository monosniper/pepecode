//! Вкладка "Клавиши" экрана настроек сырым вводом: вердикты записи и её прерывание, "+" как
//! переключатель окошка записи, поиск по нажатию, сброс строки и снятие сочетания, клавиши поля
//! поиска, вставка в него.

use std::fs;

use pepe_lib::{
    config::settings,
    editor::input_field::Field,
    keymap::{
        Bindings,
        keys_page::{KeymapInfo, KeysPage},
    },
};
use pepe_ui::{
    draw::parts::{KeySpot, SettingsPart, SettingsSpot},
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::harness::{HEIGHT, Harness, WIDTH, in_both_orders};
use crate::{
    config::view::{CurrentSettings, Keymap},
    exec::{
        input::{Button, HitSpot},
        view::{Point, PointerTarget},
    },
    settings_screen::view::{SCREEN, SettingsState},
};

/// Два изменённых сочетания записи.
const KEYED: &str = "key.edit.duplicate = Alt+D\nkey.find.file = Ctrl+P\n";

const FILES: &[(&str, &str)] = &[("a.txt", "а\n")];

/// Высота поля поиска и отрезков вкладки: около неё переключатель и "Сбросить все".
const HEADER_POINT: Point = Point { x: 0.0, y: 110.0 };

/// Файл настроек `KEYED`, он же - действующие настройки.
fn keyed(h: &mut Harness) {
    let file = h.settings_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, KEYED).unwrap();
    h.configure(|now| {
        *now = settings::parse(KEYED).0;
        now.inlays = false;
    });
}

/// Показан текст, открыта вкладка "Клавиши".
fn keys_tab(h: &mut Harness) {
    h.open("a.txt", false);
    h.key("Ctrl+Comma");
    h.key("Tab");
    assert_eq!(section(h), Some(1));
}

fn section(h: &Harness) -> Option<usize> {
    h.see::<SettingsState>(&()).map(|it| it.selected.0)
}

fn shortcuts(h: &Harness, act: KeyAction) -> Vec<String> {
    let keymap = h.see::<Keymap>(&()).unwrap();

    keymap
        .shortcuts(act)
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn on_file(h: &Harness) -> String {
    fs::read_to_string(h.settings_file()).unwrap_or_default()
}

/// Надписи экрана: соседние куски одной строки слиты, с верхом.
fn words(h: &Harness) -> Vec<(String, i32, f32)> {
    let mut words: Vec<(String, i32, f32)> = Vec::new();
    for drawn in h.exec.drawn(&SCREEN) {
        let mut end = f32::MIN;
        for it in drawn.texts() {
            match words.last_mut() {
                Some((text, top, _)) if *top == it.top && (it.left - end).abs() < 1.0 => {
                    text.push_str(it.text);
                }
                _ => words.push((it.text.to_owned(), it.top, it.left)),
            }
            end = it.left + it.width;
        }
    }

    words
}

fn drawn(h: &Harness, text: &str) -> bool {
    words(h).iter().any(|(it, ..)| it == text)
}

/// Действия, чьи имена видны в списке: правее разделов, ниже поля и отрезков.
fn acts(h: &Harness) -> Vec<KeyAction> {
    let words = words(h);
    let words: Vec<&String> = (words.iter())
        .filter(|(_, top, left)| *left > 300.0 && *top > 140)
        .map(|(it, ..)| it)
        .collect();
    let shown = |act: &&KeyAction| words.iter().any(|it| *it == act.name());

    KeyAction::ALL.iter().filter(shown).copied().collect()
}

/// Место экрана под точкой.
fn under(h: &mut Harness, at: Point) -> Option<SettingsSpot> {
    h.exec.move_pointer(at);
    let over = h
        .see::<PointerTarget>(&())
        .and_then(|hovered| hovered.hovered.clone());

    match over {
        Some((_, HitSpot::Settings(spot))) => Some(spot),
        _ => None,
    }
}

/// Точка окна не дальше 120 точек по высоте от `near`, под которой место `wanted`.
fn found(h: &mut Harness, wanted: KeySpot, near: Point) -> Option<Point> {
    let wanted = SettingsSpot::Spot(SettingsPart::Keys(wanted));
    let rows = (near.y - 120.0).max(2.0) as usize..(near.y + 120.0).min(HEIGHT) as usize;
    for y in rows.step_by(5) {
        for x in (2..WIDTH as usize).step_by(5) {
            let at = Point {
                x: x as f64 + 0.5,
                y: y as f64 + 0.5,
            };
            if under(h, at) == Some(wanted) {
                return Some(at);
            }
        }
    }

    None
}

/// Место вкладки на строке действия `act`, какое отбирает `pick`, и его точка.
fn on_row(h: &mut Harness, act: KeyAction, pick: fn(KeySpot) -> bool) -> (KeySpot, Point) {
    let words = words(h);
    let (_, top, _) = words
        .iter()
        .find(|(it, ..)| it == act.name())
        .unwrap_or_else(|| panic!("строки {act:?} нет: {words:?}"));
    for dy in [4.0, 8.0, 12.0] {
        for x in (2..WIDTH as usize).step_by(2) {
            let at = Point {
                x: x as f64 + 0.5,
                y: f64::from(*top) + dy,
            };
            if let Some(SettingsSpot::Spot(SettingsPart::Keys(spot))) = under(h, at)
                && pick(spot)
            {
                return (spot, at);
            }
        }
    }

    panic!("места на строке {act:?} нет")
}

fn click(h: &mut Harness, at: Point) {
    h.click_at(at, Button::Left);
    h.settle();
}

fn click_spot(h: &mut Harness, wanted: KeySpot, near: Point) {
    let at = found(h, wanted, near).unwrap_or_else(|| panic!("{wanted:?} не нашлось"));
    click(h, at);
}

/// Столкновение: "Уже у ..." и "Заменить"; Esc останавливает запись, ещё Esc закрывает
/// окошко записи; своё же сочетание - "Уже назначено" без главной кнопки; потеря фокуса окна
/// прерывает запись; "+" закрывает открытое им окошко записи; "Подтвердить" пишет обе строки.
#[test]
fn collision_offers_replace_and_writes_both_lines() {
    in_both_orders(FILES, |h| {
        keyed(h);
        h.focus_window(true);
        keys_tab(h);
        h.type_in(KeyAction::CodeSignature.name());
        let (_, add) = on_row(h, KeyAction::CodeSignature, |it| {
            matches!(it, KeySpot::Add(_))
        });
        click(h, add);
        h.key("Ctrl+B");
        let taken = Phrase::ShortcutTakenBy(&KeyAction::CodeDefinition.name()).to_string();
        assert!(drawn(h, &taken), "{:?}", words(h));
        assert!(drawn(h, t(UiText::Replace)));
        h.key("Esc");
        assert!(!drawn(h, &taken), "запись не остановлена");
        let plus = found(h, KeySpot::PopupAdd, add).expect("поверхность закрыта");
        let open = |h: &mut Harness| {
            under(h, plus) == Some(SettingsSpot::Spot(SettingsPart::Keys(KeySpot::PopupAdd)))
        };
        h.key("Esc");
        assert!(!open(h), "поверхность осталась");
        assert_eq!(section(h), Some(1));
        click(h, add);
        h.key("Ctrl+P");
        assert!(drawn(h, t(UiText::AlreadySet)), "{:?}", words(h));
        assert!(!drawn(h, t(UiText::Replace)) && !drawn(h, t(UiText::Assign)));
        h.focus_window(false);
        h.settle();
        assert!(!drawn(h, t(UiText::AlreadySet)), "запись не прервана");
        assert!(open(h));
        h.focus_window(true);
        h.settle();
        click(h, add);
        assert!(!open(h), "\"+\" не закрыл поверхность");
        click(h, add);
        h.key("Ctrl+B");
        click_spot(h, KeySpot::Confirm, add);
        h.work();
        assert!(shortcuts(h, KeyAction::CodeDefinition).is_empty());
        assert_eq!(shortcuts(h, KeyAction::CodeSignature), ["Ctrl+P", "Ctrl+B"]);
        let stored = settings::parse(&on_file(h)).0.keymap;
        assert!(stored.shortcuts(KeyAction::CodeDefinition).is_empty());
        let stored: Vec<String> = (stored.shortcuts(KeyAction::CodeSignature).iter())
            .map(ToString::to_string)
            .collect();
        assert_eq!(stored, ["Ctrl+P", "Ctrl+B"]);
    });
}

/// Поиск по нажатию: пойманное нажатие не исполнено, список - действия последнего; повторный
/// щелчок и Esc выключают поиск, вкладка остаётся.
#[test]
fn search_by_press_finds_the_last_stroke_and_toggles_off() {
    in_both_orders(FILES, |h| {
        keyed(h);
        keys_tab(h);
        let tabs = h.tabs();
        let all = acts(h);
        assert!(all.len() > 1);
        click_spot(h, KeySpot::ByPress, HEADER_POINT);
        h.key("Ctrl+W");
        h.key("Alt+D");
        assert_eq!(acts(h), [KeyAction::EditDuplicate]);
        assert_eq!(h.tabs(), tabs, "Ctrl+W исполнено");
        click_spot(h, KeySpot::ByPress, HEADER_POINT);
        assert_eq!(acts(h), all, "поиск по нажатию не выключен");
        click_spot(h, KeySpot::ByPress, HEADER_POINT);
        h.key("Esc");
        h.key("Alt+D");
        assert_eq!(acts(h), all, "Esc не выключил поиск по нажатию");
        assert_eq!(section(h), Some(1));
        assert_eq!(h.tabs(), tabs);
    });
}

/// "Сбросить" у строки пишет сразу, без окошка; "Сбросить все" - после окошка; крестик второй
/// плашки сочетания снимает её сочетание.
#[test]
fn reset_of_a_line_and_the_chip_cross_are_stored_at_once() {
    in_both_orders(FILES, |h| {
        keyed(h);
        keys_tab(h);
        h.type_in(KeyAction::EditDuplicate.name());
        let (_, reset) = on_row(h, KeyAction::EditDuplicate, |it| {
            matches!(it, KeySpot::Reset(_))
        });
        click(h, reset);
        assert_eq!(h.title(), None, "окошко у сброса строки");
        let usual = Bindings::default();
        let usual = |act: KeyAction| -> Vec<String> {
            usual
                .shortcuts(act)
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            shortcuts(h, KeyAction::EditDuplicate),
            usual(KeyAction::EditDuplicate)
        );
        assert!(!on_file(h).contains("key.edit.duplicate"), "{}", on_file(h));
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
        assert!(!on_file(h).contains("key.find.file"), "{}", on_file(h));
        h.key("Ctrl+A");
        h.type_in(KeyAction::EditRedo.name());
        let (_, cross) = on_row(h, KeyAction::EditRedo, |it| {
            matches!(it, KeySpot::Remove(_, 1))
        });
        click(h, cross);
        assert_eq!(shortcuts(h, KeyAction::EditRedo), ["Ctrl+Shift+Z"]);
        assert!(on_file(h).contains("key.edit.redo"), "{}", on_file(h));
    });
}

/// На вкладке "Клавиши": Tab и Shift+Tab - разделы, стрелка вниз - следующая строка (её и
/// получает записанное сочетание), Ctrl+, закрывает экран.
#[test]
fn tab_switches_sections_and_down_picks_the_next_line() {
    in_both_orders(FILES, |h| {
        keyed(h);
        keys_tab(h);
        h.key("Tab");
        assert_eq!(section(h), Some(2));
        h.key("Shift+Tab");
        assert_eq!(section(h), Some(1));
        let keymap = h.see::<Keymap>(&()).unwrap().clone();
        let problems = h
            .see::<CurrentSettings>(&())
            .unwrap()
            .settings
            .key_problems
            .clone();
        let facts = KeymapInfo {
            keymap: &keymap,
            problems: &problems,
        };
        let lines = KeysPage::<Field>::default().lines(facts);
        let order: Vec<KeyAction> = lines.iter().filter_map(|it| it.act()).collect();
        h.key("Down");
        h.key("Enter");
        h.key("Enter");
        h.key("Alt+Shift+D");
        h.key("Enter");
        h.work();
        assert!(shortcuts(h, order[1]).contains(&"Alt+Shift+D".to_owned()));
        assert!(!shortcuts(h, order[0]).contains(&"Alt+Shift+D".to_owned()));
        assert_eq!(section(h), Some(1));
        h.key("Ctrl+Comma");
        assert_eq!(section(h), None);
    });
}

/// Поле поиска вкладки берёт буквы, Ctrl+A и Backspace; Alt+1 - не его: вкладка та же, поле
/// пусто, буквы - по-прежнему в поле.
#[test]
fn search_field_takes_its_keys_and_alt_1_keeps_the_tab() {
    in_both_orders(FILES, |h| {
        keyed(h);
        keys_tab(h);
        let all = acts(h);
        h.key("A");
        assert!(drawn(h, "A"), "{:?}", words(h));
        assert_ne!(acts(h), all);
        h.key("Ctrl+A");
        h.key("Backspace");
        assert!(!drawn(h, "A"));
        assert_eq!(acts(h), all);
        h.key("Alt+1");
        assert_eq!(section(h), Some(1));
        assert_eq!(acts(h), all);
        assert_eq!(h.text("a.txt"), "а\n");
        h.key("B");
        assert!(drawn(h, "B"), "{:?}", words(h));
    });
}

/// Ctrl+V на вкладке: текст буфера - в поле поиска, список по нему.
#[test]
fn paste_goes_into_the_search_field() {
    in_both_orders(FILES, |h| {
        keyed(h);
        h.copy_from_outside("дубл");
        keys_tab(h);
        h.key("Ctrl+V");
        h.work();
        assert!(drawn(h, "дубл"), "{:?}", words(h));
        let shown = acts(h);
        assert!(shown.contains(&KeyAction::EditDuplicate), "{shown:?}");
        assert!(!shown.contains(&KeyAction::CodeDefinition), "{shown:?}");
        assert_eq!(h.text("a.txt"), "а\n");
    });
}
