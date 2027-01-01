//! Сценарии экрана настроек, работающие через ввод: открытие и закрытие, выбор раздела и строки,
//! запись значений, карточки GitLab и GitHub раздела "Подключения", "Окружение", вкладка "Клавиши", паника
//! `SettingsScreen`.

use std::{fs, time::Duration};

use pepe_lib::{config::settings, infra::failure::Failure};
use pepe_ui::{
    draw::{
        Item, PixelRect,
        parts::{KeySpot, RowPart, SETTINGS_MIN_SIZE, SettingsPart, SettingsSpot, settings_area},
    },
    keys::{KeyAction, KeyName, Mods, Shortcut},
    text::{self, LanguageChoice, Phrase, UiLanguage, UiText, Wording, t, text_in},
};

use super::{
    appearance, formatting,
    harness::{ClipboardFailure, HEIGHT, Harness, WIDTH, in_both_orders},
};
use crate::{
    config::view::{CurrentSettings, Keymap, WrapSetting},
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, DOUBLE_CLICK_TIME, HitSpot, ResizeDirection},
        view::{Point, PointerTarget},
    },
    settings_screen::{
        msg::{PasteField, SettingsScreenMsg},
        view::{SCREEN, SettingsState},
    },
    system::ClipboardText,
    system::{GhLogin, GithubStatus, InstallResult, Installable},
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
        assert_eq!(selected_row(h), Some((0, 16)));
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
        (0..3).for_each(|_| h.key("Up"));
        assert_eq!(selected_row(h), Some((0, 13)));
        h.key("Right");
        h.work();
        assert_eq!(h.see::<WrapSetting>(&()).copied(), Some(new_wrap));
        assert_eq!(settings::parse(&settings_text(h)).0.wrap, new_wrap);
        let initial_size = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        // Строка размера выше края: выбор клавишами её показывает.
        while selected_row(h) != Some((0, 8)) {
            h.key("Up");
        }
        click_spot(h, screen_spot(SettingsPart::Row(8, Some(RowPart::More))));
        h.work();
        let new_size = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        assert_eq!(new_size, initial_size + 1.0);
        assert_eq!(selected_row(h), Some((0, 8)));
    });
}

/// Набранный адрес GitLab записывается по Esc, при закрытии экрана и при смене проекта.
#[test]
fn typed_gitlab_is_stored_on_esc_close_and_project_change() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.key("Ctrl+Shift+Comma");
        h.work();
        assert_eq!(selected_row(h), Some((3, 1)));
        h.key("Enter");
        h.type_in("git.one");
        h.key("Esc");
        h.work();
        assert_eq!(selected_row(h), Some((3, 1)), "Esc закрыл поле, а не экран");
        assert_eq!(saved_gitlab(h), "git.one");
        h.key("Enter");
        h.key("Ctrl+A");
        h.type_in("git.two");
        h.key("Ctrl+Comma");
        h.work();
        assert_eq!(selected_row(h), None);
        assert_eq!(saved_gitlab(h), "git.two");
        h.key("Ctrl+Shift+Comma");
        h.settle();
        assert_eq!(
            selected_row(h),
            Some((3, 0)),
            "с узлом первая - кнопка проверки"
        );
        h.key("Down");
        h.key("Enter");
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

/// Поверх экрана действуют сочетания окна с Ctrl. Второе сочетание того же действия, без Ctrl, экран
/// оставляет себе.
#[test]
fn only_ctrl_strokes_of_the_window_act_over_the_screen() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        let shortcuts = [Mods::CTRL.with(Mods::ALT), Mods::ALT]
            .map(|mods| Shortcut::new(mods, KeyName::Letter(b'K')));
        h.configure(|settings| {
            (settings.keymap)
                .set(KeyAction::FindFile, shortcuts.to_vec())
                .unwrap()
        });
        h.key("Ctrl+Comma");
        h.key("Alt+K");
        assert!(h.prompt().is_none());
        assert_eq!(selected_row(h), Some((0, 1)));
        h.key("Ctrl+Alt+K");
        assert!(h.prompt().is_some());
    });
}

/// Строки "Окружения" публикует `Requirements`, а выбор и прокрутка - у экрана. Enter на строке
/// программы копирует её.
#[test]
fn environment_rows_come_from_requirements() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        h.key("Shift+Tab");
        assert_eq!(selected_row(h).map(|(section, _)| section), Some(5));
        h.work();
        h.key("Down");
        let (_, row) = selected_row(h).unwrap();
        assert!(row > 1);
        h.key("Enter");
        h.work();
        assert!(h.copied_text().is_some());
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
        assert_eq!(h.shown_work(), None);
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
        (0..3).for_each(|_| h.key("Up"));
        h.exec.key(&super::harness::pressed("Right"));
        h.exec.key(&super::harness::pressed("Down"));
        h.exec.key(&super::harness::pressed("Right"));
        h.work();
        let settings = &h.see::<CurrentSettings>(&()).unwrap().settings;
        assert_eq!((settings.wrap, settings.inlays), (new_wrap, new_inlays));
    });
}

/// Последняя строка раздела - отметки невидимых символов.
#[test]
fn marks_of_invisible_signs_are_switched_on_the_screen() {
    in_both_orders(&[], |h| {
        let is_on = |h: &Harness| h.see::<CurrentSettings>(&()).unwrap().settings.invisibles;
        assert!(is_on(h));
        h.key("Ctrl+Comma");
        h.key("End");
        for expected in [false, true] {
            h.key("Right");
            h.work();
            assert_eq!(is_on(h), expected);
            let saved_text = std::fs::read_to_string(h.settings_file()).unwrap();
            let value = if expected { "on" } else { "off" };
            assert!(
                saved_text.contains(&format!("invisible_characters = {value}")),
                "{saved_text}"
            );
        }
    });
}

/// "Окружение" прокручивается так, чтобы выбранная строка внизу была видна.
#[test]
fn environment_column_follows_the_selected_row() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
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
        let was_wrapped = h.is_wrapped();
        h.key("Alt+Z");
        assert_eq!(h.is_wrapped(), !was_wrapped);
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
        assert!(h.copied_text().is_some());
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
            let pieces = appearance::drawn_pieces(h, &SCREEN);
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

/// Размер главного окна в сценариях о размере экрана.
const WINDOW: (usize, usize) = (1400, 900);

/// Открывает настройки в окне `WINDOW`; возвращает место экрана.
fn open_settings(h: &mut Harness) -> PixelRect {
    h.resize(WINDOW.0 as f64, WINDOW.1 as f64);
    h.open("a.txt", false);
    h.key("Ctrl+Comma");

    settings_area(WINDOW, 1.0)
}

/// Левый, верхний, правый и нижний край нарисованного экрана настроек.
fn drawn_edges(h: &Harness) -> [i32; 4] {
    let draw_list = h.exec.drawn(&SCREEN).next().unwrap();
    let shadow = draw_list.items().iter().find_map(|item| match *item {
        Item::Shadow {
            edges, top, height, ..
        } => Some([edges.0 as i32, top, edges.1 as i32, top + height as i32]),
        _ => None,
    });

    shadow.expect("тень экрана")
}

/// Точка на краю или в углу `direction` экрана с краями `edges`.
fn edge_point([left, top, right, bottom]: [i32; 4], direction: ResizeDirection) -> Point {
    use ResizeDirection::*;
    let x = match direction {
        West | NorthWest | SouthWest => left + 2,
        East | NorthEast | SouthEast => right - 2,
        North | South => (left + right) / 2,
    };
    let y = match direction {
        North | NorthEast | NorthWest => top + 2,
        South | SouthEast | SouthWest => bottom - 2,
        East | West => (top + bottom) / 2,
    };

    Point {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn shifted_point(point: Point, (x, y): (f64, f64)) -> Point {
    Point {
        x: point.x + x,
        y: point.y + y,
    }
}

/// Тянет левой кнопкой от `start` на каждое из `distances` по очереди и отпускает.
fn pull(h: &mut Harness, start: Point, distances: &[(f64, f64)]) {
    h.exec.move_pointer(start);
    h.exec.press(start, Button::Left);
    for &distance in distances {
        let frame_count = h.exec.frame_count();
        h.exec.move_pointer(shifted_point(start, distance));
        assert!(h.exec.frame_count() > frame_count, "кадр на движение");
    }
    let end = distances
        .last()
        .map_or(start, |&it| shifted_point(start, it));
    h.exec.release(end, Button::Left);
    h.advance_and_wake(DOUBLE_CLICK_TIME);
}

const EDGES: [ResizeDirection; 8] = {
    use ResizeDirection::*;

    [
        West, East, North, South, NorthWest, NorthEast, SouthWest, SouthEast,
    ]
};

/// Какие края - левый, верхний, правый, нижний - едут за указателем, который тянет `direction`.
fn pulled_edges(direction: ResizeDirection) -> [i32; 4] {
    use ResizeDirection::*;
    let is_pulled = |sides: [ResizeDirection; 3]| i32::from(sides.contains(&direction));

    [
        is_pulled([West, NorthWest, SouthWest]),
        is_pulled([North, NorthWest, NorthEast]),
        is_pulled([East, NorthEast, SouthEast]),
        is_pulled([South, SouthWest, SouthEast]),
    ]
}

/// Экран тянут за каждый край и угол: за указателем едут только они, размер помнится до следующего
/// открытия, а двойное нажатие по шапке возвращает и место, и размер.
#[test]
fn every_edge_and_corner_resizes_the_screen() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        open_settings(h);
        let home = drawn_edges(h);
        for direction in EDGES {
            let start = edge_point(home, direction);
            h.exec.move_pointer(start);
            assert_eq!(h.exec.cursor_icon(), CursorIcon::from(direction));
            let [left, top, right, bottom] = pulled_edges(direction);
            let expected = [
                home[0] + 30 * left,
                home[1] + 20 * top,
                home[2] + 30 * right,
                home[3] + 20 * bottom,
            ];
            pull(h, start, &[(10.0, 5.0), (60.0, -20.0), (30.0, 20.0)]);
            assert_eq!(drawn_edges(h), expected, "{direction:?}");
            h.key("Esc");
            h.key("Ctrl+Comma");
            assert_eq!(drawn_edges(h), expected, "размер помнится");
            // Отпущенный край за указателем не едет.
            h.exec.move_pointer(shifted_point(start, (-40.0, -40.0)));
            assert_eq!(drawn_edges(h), expected);
            let head = Point {
                x: f64::from(expected[0] + 100),
                y: f64::from(expected[1] + 10),
            };
            h.click_times(head, Button::Left, 2);
            assert_eq!(drawn_edges(h), home, "двойное нажатие");
            h.advance_and_wake(DOUBLE_CLICK_TIME);
        }
    });
}

#[test]
fn size_of_the_screen_has_limits() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        open_settings(h);
        let home = drawn_edges(h);
        let (min_width, min_height) = (SETTINGS_MIN_SIZE.0 as i32, SETTINGS_MIN_SIZE.1 as i32);
        let (width, height) = (WINDOW.0 as i32, WINDOW.1 as i32);
        let [left, top, right, bottom] = home;
        // К середине окна - до наименьшего размера, наружу - до края главного окна.
        for (direction, distance, expected) in [
            (
                ResizeDirection::SouthEast,
                (-5000.0, -5000.0),
                [left, top, left + min_width, top + min_height],
            ),
            (
                ResizeDirection::NorthWest,
                (5000.0, 5000.0),
                [right - min_width, bottom - min_height, right, bottom],
            ),
            (
                ResizeDirection::SouthEast,
                (5000.0, 5000.0),
                [left, top, width, height],
            ),
            (
                ResizeDirection::NorthWest,
                (-5000.0, -5000.0),
                [0, 0, right, bottom],
            ),
        ] {
            pull(h, edge_point(home, direction), &[distance]);
            assert_eq!(drawn_edges(h), expected, "{direction:?} {distance:?}");
            let head = Point {
                x: f64::from(expected[0] + 100),
                y: f64::from(expected[1] + 10),
            };
            h.click_times(head, Button::Left, 2);
            h.advance_and_wake(DOUBLE_CLICK_TIME);
        }
        // Растянутый экран не выходит и за уменьшенное главное окно.
        pull(
            h,
            edge_point(home, ResizeDirection::SouthEast),
            &[(5000.0, 5000.0)],
        );
        h.resize(700.0, 500.0);
        let [left, top, right, bottom] = drawn_edges(h);
        assert!(left >= 0 && top >= 0, "{left} {top}");
        assert_eq!((right, bottom), (700, 500));
    });
}

/// Длинная колонка прокручивается в уменьшенном экране, а в увеличенном не оставляет пустоты под
/// последней строкой: колесо сразу двигает её обратно.
#[test]
fn column_fits_the_size_of_the_screen() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        open_settings(h);
        h.key("Tab");
        let home = drawn_edges(h);
        let corner = edge_point(home, ResizeDirection::SouthEast);
        pull(h, corner, &[(-400.0, -300.0)]);
        let small = drawn_edges(h);
        let middle = Point {
            x: f64::from(small[2] - 100),
            y: f64::from(small[3] - 60),
        };
        // Верх самой нижней надписи списка: он правее колонки разделов.
        let last_text = |h: &Harness| {
            let pieces = appearance::drawn_pieces(h, &SCREEN);
            let column_left = f64::from(home[0]) + 260.0;

            (pieces.iter())
                .filter(|piece| piece.text().is_some() && piece.left > column_left)
                .map(|piece| piece.top as i32)
                .max()
                .unwrap()
        };
        h.exec.move_pointer(middle);
        for _ in 0..200 {
            h.wheel(middle, 5.0);
        }
        h.advance_and_wake(Duration::from_secs(2));
        let bottom_gap = small[3] - last_text(h);
        assert!(bottom_gap > 0, "список долистан до конца");
        pull(
            h,
            edge_point(small, ResizeDirection::SouthEast),
            &[(400.0, 300.0)],
        );
        assert_eq!(drawn_edges(h), home);
        let large_gap = home[3] - last_text(h);
        assert_eq!(large_gap, bottom_gap, "под последней строкой пусто");
        let list_texts = |h: &Harness| -> Vec<(String, i32)> {
            let pieces = appearance::drawn_pieces(h, &SCREEN);
            let column_left = f64::from(home[0]) + 260.0;

            (pieces.iter())
                .filter(|piece| piece.left > column_left)
                .filter_map(|piece| Some((piece.text()?.to_string(), piece.top as i32)))
                .collect()
        };
        let initial_texts = list_texts(h);
        h.wheel(middle, -1.0);
        h.advance_and_wake(Duration::from_secs(2));
        // Колесо двигает список сразу: его надписи стоят ниже. Заголовок и низ экрана - не список.
        let texts = list_texts(h);
        let moved: Vec<i32> = (initial_texts.iter())
            .filter(|(text, _)| texts.iter().filter(|it| it.0 == *text).count() == 1)
            .filter_map(|(text, top)| {
                let (_, new_top) = texts.iter().find(|it| it.0 == *text)?;

                Some(new_top - top)
            })
            .collect();
        let lowered_count = moved.iter().filter(|step| **step > 0).count();
        assert!(2 * lowered_count > moved.len(), "{moved:?}");
    });
}

/// Ctrl+Tab закрывает экран, даже если вкладка одна и показать другую нельзя.
#[test]
fn ctrl_tab_closes_the_screen_even_with_one_tab() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        assert!(selected_row(h).is_some(), "экран открыт");
        h.key("Ctrl+Tab");
        assert_eq!(selected_row(h), None);
    });
}

/// Язык интерфейса меняется нажатием на экране настроек: видимое сразу на новом, как и образец,
/// из которого создан файл настроек. То, что компоненты хранят готовым текстом, тоже переведено.
#[test]
fn language_is_switched_at_once() {
    let files = [("a.txt", "один\n"), ("битый.png", "не картинка")];
    in_both_orders(&files, |h| {
        h.open("битый.png", false);
        h.work();
        let frame_texts = |h: &Harness| -> Vec<String> {
            let texts = h.exec.frame().flat_map(|list| list.texts());

            texts.map(|it| it.text.to_owned()).collect()
        };
        let visible_texts = [
            UiText::Settings,
            UiText::SectionView,
            UiText::InterfaceLanguage,
            UiText::LanguageGroup,
            UiText::SampleComment,
            UiText::PictureUnreadable,
        ];
        h.key("Ctrl+Comma");
        (0..2).for_each(|_| h.key("Down"));
        assert_eq!(selected_row(h), Some((0, 5)));
        for language in [UiLanguage::English, UiLanguage::Russian] {
            let choice = LanguageChoice::ALL
                .iter()
                .position(|choice| *choice == LanguageChoice::Fixed(language));
            click_spot(
                h,
                screen_spot(SettingsPart::Row(5, choice.map(RowPart::Pick))),
            );
            assert_eq!(text::language(), language);
            let shown_texts = frame_texts(h);
            for key in visible_texts {
                let expected = text_in(language, key);
                assert!(shown_texts.iter().any(|it| it == expected), "{expected}");
            }
            let saved_text = settings_text(h);
            assert!(saved_text.contains(&format!("ui_language = {}", language_id(language))));
            // Файл создан первым нажатием.
            let template = settings::template_in(UiLanguage::English);
            assert_eq!(saved_text.lines().next(), template.lines().next());
        }
    });
}

fn language_id(language: UiLanguage) -> &'static str {
    LanguageChoice::Fixed(language).id()
}

/// Буфер обмена прочитался, когда курсор уже в другом поле: вставленное туда не попадает.
#[test]
fn late_paste_does_not_get_into_another_field() {
    in_both_orders(&[], |h| {
        h.exec.key(&super::harness::pressed("Ctrl+Shift+Comma"));
        h.work();
        let pasted = |field, text: &str| {
            let text = ClipboardText {
                text: text.into(),
                whole_lines: false,
            };

            SettingsScreenMsg::Pasted(field, Ok(Some(text)))
        };
        h.exec.send(pasted(PasteField::KeySearch, "лишнее"));
        h.exec.send(pasted(PasteField::Gitlab, "лишнее"));
        for key in ["Tab", "Shift+Tab", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert!(!settings_text(h).contains("лишнее"));
        let shown_rows = h.rows(&SCREEN);
        assert!(
            !shown_rows.iter().any(|(_, text)| text.contains("лишнее")),
            "{shown_rows:?}"
        );
    });
}

/// Буфер обмена не прочитался: сказана настоящая причина.
#[test]
fn refusal_of_the_clipboard_is_named() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.click_label(&SCREEN, t(UiText::SectionKeys));
        h.break_clipboard(ClipboardFailure::Error("сломан"));
        h.key("Ctrl+V");
        h.settle();
        let notice = h.notice().map(|it| it.0.to_owned());
        assert_eq!(
            notice,
            Some(
                Wording::from(UiText::Clipboard)
                    .because(UiText::SystemError)
                    .to_string()
            )
        );
    });
}

/// Под экраном закрыли последнюю вкладку, а потом открыли другой файл: экран закрывается, как и при
/// любом показе вкладки.
#[test]
fn file_opened_after_the_last_tab_was_closed_closes_the_screen() {
    in_both_orders(&[("a.txt", "a"), ("b.txt", "b")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        h.close("a.txt");
        h.settle();
        assert!(selected_row(h).is_some());
        h.open("b.txt", false);
        assert_eq!(selected_row(h), None);
    });
}

fn connection_texts(h: &Harness) -> Vec<String> {
    super::vcs::words(h, &SCREEN)
}

/// Окно размера доски: тексты карточки помещаются целиком.
const BOARD: (f64, f64) = (1440.0, 900.0);

/// Без узла в настройках карточка берёт узел из адреса удалённого проекта и сразу проверяет ключ SSH; в
/// настройки узел при этом не пишется.
#[test]
fn gitlab_host_comes_from_the_remote() {
    super::vcs::both_repo(&[("a.txt", "один\n")], |h| {
        h.resize(BOARD.0, BOARD.1);
        let address = "git@git.example.org:team/app.git";
        super::vcs::git(h, &["remote", "add", "upstream", address]);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(
            texts.contains(&"GitLab · git.example.org".into()),
            "{texts:?}"
        );
        assert!(texts.contains(&"git.example.org".into()), "{texts:?}");
        assert!(texts.contains(&Phrase::SshWorks("d.belov".into()).to_string()));
        assert!(texts.contains(&t(UiText::Connected).into()), "{texts:?}");
        assert!(!texts.contains(&t(UiText::NotSet).into()), "{texts:?}");
        assert!(
            !texts.contains(&t(UiText::Disconnect).into()),
            "отключать нечего"
        );
        h.key("Esc");
        h.settle();
        assert_eq!(saved_gitlab(h), "");
    });
}

/// Узел из адреса удалённого токена из `GITLAB_TOKEN` не получает: адрес мог написать кто угодно.
/// Узлу, который назван в настройках, он достаётся.
#[test]
fn token_from_the_environment_goes_only_to_the_configured_host() {
    super::vcs::both_repo(&[("a.txt", "один\n")], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.set_environment_token("glpat-секрет-3f9a");
        let origin = "git@git.example.org:team/app.git";
        super::vcs::git(h, &["remote", "add", "origin", origin]);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::WithoutToken).into()), "{texts:?}");
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
    });
}

/// Без узла и без удалённого в карточке только поле адреса.
#[test]
fn without_a_host_only_the_address_is_asked() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::GitlabGroup).into()), "{texts:?}");
        assert!(texts.contains(&t(UiText::NotSet).into()), "{texts:?}");
        assert!(!texts.contains(&t(UiText::AccessToken).into()), "{texts:?}");
        let check_again = texts.iter().filter(|it| *it == t(UiText::CheckAgain));
        assert_eq!(check_again.count(), 1, "только у GitHub: {texts:?}");
    });
}

/// Без токена об этом сказано спокойно, а набранный токен уходит в связку ключей, а не в настройки,
/// и показан точками с последними знаками и сроком.
#[test]
fn typed_token_is_kept_in_the_keyring() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::WithoutToken).into()), "{texts:?}");
        assert!(texts.contains(&t(UiText::TokenHint).into()), "{texts:?}");
        assert!(texts.contains(&t(UiText::CreateToken).into()), "{texts:?}");
        assert!(texts.contains(&t(UiText::Disconnect).into()), "{texts:?}");
        h.click_label(&SCREEN, "glpat-…");
        h.settle();
        h.type_in("glpat-секрет-3f9a");
        h.key("Enter");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
        let until = Phrase::TokenUntil((2027, 3, 14)).to_string();
        assert!(texts.contains(&until), "{texts:?}");
        assert!(
            !texts.contains(&t(UiText::WithoutToken).into()),
            "{texts:?}"
        );
        assert!(!settings_text(h).contains("секрет"));
    });
}

/// Открывает "Подключения" узла git.example.ru и набирает токен, а щелчок мимо поля его записывает.
fn type_token(h: &mut Harness) {
    h.resize(BOARD.0, BOARD.1);
    h.configure(|settings| settings.gitlab = "git.example.ru".into());
    h.key("Ctrl+Shift+Comma");
    h.settle();
    h.click_label(&SCREEN, "glpat-…");
    h.type_in("glpat-секрет-3f9a");
    h.click_label(&SCREEN, t(UiText::TokenHint));
    h.settle();
}

fn keyring_missing() -> String {
    Phrase::KeyringNeeds {
        program: "secret-tool".into(),
        install: "sudo apt install libsecret-tools".into(),
    }
    .to_string()
}

/// Незаписанный токен остаётся в поле, а под полем сказано почему.
#[test]
fn refused_token_stays_in_the_field_with_the_reason() {
    in_both_orders(&[], |h| {
        h.refuse_keyring(Some("связка ключей заперта"));
        type_token(h);
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
        assert!(!texts.contains(&"glpat-секрет-3f9a".into()), "{texts:?}");
        let reason = Wording::from(UiText::TokenNotSaved)
            .because(UiText::KeyringRefused)
            .to_string();
        assert!(texts.contains(&reason), "{texts:?}");
        assert!(!texts.contains(&t(UiText::Install).into()), "{texts:?}");
        assert!(!settings_text(h).contains("секрет"), "в файле токена нет");
        // В открытом поле он виден целиком: его правят.
        h.click_label(&SCREEN, "glpat-••••••••3f9a");
        assert!(connection_texts(h).contains(&"glpat-секрет-3f9a".into()));
        h.refuse_keyring(None);
    });
}

/// Без secret-tool под полем токена сразу кнопка установки; после установки набранный токен
/// записывается сам.
#[test]
fn without_secret_tool_the_installation_saves_the_typed_token() {
    in_both_orders(&[], |h| {
        h.set_missing_programs(&["secret-tool"]);
        h.resize(BOARD.0, BOARD.1);
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&keyring_missing()), "до набора: {texts:?}");
        h.click_label(&SCREEN, "glpat-…");
        h.type_in("glpat-секрет-3f9a");
        h.click_label(&SCREEN, t(UiText::TokenHint));
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
        assert!(texts.contains(&keyring_missing()), "{texts:?}");
        assert!(h.stored_tokens().is_empty());
        h.exec.move_pointer(h.label(&SCREEN, t(UiText::Install)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.set_missing_programs(&[]);
        h.click_label(&SCREEN, t(UiText::Install));
        let texts = connection_texts(h);
        assert!(
            texts.contains(&t(UiText::InstallRunning).into()),
            "{texts:?}"
        );
        h.settle();
        let keyring = Installable::Package {
            program: "secret-tool",
            package: "libsecret-tools",
        };
        assert_eq!(h.installs(), [keyring]);
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
        assert!(!texts.contains(&keyring_missing()), "{texts:?}");
        assert_eq!(h.stored_tokens(), ["glpat-секрет-3f9a"]);
    });
}

/// Отказ установки виден под полем с кнопкой "Повторить", а токен ждёт в поле.
#[test]
fn refused_installation_of_secret_tool_can_be_repeated() {
    in_both_orders(&[], |h| {
        h.set_missing_programs(&["secret-tool"]);
        type_token(h);
        h.install_ends(InstallResult::Failed(Failure::new(
            Phrase::ExitCode(126),
            "Request dismissed",
        )));
        h.click_label(&SCREEN, t(UiText::Install));
        h.settle();
        let texts = connection_texts(h);
        let refused = Wording::from(Phrase::PackageNotInstalled("libsecret-tools".into()))
            .because(Phrase::ExitCode(126));
        assert!(texts.contains(&refused.to_string()), "{texts:?}");
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
        assert!(h.stored_tokens().is_empty());
        h.set_missing_programs(&[]);
        h.click_label(&SCREEN, t(UiText::Repeat));
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
        assert!(!texts.contains(&t(UiText::Repeat).into()), "{texts:?}");
        assert_eq!(h.stored_tokens(), ["glpat-секрет-3f9a"]);
    });
}

/// Отказ по ключу виден вместе с ответом сервера, "Проверить снова" проверяет заново, а пока идёт
/// проверка, так и сказано.
#[test]
fn key_is_checked_again_on_request() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.configure(|settings| settings.gitlab = "git.нет".into());
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let refused = format!("{}: Permission denied (publickey).", t(UiText::SshRefused));
        let texts = connection_texts(h);
        assert!(texts.contains(&refused), "{texts:?}");
        assert!(texts.contains(&t(UiText::NotConnected).into()), "{texts:?}");
        let checked = texts
            .iter()
            .any(|it| it.starts_with("ssh -T git@git.нет · "));
        assert!(checked, "{texts:?}");
        h.click_label(&SCREEN, t(UiText::CheckAgain));
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::CheckingSsh).into()), "{texts:?}");
        assert!(
            texts.contains(&t(UiText::ConnectionChecking).into()),
            "{texts:?}"
        );
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&refused), "{texts:?}");
    });
}

/// Сколько колец фокуса на экране: скругление цвета фокуса и сразу за ним такое же, сжатое со всех
/// сторон на толщину кольца.
fn focus_rings(h: &Harness) -> usize {
    let accent = h.exec.views().style().theme.accent;
    let rounds = h
        .exec
        .drawn(&SCREEN)
        .flat_map(|list| list.items().windows(2));

    rounds
        .filter(|pair| match pair {
            [
                Item::Round {
                    edges: outer,
                    top,
                    height,
                    color,
                    ..
                },
                Item::Round {
                    edges: inner,
                    top: inner_top,
                    height: inner_height,
                    ..
                },
            ] => {
                let border = inner_top - top;
                *color == accent
                    && border > 0
                    && *height == inner_height + 2 * border as usize
                    && inner.0 - outer.0 == border as f32
                    && outer.1 - inner.1 == border as f32
            }
            _ => false,
        })
        .count()
}

/// Кольцо фокуса видно только после клавиш: при открытии раздела и после щелчка его нет.
#[test]
fn focus_ring_is_shown_only_after_keys() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.configure(|settings| settings.gitlab = "git.нет".into());
        h.key("Ctrl+Shift+Comma");
        h.settle();
        assert_eq!(focus_rings(h), 0, "открыт раздел");
        h.key("Tab");
        h.settle();
        assert_eq!(focus_rings(h), 1, "Tab");
        click_spot(h, screen_spot(SettingsPart::Section(3)));
        assert_eq!(focus_rings(h), 0, "щелчок по разделу");
        h.key("Down");
        h.settle();
        assert_eq!(focus_rings(h), 1, "стрелка");
        h.click_label(&SCREEN, t(UiText::CheckAgain));
        h.settle();
        assert_eq!(focus_rings(h), 0, "щелчок по кнопке");
    });
}

/// Другой узел в настройках проверяется сразу.
#[test]
fn another_gitlab_host_is_checked_at_once() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.settle();
        let texts = connection_texts(h);
        assert!(
            texts.contains(&"GitLab · git.example.ru".into()),
            "{texts:?}"
        );
        assert!(texts.contains(&Phrase::SshWorks("d.belov".into()).to_string()));
    });
}

/// "Отключить" забывает токен и узел из настроек: карточка возвращается к узлу из адреса удалённого.
#[test]
fn disconnect_forgets_the_token_and_the_stored_host() {
    super::vcs::both_repo(&[("a.txt", "один\n")], |h| {
        h.resize(BOARD.0, BOARD.1);
        let origin = "git@git.example.org:team/app.git";
        super::vcs::git(h, &["remote", "add", "origin", origin]);
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.key("Ctrl+Shift+Comma");
        h.settle();
        h.click_label(&SCREEN, "glpat-…");
        h.type_in("glpat-секрет-3f9a");
        h.key("Enter");
        h.settle();
        assert!(connection_texts(h).contains(&"glpat-••••••••3f9a".into()));
        h.click_label(&SCREEN, t(UiText::Disconnect));
        h.settle();
        assert_eq!(saved_gitlab(h), "");
        let texts = connection_texts(h);
        assert!(
            texts.contains(&"GitLab · git.example.org".into()),
            "{texts:?}"
        );
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.settle();
        let texts = connection_texts(h);
        assert!(
            texts.contains(&"GitLab · git.example.ru".into()),
            "{texts:?}"
        );
        assert!(
            texts.contains(&t(UiText::WithoutToken).into()),
            "токен забыт: {texts:?}"
        );
    });
}

/// Связка ключей не отдала токен: об этом сказано под полем, а узел остаётся в настройках.
#[test]
fn refused_disconnect_keeps_the_host() {
    in_both_orders(&[], |h| {
        type_token(h);
        h.refuse_keyring(Some("связка ключей заперта"));
        h.click_label(&SCREEN, t(UiText::Disconnect));
        h.settle();
        let texts = connection_texts(h);
        let reason = Wording::from(UiText::TokenNotForgotten)
            .because(UiText::KeyringRefused)
            .to_string();
        assert!(texts.contains(&reason), "{texts:?}");
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
        assert!(texts.contains(&"GitLab · git.example.ru".into()));
        h.refuse_keyring(None);
        h.click_label(&SCREEN, t(UiText::Disconnect));
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::NotSet).into()), "{texts:?}");
    });
}

fn github(ssh: Result<&str, &str>, gh: GhLogin) -> GithubStatus {
    GithubStatus {
        ssh: ssh.map(Into::into).map_err(Into::into),
        gh,
    }
}

/// Карточка GitHub есть и без удалённого: ключ работает под логином из ответа ssh, вход в `gh` виден, а
/// кнопка повторной проверки нажимается.
#[test]
fn github_key_works_under_the_login_from_ssh() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.answer_github(github(
            Ok("monosniper"),
            GhLogin::SignedIn("monosniper".into()),
        ));
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::GithubGroup).into()), "{texts:?}");
        assert!(texts.contains(&Phrase::SshWorks("monosniper".into()).to_string()));
        assert!(texts.contains(&t(UiText::Connected).into()), "{texts:?}");
        assert!(texts.contains(&Phrase::GhSignedIn("monosniper".into()).to_string()));
        let checked = texts
            .iter()
            .any(|it| it.starts_with("ssh -T git@github.com · "));
        assert!(checked, "{texts:?}");
        h.exec.move_pointer(h.label(&SCREEN, t(UiText::CheckAgain)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
    });
}

/// Без связи с GitHub виден ответ ssh и сказано, что связи нет, а не что ключ не подошёл.
#[test]
fn github_without_a_connection_is_not_connected() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        let refused = "ssh: Could not resolve hostname github.com";
        h.answer_github(github(Err(refused), GhLogin::SignedOut));
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        let unreachable = format!("{}: {refused}", t(UiText::SshUnreachable));
        assert!(texts.contains(&unreachable), "{texts:?}");
        assert!(
            texts.contains(&t(UiText::GitlabUnreachable).into()),
            "{texts:?}"
        );
        assert!(texts.contains(&t(UiText::GhSignedOut).into()), "{texts:?}");
    });
}

/// Без `gh` так и сказано, а кнопок установки нет.
#[test]
fn github_without_gh_says_it_is_not_installed() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.answer_github(github(Ok("monosniper"), GhLogin::NotInstalled));
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(
            texts.contains(&t(UiText::GhNotInstalled).into()),
            "{texts:?}"
        );
        assert!(texts.contains(&Phrase::SshWorks("monosniper".into()).to_string()));
    });
}

/// "Проверить снова" спрашивает GitHub заново: пока идёт проверка, так и сказано, а потом виден
/// новый ответ.
#[test]
fn github_is_checked_again_on_request() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.answer_github(github(
            Err("Permission denied (publickey)."),
            GhLogin::SignedOut,
        ));
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::NotConnected).into()), "{texts:?}");
        h.answer_github(github(
            Ok("monosniper"),
            GhLogin::SignedIn("monosniper".into()),
        ));
        h.click_label(&SCREEN, t(UiText::CheckAgain));
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::CheckingSsh).into()), "{texts:?}");
        assert!(
            texts.contains(&t(UiText::ConnectionChecking).into()),
            "{texts:?}"
        );
        h.settle();
        let texts = connection_texts(h);
        assert!(
            texts.contains(&Phrase::SshWorks("monosniper".into()).to_string()),
            "{texts:?}"
        );
        assert!(texts.contains(&Phrase::GhSignedIn("monosniper".into()).to_string()));
    });
}

/// Кнопка уведомления раскрывает форматирование своего языка. Источник, программу и "при
/// сохранении" меняют нажатием и клавишами, а своя команда открывает файл настроек.
#[test]
fn language_formatting_is_set_up_on_the_screen() {
    let press = |h: &mut Harness, label: &str| {
        h.click_label(&SCREEN, label);
        h.settle();
    };
    in_both_orders(&[("a.rs", "fn a(){}\n")], |h| {
        h.resize(1000.0, 800.0);
        formatting::show_toast(h);
        formatting::set_up_from_the_toast(h, "Rust");
        let row = selected_row(h).unwrap().1;
        press(h, t(UiText::FormatByProgram));
        assert!(
            settings_text(h).contains("format.rust = rustfmt\n"),
            "{}",
            settings_text(h)
        );
        // Показалась строка программы.
        press(h, "prettier");
        assert!(settings_text(h).contains("format.rust = prettier\n"));
        h.key("Left");
        h.settle();
        assert!(settings_text(h).contains("format.rust = rustfmt\n"));
        h.key("Down");
        h.key("Enter");
        h.settle();
        assert!(settings_text(h).contains("format_on_save.rust = on\n"));
        press(h, t(UiText::FormatByServer));
        assert!(settings_text(h).contains("format.rust = server\n"));

        // Кнопка строки языка сворачивает его и раскрывает снова.
        let is_open = |h: &Harness| {
            let label = t(UiText::FormatSourceLabel);

            h.rows(&SCREEN).iter().any(|(_, text)| text == label)
        };
        h.key("Up");
        assert_eq!(selected_row(h), Some((2, row)));
        assert!(is_open(h));
        h.key("Enter");
        assert!(!is_open(h));
        h.key("Enter");
        assert!(is_open(h));
        assert_eq!(selected_row(h), Some((2, row)));
        press(h, t(UiText::FormatByProgram));
        press(h, t(UiText::OwnCommand));
        assert_eq!(selected_row(h), None, "открыт файл настроек");
        assert!(h.tabs().contains("*settings.conf"), "{}", h.tabs());
    });
}

/// Origin сменили, пока экран был закрыт: открытый снова показывает новый узел.
#[test]
fn origin_is_read_again_when_the_section_opens() {
    super::vcs::both_repo(&[("a.txt", "один\n")], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        assert!(!connection_texts(h).contains(&"git.example.org".into()));
        h.key("Esc");
        h.settle();
        let origin = "git@git.example.org:team/app.git";
        super::vcs::git(h, &["remote", "add", "origin", origin]);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&"git.example.org".into()), "{texts:?}");
    });
}

/// Проверка подключения упала: карточка говорит об ошибке, а не ждёт ответа вечно.
#[test]
fn panicked_check_of_a_connection_is_a_failure() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.make_connections_panic();
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(!texts.contains(&t(UiText::CheckingSsh).into()), "{texts:?}");
        let failures = texts
            .iter()
            .filter(|it| it.contains(pepe_lib::infra::panics::internal_error()));
        assert!(failures.count() >= 2, "{texts:?}");
    });
}

/// Адрес, скопированный из браузера, становится узлом; непонятный остаётся в поле с причиной.
#[test]
fn pasted_address_becomes_the_host() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        h.click_label(&SCREEN, t(UiText::NotSet));
        h.type_in("https://git.example.ru/");
        h.key("Enter");
        h.settle();
        assert_eq!(saved_gitlab(h), "git.example.ru");
        h.click_label(&SCREEN, "git.example.ru");
        h.key("Ctrl+A");
        h.type_in("git example");
        h.key("Enter");
        h.settle();
        assert_eq!(saved_gitlab(h), "git.example.ru", "в файл не попало");
        let expected = Phrase::BadGitlabHost("git example".into()).to_string();
        assert_eq!(h.notice().map(|(text, _)| text), Some(&*expected));
        assert!(connection_texts(h).contains(&"git example".into()));
    });
}

/// Второй токен набрали, пока первый записывался: в связке остаётся второй, и ответ о первом его не
/// стирает.
#[test]
fn token_typed_during_the_save_of_another_wins() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.key("Ctrl+Shift+Comma");
        h.settle();
        h.click_label(&SCREEN, "glpat-…");
        h.type_in("glpat-секрет-1111");
        h.key("Enter");
        h.click_label(&SCREEN, "glpat-••••••••1111");
        h.key("Ctrl+A");
        h.type_in("glpat-секрет-2222");
        h.key("Enter");
        let first_round = h.run_works();
        assert_eq!(first_round.len(), 1, "связку спрашивают по одному");
        h.finish(first_round);
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••2222".into()), "{texts:?}");
    });
}

/// Пока ставилась программа связки ключей, узел сменили: токен прежнего узла новому не достаётся.
#[test]
fn typed_token_belongs_to_its_host() {
    in_both_orders(&[], |h| {
        h.set_missing_programs(&["secret-tool"]);
        type_token(h);
        h.click_label(&SCREEN, t(UiText::Install));
        let installation = h.run_works();
        h.configure(|settings| settings.gitlab = "git.other.ru".into());
        h.set_missing_programs(&[]);
        h.finish(installation);
        h.settle();
        assert_eq!(h.stored_tokens(), [""; 0]);
        let texts = connection_texts(h);
        assert!(
            !texts.iter().any(|text| text.contains("секрет")),
            "{texts:?}"
        );
    });
}

/// Узел сменился, пока набирали токен: записан он тому узлу, для которого его набирали.
#[test]
fn token_goes_to_the_host_its_field_was_opened_for() {
    in_both_orders(&[], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.configure(|settings| settings.gitlab = "git.example.ru".into());
        h.key("Ctrl+Shift+Comma");
        h.settle();
        h.click_label(&SCREEN, "glpat-…");
        h.type_in("glpat-секрет");
        h.configure(|settings| settings.gitlab = "git.other.ru".into());
        h.type_in("-3f9a");
        h.key("Enter");
        h.settle();
        assert_eq!(h.token_hosts(), ["git.example.ru"]);
        let texts = connection_texts(h);
        assert!(texts.contains(&"GitLab · git.other.ru".into()), "{texts:?}");
        assert!(texts.contains(&t(UiText::WithoutToken).into()), "{texts:?}");
    });
}

/// Новый токен набрали, пока связка ключей ещё забывала прежний: узел остаётся в настройках.
#[test]
fn late_answer_about_a_forgotten_token_keeps_the_host() {
    in_both_orders(&[], |h| {
        type_token(h);
        h.click_label(&SCREEN, t(UiText::Disconnect));
        let forgetting = h.run_works();
        h.click_label(&SCREEN, "glpat-••••••••3f9a");
        h.type_in("glpat-секрет-2222");
        h.key("Enter");
        h.finish(forgetting);
        h.settle();
        assert_eq!(h.token_hosts(), ["git.example.ru"]);
        let texts = connection_texts(h);
        assert!(
            texts.contains(&"GitLab · git.example.ru".into()),
            "{texts:?}"
        );
        assert!(texts.contains(&"glpat-••••••••2222".into()), "{texts:?}");
    });
}

/// Узел из адреса удалённого называют в поле тем же именем: Enter записывает его в настройки, и ему
/// достаётся токен из окружения. Esc и уход с поля нетронутого узла не записывают.
#[test]
fn enter_names_the_host_of_the_remote_in_the_settings() {
    super::vcs::both_repo(&[("a.txt", "один\n")], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.set_environment_token("glpat-секрет-3f9a");
        let origin = "git@git.example.org:team/app.git";
        super::vcs::git(h, &["remote", "add", "origin", origin]);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        h.click_label(&SCREEN, "git.example.org");
        h.key("Esc");
        h.settle();
        h.click_label(&SCREEN, "git.example.org");
        h.click_label(&SCREEN, t(UiText::TokenHint));
        h.settle();
        assert_eq!(saved_gitlab(h), "");
        h.click_label(&SCREEN, "git.example.org");
        h.key("Enter");
        h.settle();
        assert_eq!(saved_gitlab(h), "git.example.org");
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
    });
}

/// Узел из origin записали в настройки: теперь ему достаётся `GITLAB_TOKEN`, и проверка идёт снова.
#[test]
fn host_named_in_the_settings_is_checked_again() {
    super::vcs::both_repo(&[("a.txt", "один\n")], |h| {
        h.resize(BOARD.0, BOARD.1);
        h.set_environment_token("glpat-секрет-3f9a");
        let origin = "git@git.example.org:team/app.git";
        super::vcs::git(h, &["remote", "add", "origin", origin]);
        h.key("Ctrl+Shift+Comma");
        h.settle();
        h.configure(|settings| settings.gitlab = "git.example.org".into());
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&"glpat-••••••••3f9a".into()), "{texts:?}");
    });
}

/// Стрелки меняют значения, а кнопки нажимают Enter и щелчок: ссылки "О программе" стрелка не
/// открывает.
#[test]
fn arrows_do_not_press_the_buttons() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        h.settle();
        for _ in 0..10 {
            h.key("Left");
            h.key("Right");
            h.settle();
            h.key("Down");
        }
        assert!(h.browsed_links().is_empty(), "{:?}", h.browsed_links());
        assert!(h.is_visible(&SCREEN));
    });
}

/// Ctrl+Shift+, на другом разделе открывает "Подключения", а на них самих закрывает экран.
#[test]
fn connections_key_goes_to_its_section() {
    in_both_orders(&[], |h| {
        h.key("Ctrl+Comma");
        h.settle();
        assert_eq!(selected_row(h).map(|it| it.0), Some(0));
        h.key("Ctrl+Shift+Comma");
        h.settle();
        let texts = connection_texts(h);
        assert!(texts.contains(&t(UiText::GitlabGroup).into()), "{texts:?}");
        h.key("Ctrl+Shift+Comma");
        h.settle();
        assert!(!h.is_visible(&SCREEN));
    });
}
