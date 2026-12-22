//! Сценарии экрана настроек, работающие через ввод: открытие и закрытие, выбор раздела и строки,
//! запись значений, адрес GitLab, отчёт о подключениях, "Окружение", вкладка "Клавиши", паника
//! `SettingsScreen`.

use std::fs;

use pepe_lib::config::settings;
use pepe_ui::{
    draw::parts::{KeySpot, RowPart, SettingsPart, SettingsSpot},
    keys::KeyAction,
    text::{UiText, t},
};

use super::{
    appearance,
    harness::{HEIGHT, Harness, WIDTH, in_both_orders},
};
use crate::{
    config::view::{CurrentSettings, Keymap, WrapSetting},
    exec::{
        ComponentCall, ComponentId,
        input::{Button, DOUBLE_CLICK_TIME, HitSpot},
        view::{Point, PointerTarget},
    },
    settings_screen::view::{SCREEN, SettingsState},
};

fn selected_row(h: &Harness) -> Option<(usize, usize)> {
    h.see::<SettingsState>(&()).map(|it| it.selected)
}

fn settings_text(h: &Harness) -> String {
    fs::read_to_string(h.settings_file()).unwrap_or_default()
}

/// Точка, в которой экран настроек показывает `target`. Ищется указателем по сетке.
fn spot_point(h: &mut Harness, target: SettingsSpot) -> Point {
    for y in (2..HEIGHT as usize).step_by(4) {
        for x in (2..WIDTH as usize).step_by(4) {
            let point = Point {
                x: x as f64 + 0.5,
                y: y as f64 + 0.5,
            };
            h.exec.move_pointer(point);
            let hovered_spot = h
                .see::<PointerTarget>(&())
                .and_then(|pointer| pointer.hovered.clone());
            if hovered_spot.is_some_and(|(_, spot)| spot == HitSpot::Settings(target)) {
                return point;
            }
        }
    }

    panic!("{target:?} не нашлось")
}

fn click_spot(h: &mut Harness, target: SettingsSpot) {
    let point = spot_point(h, target);
    h.click_at(point, Button::Left);
    h.settle();
}

fn screen_spot(part: SettingsPart) -> SettingsSpot {
    SettingsSpot::Spot(part)
}

/// Ctrl+Comma открывает экран на первой строке раздела "Вид" и закрывает его. Закрывают его и Esc,
/// крестик, нажатие мимо экрана. Раздел выбирают нажатием.
#[test]
fn settings_open_and_close_every_way() {
    in_both_orders(&[("a.txt", "один\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.open("b.txt", false);
        h.key("Ctrl+Comma");
        assert_eq!(selected_row(h), Some((0, 1)));
        h.key("Ctrl+Comma");
        assert_eq!(selected_row(h), None);
        h.key("Ctrl+Comma");
        h.key("Esc");
        assert_eq!(selected_row(h), None);
        for part in [SettingsPart::Close, SettingsPart::Outside] {
            h.key("Ctrl+Comma");
            click_spot(h, screen_spot(part));
            assert_eq!(selected_row(h), None, "{part:?}");
        }
        h.key("Ctrl+Comma");
        click_spot(h, screen_spot(SettingsPart::Section(4)));
        assert_eq!(selected_row(h), Some((4, 1)));
        // Показ другой вкладки закрывает экран.
        h.key("Ctrl+Tab");
        assert_eq!(selected_row(h), None);
    });
}

/// Стрелки, Home и End выбирают строку, Tab - раздел. Правка текста под экраном отклонена.
#[test]
fn keys_pick_rows_sections_and_edits_are_refused() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        h.key("Down");
        assert_eq!(selected_row(h), Some((0, 3)));
        h.key("End");
        assert_eq!(selected_row(h), Some((0, 11)));
        h.key("Home");
        assert_eq!(selected_row(h), Some((0, 1)));
        h.key("Tab");
        assert_eq!(selected_row(h), Some((1, 0)));
        h.key("Shift+Tab");
        assert_eq!(selected_row(h), Some((0, 1)));
        h.key("Ctrl+A");
        let message = h.notice().map(|(text, _)| text.to_owned());
        assert_eq!(message.as_deref(), Some(t(UiText::EditInSettings)));
        h.key("X");
        assert_eq!(h.text("a.txt"), "один\n");
    });
}

/// Клавиша "вправо" на строке переноса меняет настройку сразу и пишет её в файл. Так же действует
/// нажатие "+" у размера кода.
#[test]
fn selected_value_is_stored_and_applied() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        let new_wrap = !h.see::<WrapSetting>(&()).copied().unwrap();
        h.key("End");
        h.key("Up");
        h.key("Up");
        assert_eq!(selected_row(h), Some((0, 9)));
        h.key("Right");
        h.work();
        assert_eq!(h.see::<WrapSetting>(&()).copied(), Some(new_wrap));
        assert_eq!(settings::parse(&settings_text(h)).0.wrap, new_wrap);
        let initial_size = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        click_spot(h, screen_spot(SettingsPart::Row(6, Some(RowPart::More))));
        h.work();
        let new_size = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        assert_eq!(new_size, initial_size + 1.0);
        assert_eq!(selected_row(h), Some((0, 6)));
    });
}

/// Набранный адрес GitLab записывается по Esc, при закрытии экрана и при смене проекта.
#[test]
fn typed_gitlab_is_stored_on_esc_close_and_project_change() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.key("Ctrl+Shift+Comma");
        h.work();
        assert_eq!(selected_row(h), Some((3, 1)));
        h.key("Right");
        h.type_in("git.one");
        h.key("Esc");
        h.work();
        assert_eq!(selected_row(h), Some((3, 1)), "Esc закрыл поле, а не экран");
        assert_eq!(saved_gitlab(h), "git.one");
        h.key("Right");
        h.key("Ctrl+A");
        h.type_in("git.two");
        h.key("Ctrl+Comma");
        h.work();
        assert_eq!(selected_row(h), None);
        assert_eq!(saved_gitlab(h), "git.two");
        h.key("Ctrl+Shift+Comma");
        h.key("Right");
        h.key("Ctrl+A");
        h.type_in("git.three");
        let other_root = h.path("other");
        fs::create_dir_all(&other_root).unwrap();
        h.exec.set_project(other_root);
        h.work();
        assert_eq!(selected_row(h), None);
        assert_eq!(saved_gitlab(h), "git.three");
    });
}

fn saved_gitlab(h: &Harness) -> String {
    settings::parse(&settings_text(h)).0.gitlab
}

/// Пока отчёт о подключениях готовится, показан его значок работы, а готовые строки видны в
/// разделе.
#[test]
fn connections_report_lights_its_sign() {
    in_both_orders(&[], |h| {
        h.exec.key(&super::harness::pressed("Ctrl+Shift+Comma"));
        let indicators = h.see::<crate::exec::view::WorkIndicators>(&()).unwrap();
        let indicators: Vec<_> = indicators.iter().map(|(indicator, _)| *indicator).collect();
        assert_eq!(indicators, [crate::exec::view::WorkIndicator::Connecting]);
        h.work();
        assert_eq!(h.indicator(), "");
        let is_shown = h
            .exec
            .drawn(&SCREEN)
            .flat_map(|it| it.texts())
            .any(|it| it.text == "git: есть");
        assert!(is_shown, "строк отчёта нет");
    });
}

/// Строки "Окружения" публикует `Requirements`, а выбор и прокрутка - у экрана. Enter на строке
/// программы копирует её.
#[test]
fn environment_rows_come_from_requirements() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        assert_eq!(selected_row(h).map(|(section, _)| section), Some(5));
        h.work();
        h.key("Down");
        let (_, row) = selected_row(h).unwrap();
        assert!(row > 1);
        h.key("Enter");
        h.work();
        assert!(h.copied().is_some());
    });
}

/// Во вкладке "Клавиши" записанное сочетание попадает в файл строкой `key.*`, а сброс всех
/// возвращает раскладку по умолчанию.
#[test]
fn recorded_stroke_is_stored_and_reset_all_brings_back_the_defaults() {
    in_both_orders(&[], |h| {
        let initial_shortcuts = h
            .see::<Keymap>(&())
            .unwrap()
            .shortcuts(KeyAction::EditDuplicate);
        h.key("Ctrl+Comma");
        h.key("Tab");
        h.type_in("Дублировать");
        h.key("Enter");
        h.key("Enter");
        h.key("Alt+Shift+D");
        h.key("Enter");
        h.work();
        let saved_text = settings_text(h);
        assert!(saved_text.contains("key.edit.duplicate"), "{saved_text}");
        let new_shortcuts = h
            .see::<Keymap>(&())
            .unwrap()
            .shortcuts(KeyAction::EditDuplicate);
        assert_ne!(new_shortcuts, initial_shortcuts);
        click_spot(h, screen_spot(SettingsPart::Keys(KeySpot::ResetAll)));
        assert_eq!(h.questions(), 0);
        h.key("Left");
        h.key("Enter");
        h.work();
        let restored_shortcuts = h
            .see::<Keymap>(&())
            .unwrap()
            .shortcuts(KeyAction::EditDuplicate);
        assert_eq!(restored_shortcuts, initial_shortcuts);
        assert!(!settings_text(h).contains("key.edit.duplicate"));
    });
}

/// `SettingsScreen` запаниковал: экран закрыт, значка отчёта больше нет.
#[test]
fn reset_after_panic_of_settings_screen_closes_the_screen() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Shift+Comma");
        h.panic_at(ComponentId::SettingsScreen, ComponentCall::Handle, 0);
        h.work();
        h.assert_panicked();
        assert_eq!(selected_row(h), None);
        assert_eq!(h.indicator(), "");
    });
}

/// Два значения меняют подряд, не дожидаясь записи: в настройках оба, в каком бы порядке ни пришли
/// ответы.
#[test]
fn two_values_in_a_row_are_both_saved() {
    in_both_orders(&[], |h| {
        let (new_wrap, new_inlays) = {
            let settings = &h.see::<CurrentSettings>(&()).unwrap().settings;
            (!settings.wrap, !settings.inlays)
        };
        h.key("Ctrl+Comma");
        h.key("End");
        h.key("Up");
        h.key("Up");
        h.exec.key(&super::harness::pressed("Right"));
        h.exec.key(&super::harness::pressed("Down"));
        h.exec.key(&super::harness::pressed("Right"));
        h.work();
        let settings = &h.see::<CurrentSettings>(&()).unwrap().settings;
        assert_eq!((settings.wrap, settings.inlays), (new_wrap, new_inlays));
    });
}

/// "Окружение" прокручивается так, чтобы выбранная строка внизу была видна.
#[test]
fn environment_column_follows_the_selected_row() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        h.work();
        h.key("End");
        let requirements = h
            .see::<crate::requirements::view::Environment>(&())
            .unwrap()
            .clone();
        let rows = crate::requirements::view::requirement_rows(requirements.as_deref());
        let (_, row) = selected_row(h).unwrap();
        let label = rows[row].label.clone();
        let texts = h.exec.drawn(&SCREEN).flat_map(|it| it.texts());
        let is_visible = texts
            .filter(|it| it.text == label)
            .any(|it| (0..HEIGHT as i32 - 30).contains(&it.top));
        assert!(is_visible, "строки {label:?} не видно");
    });
}

/// Нажатие на путь файла настроек открывает файл вкладкой и закрывает экран.
#[test]
fn file_link_opens_the_settings_tab_and_closes_the_screen() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        click_spot(h, screen_spot(SettingsPart::File));
        h.work();
        assert_eq!(selected_row(h), None);
        let shown_files = h.see::<crate::panes::view::ShownFiles>(&()).unwrap();
        assert_eq!(shown_files.active(), Some(&h.settings_file()));
    });
}

/// Вкладку под экраном закрыли: экран остаётся над соседней. Показ другой вкладки его закрывает.
#[test]
fn closing_the_tab_under_the_screen_keeps_it() {
    let files = [("a.txt", "а\n"), ("b.txt", "б\n"), ("c.txt", "в\n")];
    in_both_orders(&files, |h| {
        for (name, _) in files {
            h.open(name, false);
        }
        h.key("Ctrl+Comma");
        assert!(selected_row(h).is_some());
        let tabs_to_close = pepe_lib::editor::tabs::TabsToClose::This;
        h.exec
            .send(crate::panes::msg::PanesMsg::Close(tabs_to_close));
        h.settle();
        assert!(selected_row(h).is_some(), "экран над соседней");
        h.exec.send(crate::panes::msg::PanesMsg::Cycle(1));
        h.settle();
        assert_eq!(selected_row(h), None);
    });
}

/// Сочетания под экраном действуют на текст: меняют перенос строк, закрывают вкладку и копируют
/// строку.
#[test]
fn keys_under_the_screen_go_as_in_main() {
    in_both_orders(&[("a.txt", "один два\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        let was_wrapped = h.wrapped();
        h.key("Alt+Z");
        assert_eq!(h.wrapped(), !was_wrapped);
        h.key("Ctrl+W");
        h.key("Ctrl+F");
        assert_eq!(h.exec.rows().concat().len(), 1);
        assert_eq!(selected_row(h), Some((0, 1)));
        let initial_carets = h
            .see::<crate::texts::view::Caret>(&h.path("a.txt"))
            .unwrap()
            .carets
            .clone();
        h.key("Ctrl+Shift+C");
        let new_carets = h
            .see::<crate::texts::view::Caret>(&h.path("a.txt"))
            .unwrap()
            .carets
            .clone();
        // Ctrl+Shift+C копирует строку текста под экраном, курсор не двигается.
        assert_eq!(new_carets, initial_carets);
        assert!(h.copied().is_some());
    });
}

/// Поиск по нажатию оставляет в списке действия с нажатым сочетанием. Если назначить сочетание,
/// занятое другим действием, оно у того действия снимается, и об этом сказано в строке статуса.
#[test]
fn search_by_press_and_collision_take_the_stroke_away() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.key("Tab");
        click_spot(h, screen_spot(SettingsPart::Keys(KeySpot::ByPress)));
        h.key("Ctrl+B");
        let is_shown = |h: &Harness, name: &str| {
            let texts = h.exec.drawn(&SCREEN).flat_map(|it| it.texts());
            texts.into_iter().any(|it| it.text == name)
        };
        let definition_name = KeyAction::CodeDefinition.name();
        assert!(is_shown(h, definition_name));
        assert!(!is_shown(h, KeyAction::EditDuplicate.name()));
        h.key("Esc");
        h.type_in(KeyAction::CodeSignature.name());
        h.key("Enter");
        h.key("Right");
        h.key("Enter");
        h.key("Ctrl+B");
        h.key("Enter");
        h.work();
        let keymap = h.see::<Keymap>(&()).unwrap();
        assert!(keymap.shortcuts(KeyAction::CodeDefinition).is_empty());
        let notice = h
            .notice()
            .map(|(text, _)| text.to_owned())
            .unwrap_or_default();
        assert!(notice.contains(definition_name), "{notice}");
    });
}

/// Экран открыли из дерева: после закрытия фокус у редактора.
#[test]
fn screen_opened_from_the_tree_gives_the_keys_back_to_the_editor() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Alt+1");
        h.key("Ctrl+Comma");
        h.key("Esc");
        h.key("Z");
        assert_eq!(h.text("a.txt"), "Zодин\n");
    });
}

/// Экран тащат за шапку: он движется с каждым движением указателя, и кадр рисуется сразу. Его место
/// запоминается до следующего открытия, а двойное нажатие возвращает экран в середину окна.
#[test]
fn head_drag_draws_the_screen_under_the_pointer_at_once() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        h.resize(1400.0, 900.0);
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        let title_position = |h: &Harness| {
            let pieces = appearance::drawn(h, &SCREEN);
            let title_piece = pieces
                .iter()
                .find(|it| it.text().is_some())
                .expect("надпись");

            (title_piece.left, title_piece.top)
        };
        let screen_rect = pepe_ui::draw::parts::settings_area((1400, 900), 1.0);
        let head_point = |offset: f64| Point {
            x: screen_rect.left as f64 + 100.0 + offset,
            y: screen_rect.top as f64 + 10.0 + offset,
        };
        for _ in 0..6 {
            let initial_position = title_position(h);
            h.exec.move_pointer(head_point(0.0));
            h.exec.press(head_point(0.0), Button::Left);
            for offset in [3.0, 7.0, 20.0] {
                let frame_count = h.exec.frame_count();
                h.exec.move_pointer(head_point(offset));
                assert!(h.exec.frame_count() > frame_count, "кадр на движение");
                assert_eq!(
                    title_position(h),
                    (initial_position.0 + offset, initial_position.1 + offset)
                );
            }
            h.exec.release(head_point(20.0), Button::Left);
            h.exec.move_pointer(head_point(0.0));
            let moved_position = (initial_position.0 + 20.0, initial_position.1 + 20.0);
            assert_eq!(title_position(h), moved_position, "отпущено");
            h.key("Esc");
            h.key("Ctrl+Comma");
            assert_eq!(title_position(h), moved_position, "место помнится");
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.click_times(head_point(20.0), Button::Left, 2);
            assert_eq!(title_position(h), initial_position, "посреди окна");
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.key("Tab");
        }
    });
}

/// Ctrl+Tab закрывает экран, даже если вкладка одна и показать другую нельзя.
#[test]
fn ctrl_tab_closes_the_screen_even_with_one_tab() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        h.key("Ctrl+Tab");
        assert_eq!(selected_row(h), None);
    });
}
