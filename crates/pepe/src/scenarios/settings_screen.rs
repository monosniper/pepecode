//! Экран настроек и вкладка "Клавиши" сырым вводом: открытие и закрытие, разделы,
//! строки, запись значений, поле узла GitLab, отчёт о подключениях, "Окружение", правка под
//! экраном, запись сочетания, сброс всех, паника `SettingsScreen`.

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
        input::{Button, HitSpot},
        view::{Point, PointerTarget},
    },
    settings_screen::view::{SCREEN, SettingsState},
};

fn screen(h: &Harness) -> Option<(usize, usize)> {
    h.see::<SettingsState>(&()).map(|it| it.selected)
}

fn on_file(h: &Harness) -> String {
    fs::read_to_string(h.settings_file()).unwrap_or_default()
}

/// Точка окна, под которой место экрана `wanted`: ищется указателем по сетке.
fn find(h: &mut Harness, wanted: SettingsSpot) -> Point {
    for y in (2..HEIGHT as usize).step_by(4) {
        for x in (2..WIDTH as usize).step_by(4) {
            let at = Point {
                x: x as f64 + 0.5,
                y: y as f64 + 0.5,
            };
            h.exec.move_pointer(at);
            let over = h
                .see::<PointerTarget>(&())
                .and_then(|hovered| hovered.hovered.clone());
            if over.is_some_and(|(_, spot)| spot == HitSpot::Settings(wanted)) {
                return at;
            }
        }
    }

    panic!("{wanted:?} не нашлось")
}

fn click(h: &mut Harness, wanted: SettingsSpot) {
    let at = find(h, wanted);
    h.click_at(at, Button::Left);
    h.settle();
}

fn spot(spot: SettingsPart) -> SettingsSpot {
    SettingsSpot::Spot(spot)
}

/// Ctrl+, открывает на первой выбираемой строке "Вида" и закрывает; Esc, крестик и нажатие мимо
/// экрана закрывают; раздел - нажатием.
#[test]
fn settings_open_and_close_every_way() {
    in_both_orders(&[("a.txt", "один\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.open("b.txt", false);
        h.key("Ctrl+Comma");
        assert_eq!(screen(h), Some((0, 1)));
        h.key("Ctrl+Comma");
        assert_eq!(screen(h), None);
        h.key("Ctrl+Comma");
        h.key("Esc");
        assert_eq!(screen(h), None);
        for way in [SettingsPart::Close, SettingsPart::Outside] {
            h.key("Ctrl+Comma");
            click(h, spot(way));
            assert_eq!(screen(h), None, "{way:?}");
        }
        h.key("Ctrl+Comma");
        click(h, spot(SettingsPart::Section(4)));
        assert_eq!(screen(h), Some((4, 1)));
        // Показ другой вкладки закрывает экран.
        h.key("Ctrl+Tab");
        assert_eq!(screen(h), None);
    });
}

/// Стрелки, страницы и края - строки, Tab - разделы; правка текста под экраном отклонена.
#[test]
fn keys_pick_rows_sections_and_edits_are_refused() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        h.key("Down");
        assert_eq!(screen(h), Some((0, 3)));
        h.key("End");
        assert_eq!(screen(h), Some((0, 11)));
        h.key("Home");
        assert_eq!(screen(h), Some((0, 1)));
        h.key("Tab");
        assert_eq!(screen(h), Some((1, 0)));
        h.key("Shift+Tab");
        assert_eq!(screen(h), Some((0, 1)));
        h.key("Ctrl+A");
        let refused = h.notice().map(|(text, _)| text.to_owned());
        assert_eq!(refused.as_deref(), Some(t(UiText::EditInSettings)));
        h.key("X");
        assert_eq!(h.text("a.txt"), "один\n");
    });
}

/// Вправо на строке переноса - значение в файл и сразу в настройки; нажатие "+" размера кода.
#[test]
fn selected_value_is_stored_and_applied() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        let wrap = !h.see::<WrapSetting>(&()).copied().unwrap();
        h.key("End");
        h.key("Up");
        h.key("Up");
        assert_eq!(screen(h), Some((0, 9)));
        h.key("Right");
        h.work();
        assert_eq!(h.see::<WrapSetting>(&()).copied(), Some(wrap));
        assert_eq!(settings::parse(&on_file(h)).0.wrap, wrap);
        let size = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        click(h, spot(SettingsPart::Row(6, Some(RowPart::More))));
        h.work();
        let now = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        assert_eq!(now, size + 1.0);
        assert_eq!(screen(h), Some((0, 6)));
    });
}

/// Поле узла GitLab: набранное пишется при Esc, при закрытии экрана и при смене проекта.
#[test]
fn typed_gitlab_is_stored_on_esc_close_and_project_change() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.key("Ctrl+Shift+Comma");
        h.work();
        assert_eq!(screen(h), Some((3, 1)));
        h.key("Right");
        h.type_in("git.one");
        h.key("Esc");
        h.work();
        assert_eq!(screen(h), Some((3, 1)), "Esc закрыл поле, а не экран");
        assert_eq!(gitlab(h), "git.one");
        h.key("Right");
        h.key("Ctrl+A");
        h.type_in("git.two");
        h.key("Ctrl+Comma");
        h.work();
        assert_eq!(screen(h), None);
        assert_eq!(gitlab(h), "git.two");
        h.key("Ctrl+Shift+Comma");
        h.key("Right");
        h.key("Ctrl+A");
        h.type_in("git.three");
        let other = h.path("other");
        fs::create_dir_all(&other).unwrap();
        h.exec.set_project(other);
        h.work();
        assert_eq!(screen(h), None);
        assert_eq!(gitlab(h), "git.three");
    });
}

fn gitlab(h: &Harness) -> String {
    settings::parse(&on_file(h)).0.gitlab
}

/// Отчёт о подключениях: значок работы показан, пока он идёт; строки - в разделе, значок исчез.
#[test]
fn connections_report_lights_its_sign() {
    in_both_orders(&[], |h| {
        h.exec.key(&super::harness::pressed("Ctrl+Shift+Comma"));
        let indicators = h.see::<crate::exec::view::WorkIndicators>(&()).unwrap();
        let indicators: Vec<_> = indicators.iter().map(|(indicator, _)| *indicator).collect();
        assert_eq!(indicators, [crate::exec::view::WorkIndicator::Connecting]);
        h.work();
        assert_eq!(h.indicator(), "");
        let drawn = h
            .exec
            .drawn(&SCREEN)
            .flat_map(|it| it.texts())
            .any(|it| it.text == "git: есть");
        assert!(drawn, "строк отчёта нет");
    });
}

/// "Окружение": строки - у `Requirements`, выбор и колонка - у экрана; строка нужного копирует.
#[test]
fn environment_rows_come_from_requirements() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        assert_eq!(screen(h).map(|(section, _)| section), Some(5));
        h.work();
        h.key("Down");
        let (_, row) = screen(h).unwrap();
        assert!(row > 1);
        h.key("Enter");
        h.work();
        assert!(h.copied().is_some());
    });
}

/// Вкладка "Клавиши": поиск, запись сочетания, назначение пишет строку `key.*`; сброс всех
/// возвращает прежнюю раскладку.
#[test]
fn recorded_stroke_is_stored_and_reset_all_brings_back_the_defaults() {
    in_both_orders(&[], |h| {
        let before = h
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
        let text = on_file(h);
        assert!(text.contains("key.edit.duplicate"), "{text}");
        let now = h
            .see::<Keymap>(&())
            .unwrap()
            .shortcuts(KeyAction::EditDuplicate);
        assert_ne!(now, before);
        click(h, spot(SettingsPart::Keys(KeySpot::ResetAll)));
        assert_eq!(h.questions(), 0);
        h.key("Left");
        h.key("Enter");
        h.work();
        let now = h
            .see::<Keymap>(&())
            .unwrap()
            .shortcuts(KeyAction::EditDuplicate);
        assert_eq!(now, before);
        assert!(!on_file(h).contains("key.edit.duplicate"));
    });
}

/// `SettingsScreen` запаниковал: экран закрыт, значок работы отчёта исчез.
#[test]
fn reset_after_panic_of_settings_screen_closes_the_screen() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Shift+Comma");
        h.panic_at(ComponentId::SettingsScreen, ComponentCall::Handle, 0);
        h.work();
        h.assert_panicked();
        assert_eq!(screen(h), None);
        assert_eq!(h.indicator(), "");
    });
}

/// Два значения подряд без ожидания записи: в настройках оба, в каком бы порядке ни пришли
/// ответы записей.
#[test]
fn two_values_in_a_row_are_both_saved() {
    in_both_orders(&[], |h| {
        let (wrap, inlays) = {
            let now = &h.see::<CurrentSettings>(&()).unwrap().settings;
            (!now.wrap, !now.inlays)
        };
        h.key("Ctrl+Comma");
        h.key("End");
        h.key("Up");
        h.key("Up");
        h.exec.key(&super::harness::pressed("Right"));
        h.exec.key(&super::harness::pressed("Down"));
        h.exec.key(&super::harness::pressed("Right"));
        h.work();
        let now = &h.see::<CurrentSettings>(&()).unwrap().settings;
        assert_eq!((now.wrap, now.inlays), (wrap, inlays));
    });
}

/// "Окружение": выбранная строка внизу видна - колонка сдвинута к ней.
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
        let (_, row) = screen(h).unwrap();
        let label = rows[row].label.clone();
        let drawn = h.exec.drawn(&SCREEN).flat_map(|it| it.texts());
        let seen = drawn
            .filter(|it| it.text == label)
            .any(|it| (0..HEIGHT as i32 - 30).contains(&it.top));
        assert!(seen, "строки {label:?} не видно");
    });
}

/// Путь файла настроек: вкладка файла, экран закрыт.
#[test]
fn file_link_opens_the_settings_tab_and_closes_the_screen() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        click(h, spot(SettingsPart::File));
        h.work();
        assert_eq!(screen(h), None);
        let shown = h.see::<crate::panes::view::ShownFiles>(&()).unwrap();
        assert_eq!(shown.active(), Some(&h.settings_file()));
    });
}

/// Вкладка под экраном закрылась - экран остаётся над соседней; показ другой вкладки закрывает
/// его.
#[test]
fn closing_the_tab_under_the_screen_keeps_it() {
    let files = [("a.txt", "а\n"), ("b.txt", "б\n"), ("c.txt", "в\n")];
    in_both_orders(&files, |h| {
        for (name, _) in files {
            h.open(name, false);
        }
        h.key("Ctrl+Comma");
        assert!(screen(h).is_some());
        let close = pepe_lib::editor::tabs::TabsToClose::This;
        h.exec.send(crate::panes::msg::PanesMsg::Close(close));
        h.settle();
        assert!(screen(h).is_some(), "экран над соседней");
        h.exec.send(crate::panes::msg::PanesMsg::Cycle(1));
        h.settle();
        assert_eq!(screen(h), None);
    });
}

/// Под экраном: перенос строк доходит до текста, закрытие вкладки - молча, копия с Shift - копия.
#[test]
fn keys_under_the_screen_go_as_in_main() {
    in_both_orders(&[("a.txt", "один два\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        let wrapped = h.wrapped();
        h.key("Alt+Z");
        assert_eq!(h.wrapped(), !wrapped);
        h.key("Ctrl+W");
        h.key("Ctrl+F");
        assert_eq!(h.exec.rows().concat().len(), 1);
        assert_eq!(screen(h), Some((0, 1)));
        let carets = h
            .see::<crate::texts::view::Caret>(&h.path("a.txt"))
            .unwrap()
            .carets
            .clone();
        h.key("Ctrl+Shift+C");
        let now = h
            .see::<crate::texts::view::Caret>(&h.path("a.txt"))
            .unwrap()
            .carets
            .clone();
        // Ctrl+Shift+C - копия строки текста под экраном, курсор стоит.
        assert_eq!(now, carets);
        assert!(h.copied().is_some());
    });
}

/// Поиск по нажатию оставляет действия нажатого сочетания; занятое другим действием сочетание
/// снимается с него при назначении, итог - в строке статуса.
#[test]
fn search_by_press_and_collision_take_the_stroke_away() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.key("Tab");
        click(h, spot(SettingsPart::Keys(KeySpot::ByPress)));
        h.key("Ctrl+B");
        let drawn = |h: &Harness, name: &str| {
            let texts = h.exec.drawn(&SCREEN).flat_map(|it| it.texts());
            texts.into_iter().any(|it| it.text == name)
        };
        let definition = KeyAction::CodeDefinition.name();
        assert!(drawn(h, definition));
        assert!(!drawn(h, KeyAction::EditDuplicate.name()));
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
        assert!(notice.contains(definition), "{notice}");
    });
}

/// Экран, открытый из дерева, возвращает фокус редактору.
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

/// За шапку экран движется с каждым движением указателя: кадр сразу, а не к чужому сроку; место
/// помнится между открытиями, двойное нажатие возвращает экран посреди окна.
#[test]
fn head_drag_draws_the_screen_under_the_pointer_at_once() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        h.resize(1400.0, 900.0);
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        let title = |h: &Harness| {
            let drawn = appearance::drawn(h, &SCREEN);
            let title = drawn
                .iter()
                .find(|it| it.text().is_some())
                .expect("надпись");

            (title.left, title.top)
        };
        let area = pepe_ui::draw::parts::settings_area((1400, 900), 1.0);
        let head = |by: f64| Point {
            x: area.left as f64 + 100.0 + by,
            y: area.top as f64 + 10.0 + by,
        };
        for _ in 0..6 {
            let middle = title(h);
            h.exec.move_pointer(head(0.0));
            h.exec.press(head(0.0), Button::Left);
            for by in [3.0, 7.0, 20.0] {
                let frames = h.exec.frame_count();
                h.exec.move_pointer(head(by));
                assert!(h.exec.frame_count() > frames, "кадр на движение");
                assert_eq!(title(h), (middle.0 + by, middle.1 + by));
            }
            h.exec.release(head(20.0), Button::Left);
            h.exec.move_pointer(head(0.0));
            let moved = (middle.0 + 20.0, middle.1 + 20.0);
            assert_eq!(title(h), moved, "отпущено");
            h.key("Esc");
            h.key("Ctrl+Comma");
            assert_eq!(title(h), moved, "место помнится");
            h.advance_and_wake(std::time::Duration::from_secs(1));
            h.click_times(head(20.0), Button::Left, 2);
            assert_eq!(title(h), middle, "посреди окна");
            h.advance_and_wake(std::time::Duration::from_secs(1));
            h.key("Tab");
        }
    });
}

/// Ctrl+Tab при одной вкладке: показывать нечего, а экран закрыт.
#[test]
fn ctrl_tab_closes_the_screen_even_with_one_tab() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        h.key("Ctrl+Tab");
        assert_eq!(screen(h), None);
    });
}
