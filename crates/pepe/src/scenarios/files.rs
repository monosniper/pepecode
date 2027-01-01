//! Дерево файлов и действия с файлами: раскрытие, выбор, прокрутка, создание, переименование,
//! перенос, удаление, отмена и то, как за ними следуют открытые вкладки.

use std::{fs, path::Path};

use pepe_lib::{editor::blink::BLINK_INTERVAL, platform};
use pepe_ui::text::{UiText, t};

use super::{
    harness::{Harness, in_both_orders, mods},
    probes::ObserverProbeMsg,
};
use crate::{
    disk::view::PendingWrite,
    exec::{
        ComponentCall, ComponentId, PANIC_WINDOW,
        input::{Button, CursorIcon, DOUBLE_CLICK_TIME, KeyAction, TooltipText},
        place_of,
        view::{EDITOR, Point, Project, Tooltip},
    },
    file_ops::view::{FileClipboard, NAME, NameField},
    files::{
        msg::FilesMsg,
        view::{
            COLLAPSED_PANEL, ExpandedFolders, FileTree, PANEL, SPACE_ABOVE_SHARE, TREE,
            panel_list_area,
        },
    },
    layout::{msg::LayoutMsg, view::FilesPanelWidth},
    panes::view::ShownFiles,
    popup::view::OpenMenu,
    texts::view::Text,
};

/// Каталоги, за которыми следят ради файлов настроек: пользователя и проекта.
const SETTINGS_DIRS: usize = 2;

const FILES: &[(&str, &str)] = &[
    ("a.txt", "а"),
    ("b.txt", "б"),
    ("src/c.txt", "в"),
    ("src/in/d.txt", "г"),
];

/// Отдаёт фокус дереву и выбирает в нём строку `name`.
fn select_row(h: &mut Harness, path: &str) {
    h.choose(path);
    assert_eq!(h.see::<FileTree>(&()).unwrap().marked_count, 1);
}

/// Раскрывает каталог `name` и отдаёт фокус дереву.
fn expand_folder(h: &mut Harness, path: &str) {
    h.click_row(path);
}

/// Нажимает клавишу и выполняет всё, что она начала.
fn press_key(h: &mut Harness, key_name: &str) {
    h.key(key_name);
    h.settle();
}

/// Набирает имя `text` вместо выделенного и нажимает Enter.
fn enter_name(h: &mut Harness, text: &str) {
    h.type_in(text);
    press_key(h, "Enter");
}

fn name_error(h: &Harness) -> Option<&str> {
    h.see::<NameField>(&())?.error.as_deref()
}

fn notice_text(h: &Harness) -> Option<&str> {
    h.notice().map(|(text, _)| text)
}

fn panel_share(h: &Harness) -> f32 {
    *h.see::<FilesPanelWidth>(&()).unwrap()
}

fn exists(h: &Harness, path: &str) -> bool {
    h.path(path).exists()
}

fn shown_file_name(h: &Harness) -> Option<String> {
    let path = h.see::<ShownFiles>(&()).unwrap().active()?;

    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// Отсортированные имена файлов каталога `dir` в проекте.
fn sorted_names(h: &Harness, dir: &str) -> Vec<String> {
    let entries = fs::read_dir(h.path(dir)).unwrap();
    let mut file_names: Vec<String> = entries
        .map(|it| it.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    file_names.sort();

    file_names
}

#[test]
fn click_unfolds_a_folder_and_opens_a_file() {
    in_both_orders(FILES, |h| {
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt"]);
        let folder_point = h.row("src");
        h.exec.move_pointer(folder_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_row("src");
        assert_eq!(h.tree(), ["src<*", " in>", " c.txt", "a.txt", "b.txt"]);
        assert_eq!(h.focus(), TREE);
        h.click_row("src/in");
        h.click_row("src/in/d.txt");
        assert_eq!(h.text("src/in/d.txt"), "г");
        assert_eq!(h.focus(), h.text_area("src/in/d.txt"));
        // Свёрнутый каталог помнит, что в нём было раскрыто.
        h.click_row("src");
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        h.click_row("src");
        let expanded_tree = ["src<*", " in<", "  d.txt", " c.txt", "a.txt", "b.txt"];
        assert_eq!(h.tree(), expanded_tree);
    });
}

/// Каталог, свёрнутый во время чтения, не раскрывается, когда чтение кончилось. Запоздавший итог
/// прежнего чтения не меняет список каталога, который свернули и раскрыли заново.
#[test]
fn late_listing_of_a_folded_folder_changes_nothing() {
    in_both_orders(FILES, |h| {
        h.click_at(h.row("src"), Button::Left);
        let first_listing = h.run_works();
        h.click_at(h.row("src"), Button::Left);
        h.finish(first_listing);
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        h.click_at(h.row("src"), Button::Left);
        let second_listing = h.run_works();
        fs::write(h.path("src/new.txt"), "").unwrap();
        h.click_at(h.row("src"), Button::Left);
        h.click_at(h.row("src"), Button::Left);
        h.settle();
        h.finish(second_listing);
        assert_eq!(h.tree().len(), 6, "{:?}", h.tree());
    });
}

#[test]
fn unreadable_folder_is_reported_only_when_asked_for() {
    in_both_orders(FILES, |h| {
        let folder = h.path("src");
        let initial_mode = platform::mode(&folder).unwrap();
        platform::set_mode(&folder, 0o000).unwrap();
        h.click_row("src");
        platform::set_mode(&folder, initial_mode).unwrap();
        // root читает каталог и без прав.
        if notice_text(h).is_some() {
            assert!(
                notice_text(h)
                    .unwrap()
                    .starts_with(&h.path("src").display().to_string())
            );
            assert_eq!(h.tree(), ["src<*", "a.txt", "b.txt"]);
        }
        h.watched(&["src/c.txt"]);
        h.settle();
        assert_eq!(h.tree(), ["src<*", " in>", " c.txt", "a.txt", "b.txt"]);
    });
}

#[test]
fn lost_reading_is_reported_and_its_sign_goes_out() {
    in_both_orders(FILES, |h| {
        fs::create_dir(h.path("упадёт")).unwrap();
        h.watched(&["упадёт"]);
        h.settle();
        h.click_row("упадёт");
        assert!(notice_text(h).is_some());
        assert_eq!(h.tree()[1], "упадёт<*");
    });
}

#[test]
fn keys_walk_the_tree() {
    in_both_orders(FILES, |h| {
        press_key(h, "Alt+1");
        assert_eq!((h.focus(), h.tree()[0].as_str()), (TREE, "src>"));
        press_key(h, "Down");
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"], "первая строка");
        press_key(h, "Right");
        assert_eq!(h.tree(), ["src<*", " in>", " c.txt", "a.txt", "b.txt"]);
        press_key(h, "Right");
        assert_eq!(h.tree()[1], " in>*");
        press_key(h, "Down");
        press_key(h, "Right");
        assert_eq!(h.tree()[2], " c.txt*", "файл не раскрыть");
        press_key(h, "Left");
        assert_eq!(h.tree()[0], "src<*", "к каталогу");
        press_key(h, "Left");
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        press_key(h, "Shift+Down");
        assert_eq!(h.tree(), ["src>*", "a.txt*", "b.txt"]);
        press_key(h, "Shift+Down");
        press_key(h, "Shift+Up");
        assert_eq!(h.tree(), ["src>*", "a.txt*", "b.txt"]);
        press_key(h, "End");
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt*"]);
        press_key(h, "Ctrl+A");
        assert_eq!(h.tree(), ["src>*", "a.txt*", "b.txt*"]);
        press_key(h, "Home");
        press_key(h, "PageDown");
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt*"]);
        press_key(h, "Enter");
        assert_eq!(h.focus(), h.text_area("b.txt"));
        press_key(h, "Alt+1");
        press_key(h, "Up");
        press_key(h, "Shift+Enter");
        assert_eq!(h.tabs(), "*b.txt|!*a.txt", "в соседней панели");
    });
}

/// Проект из пятидесяти файлов: весь список в панель не помещается.
fn in_long_list(scenario: impl Fn(&mut Harness)) {
    let names: Vec<String> = (10..60).map(|it| format!("f{it}")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "")).collect();
    in_both_orders(&files, scenario);
}

fn tree_top(h: &Harness) -> f64 {
    h.see::<FileTree>(&()).unwrap().top
}

#[test]
fn selected_row_stays_in_sight_and_the_wheel_is_stopped_by_a_key() {
    in_long_list(|h| {
        press_key(h, "Alt+1");
        for _ in 0..3 {
            press_key(h, "PageDown");
        }
        let visible_rows = place_of(&h.exec, &TREE).unwrap().height / 24.0;
        let selected = h.see::<FileTree>(&()).unwrap().selected.unwrap() as f64;
        assert!(
            (tree_top(h) + visible_rows - selected - 1.0).abs() < 1e-9,
            "у нижнего края"
        );
        let tree = place_of(&h.exec, &TREE).unwrap();
        let point = Point {
            x: tree.x + 50.0,
            y: tree.y + 50.0,
        };
        let top_before_wheel = tree_top(h);
        h.wheel(point, -1.0);
        assert!(tree_top(h) < top_before_wheel);
        assert!(h.exec.is_animating(), "доезд");
        h.wait(40);
        press_key(h, "Up");
        assert!(!h.exec.is_animating());
        h.wheel(point, 99.0);
        h.wait(3000);
        assert!(
            (tree_top(h) - (50.0 - visible_rows)).abs() < 1e-9,
            "до последней строки"
        );
        h.exec.move_pointer(point);
        h.wheel(point, -99.0);
        h.wait(3000);
        press_key(h, "End");
        assert!((tree_top(h) - (50.0 - visible_rows)).abs() < 1e-9);
        // Колесо над шапкой панели листает то же дерево.
        let panel = place_of(&h.exec, &PANEL).unwrap();
        h.wheel(
            Point {
                x: panel.x + 100.0,
                y: panel.y + 5.0,
            },
            -1.0,
        );
        assert!(tree_top(h) < 50.0 - visible_rows);
    });
}

/// Esc возвращает фокус редактору, а дерево прокручивается к выбранной строке.
#[test]
fn esc_in_the_tree_scrolls_to_the_selected() {
    in_long_list(|h| {
        h.open("f10", false);
        select_row(h, "f11");
        let tree = place_of(&h.exec, &TREE).unwrap();
        let point = Point {
            x: tree.x + 50.0,
            y: tree.y + 50.0,
        };
        h.wheel(point, 9.0);
        h.wait(3000);
        assert!(tree_top(h) > 2.0);
        press_key(h, "Esc");
        assert_eq!(tree_top(h), 1.0);
        assert_eq!(h.focus(), h.text_area("f10"));
    });
}

/// Левое нажатие в дерево при открытом меню только закрывает меню: строка под указателем не
/// выбирается и не открывается.
#[test]
fn press_past_a_menu_selects_the_row() {
    in_both_orders(FILES, |h| {
        h.click_at(h.row("b.txt"), Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_some());
        let (initial_tree, initial_file) = (h.tree(), shown_file_name(h));
        let row_point = h.row("a.txt");
        h.exec.press(row_point, Button::Left);
        assert!(h.see::<OpenMenu>(&()).is_none());
        assert_eq!(h.tree(), initial_tree);
        h.exec.release(row_point, Button::Left);
        h.settle();
        assert_eq!(shown_file_name(h), initial_file);
        // Правое нажатие в ту же строку закрывает меню, а в другую - открывает меню у неё.
        h.click_at(row_point, Button::Right);
        let second_point = Point {
            x: row_point.x - 30.0,
            ..row_point
        };
        h.click_at(second_point, Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_none());
        h.click_at(h.row("a.txt"), Button::Right);
        h.click_at(h.row("src"), Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_some());
        assert_eq!(h.tree()[0], "src>*");
    });
}

/// Нажатие в свёрнутую панель при открытом меню только закрывает меню, а без меню - разворачивает
/// панель.
#[test]
fn press_on_the_rail_past_a_menu_only_closes_it() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        press_key(h, "Alt+1");
        press_key(h, "Alt+1");
        assert_eq!(panel_share(h), 0.0);
        let text = h.text_area("a.txt");
        h.click_at(h.at(&text, 0, 0), Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_some());
        let collapsed_panel = place_of(&h.exec, &COLLAPSED_PANEL).unwrap();
        let files_button = Point {
            x: collapsed_panel.x + collapsed_panel.width / 2.0,
            y: collapsed_panel.y + 18.0,
        };
        h.click_at(files_button, Button::Left);
        assert!(h.see::<OpenMenu>(&()).is_none());
        assert_eq!(panel_share(h), 0.0);
        h.click_at(files_button, Button::Left);
        assert!(panel_share(h) > 0.0);
    });
}

/// Путь, показанный в дереве по просьбе, выглядит выбранным, хотя фокус не у панели. Он остаётся
/// таким, пока фокус в дереве, и снимается, когда фокус уходит.
#[test]
fn found_path_goes_out_with_the_focus() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(LayoutMsg::TogglePanel);
        let path = h.path("src/in/d.txt");
        h.exec.send(FilesMsg::Reveal(path.clone()));
        h.settle();
        let expanded_tree = ["src<", " in<", "  d.txt*", " c.txt", "a.txt", "b.txt"];
        assert_eq!(h.tree(), expanded_tree);
        assert!(panel_share(h) > 0.0);
        assert_eq!(h.focus(), h.text_area("a.txt"));
        let revealed_path = |h: &Harness| h.see::<FileTree>(&()).unwrap().revealed_path.clone();
        press_key(h, "x");
        assert_eq!(
            revealed_path(h),
            Some(path.clone()),
            "набор в тексте - не уход"
        );
        press_key(h, "Alt+1");
        press_key(h, "Down");
        assert_eq!(revealed_path(h), Some(path));
        press_key(h, "Esc");
        assert_eq!(revealed_path(h), None);
        // Корень проекта и путь вне проекта показать в дереве нельзя.
        for path in [h.path(""), "/нет".into()] {
            h.exec.send(FilesMsg::Reveal(path));
        }
        assert_eq!(revealed_path(h), None);
    });
}

#[test]
fn shown_row_stands_below_the_top() {
    in_long_list(|h| {
        h.exec.send(FilesMsg::Reveal(h.path("f50")));
        h.settle();
        let visible_rows = place_of(&h.exec, &TREE).unwrap().height / 24.0;
        let rows_above = (visible_rows * SPACE_ABOVE_SHARE).floor();
        assert_eq!(tree_top(h), (40.0 - rows_above).min(50.0 - visible_rows));
    });
}

#[test]
fn panel_hides_comes_back_and_takes_the_keys() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        press_key(h, "Alt+1");
        assert_eq!(h.focus(), TREE);
        press_key(h, "Alt+1");
        assert_eq!((panel_share(h), h.focus()), (0.0, h.text_area("a.txt")));
        // Нажатие на свёрнутую панель разворачивает её и отдаёт ей фокус, а подсказка называет
        // сочетание клавиш.
        let collapsed_panel = place_of(&h.exec, &COLLAPSED_PANEL).unwrap();
        let files_button = Point {
            x: collapsed_panel.x + collapsed_panel.width / 2.0,
            y: collapsed_panel.y + 18.0,
        };
        h.exec.move_pointer(files_button);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        let tooltip = h
            .see::<Tooltip>(&())
            .unwrap()
            .as_ref()
            .map(|tooltip| &tooltip.text);
        let (name, action) = ("Файлы", Some(KeyAction::PanelFiles));
        assert_eq!(tooltip, Some(&TooltipText::Button { name, action }));
        h.click_at(files_button, Button::Left);
        assert!(panel_share(h) > 0.0);
        assert_eq!(h.focus(), TREE);
        // Кнопка в шапке прячет панель, где бы ни был фокус.
        h.click(&h.text_area("a.txt"), 0, 0);
        let panel = place_of(&h.exec, &PANEL).unwrap();
        let hide_button = Point {
            x: panel.x + panel.width - 18.0,
            y: panel.y + 18.0,
        };
        h.click_at(hide_button, Button::Left);
        assert_eq!((panel_share(h), h.focus()), (0.0, h.text_area("a.txt")));
        press_key(h, "Alt+1");
        assert_eq!(h.focus(), TREE, "спрятанная показана сразу с клавишами");
    });
}

/// Пока фокус у дерева, курсор в тексте не рисуется. Строка ввода, открытая из дерева, возвращает
/// фокус дереву.
#[test]
fn caret_is_drawn_only_while_the_keys_are_in_the_editor() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let has_tree_focus = |h: &Harness| h.see::<FileTree>(&()).unwrap().has_focus;
        let editor_pixels = h.pixels();
        press_key(h, "Alt+1");
        let tree_pixels = h.pixels();
        assert_ne!(tree_pixels, editor_pixels);
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none(),
            "мигать нечему"
        );
        assert!(has_tree_focus(h));
        press_key(h, "Ctrl+F");
        assert!(has_tree_focus(h), "строка поиска клавиши вернёт");
        press_key(h, "Esc");
        assert_eq!(h.focus(), TREE);
        assert_eq!(h.pixels(), tree_pixels);
        // Вернувшийся курсор виден сразу, сколько бы времени ни прошло: мигание начинается заново.
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none(),
            "клавиши у дерева - мигать нечему"
        );
        let window_focus_pixels = h.pixels();
        h.advance_and_wake(BLINK_INTERVAL);
        press_key(h, "Esc");
        assert!(!has_tree_focus(h));
        assert_eq!(h.pixels(), editor_pixels);
        assert_ne!(window_focus_pixels, editor_pixels);
        press_key(h, "Ctrl+F");
        assert!(!has_tree_focus(h));
    });
}

/// Нажатие в пустом месте панели не забирает фокус у редактора.
#[test]
fn press_in_the_empty_panel_leaves_the_keys() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let tree = place_of(&h.exec, &TREE).unwrap();
        let empty_point = Point {
            x: tree.x + 50.0,
            y: tree.y + tree.height - 5.0,
        };
        for button in [Button::Left, Button::Right] {
            h.click_at(empty_point, button);
            assert_eq!(h.focus(), h.text_area("a.txt"));
            assert!(h.see::<OpenMenu>(&()).is_none());
        }
    });
}

fn menu_texts(h: &Harness) -> Vec<String> {
    let menu = h.see::<OpenMenu>(&()).expect("меню");

    menu.items.iter().map(|item| item.text.clone()).collect()
}

#[test]
fn row_menu_keeps_the_marked_and_offers_paste_after_a_copy() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.hold("Ctrl");
        h.click_at(h.row("b.txt"), Button::Left);
        h.hold("");
        assert_eq!(h.tree(), ["src>", "a.txt*", "b.txt*"]);
        h.click_at(h.row("a.txt"), Button::Right);
        assert_eq!(h.tree(), ["src>", "a.txt*", "b.txt*"]);
        let file_menu = menu_texts(h);
        assert_eq!(file_menu.len(), 10, "{file_menu:?}");
        press_key(h, "Esc");
        press_key(h, "Ctrl+C");
        assert_eq!(h.see::<FileClipboard>(&()).unwrap().paths.len(), 2);
        h.click_at(h.row("src"), Button::Right);
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        // Директорию нельзя открыть в соседней панели, зато в неё есть что вставить.
        let folder_menu = menu_texts(h);
        assert_eq!(folder_menu.len(), 12, "ещё поиск и замена в директории");
        assert_ne!(file_menu, folder_menu);
        h.type_in("встав");
        press_key(h, "Enter");
        assert!(exists(h, "src/a.txt") && exists(h, "src/b.txt"));
        // Нажатие с Shift выделяет строки до нажатой.
        select_row(h, "src");
        h.hold("Shift");
        h.click_at(h.row("a.txt"), Button::Left);
        h.hold("");
        assert_eq!(h.tree(), ["src>*", "a.txt*", "b.txt"]);
    });
}

#[test]
fn paths_of_the_marked_rows_are_copied() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.key("Ctrl+A");
        h.click_at(h.row("a.txt"), Button::Right);
        let last_item = menu_texts(h).pop().unwrap();
        h.type_in(&last_item);
        press_key(h, "Enter");
        assert_eq!(h.copied_text().as_deref(), Some("src\na.txt\nb.txt"));
        assert!(notice_text(h).unwrap().contains("src, a.txt, b.txt"));
    });
}

#[test]
fn plus_button_makes_a_folder_in_the_root() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let add_button = h.files_add_button();
        h.exec.move_pointer(add_button);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(add_button, Button::Left);
        assert_eq!(menu_texts(h).len(), 2);
        h.click_at(add_button, Button::Left);
        assert!(h.see::<OpenMenu>(&()).is_none(), "та же кнопка закрывает");
        h.click_at(add_button, Button::Left);
        press_key(h, "Down");
        press_key(h, "Enter");
        assert_eq!(h.focus(), NAME);
        enter_name(h, "new");
        assert!(h.path("new").is_dir());
        assert_eq!(h.tree(), ["new>*", "src>", "a.txt", "b.txt"]);
    });
}

/// Длинная ошибка имени в узкой панели обрезана, а целиком её показывает подсказка.
#[test]
fn name_error_is_read_in_full_in_a_tooltip() {
    in_both_orders(FILES, |h| {
        select_row(h, "src");
        h.start_new_folder();
        enter_name(h, &format!("../{}", "x".repeat(80)));
        let error = name_error(h).unwrap().to_owned();
        let error_row = h
            .rows(&TREE)
            .into_iter()
            .find(|(_, text)| text.ends_with('…'));
        let (_, shown_error) = error_row.expect("ошибка обрезана");
        h.exec.move_pointer(h.label(&TREE, &shown_error));
        h.advance_and_wake(crate::exec::input::TOOLTIP_DELAY);
        let tooltip = h.see::<crate::exec::view::Tooltip>(&()).unwrap();
        let text = tooltip.as_ref().map(|tooltip| tooltip.text.clone());
        let expected = crate::exec::input::TooltipText::Text(error.into());
        assert_eq!(text, Some(expected));
        assert_eq!(h.focus(), NAME);
    });
}

/// Новая директория создаётся в выбранном каталоге вместе с недостающими каталогами. Отказ виден
/// под полем, и правка имени его убирает.
#[test]
fn name_field_makes_folders_and_shows_refusals() {
    in_both_orders(FILES, |h| {
        select_row(h, "src");
        h.start_new_folder();
        assert_eq!(h.focus(), NAME);
        let name_field = h.see::<NameField>(&()).unwrap();
        assert_eq!(
            (name_field.creates_folder, &name_field.target),
            (true, &h.path("src"))
        );
        assert_eq!(h.tree()[0], "src<*", "каталог раскрыт");
        press_key(h, "Enter");
        assert!(name_error(h).is_some(), "без имени");
        enter_name(h, "../x");
        assert!(name_error(h).unwrap().contains("../x"));
        press_key(h, "Ctrl+A");
        h.type_in("c.txt");
        assert_eq!(name_error(h), None);
        press_key(h, "Enter");
        assert_eq!(name_error(h), Some("c.txt уже есть в этой директории"));
        press_key(h, "Left");
        assert!(name_error(h).is_some(), "курсор отказа не снимает");
        press_key(h, "Ctrl+A");
        enter_name(h, "x/y");
        assert!(h.see::<NameField>(&()).is_none());
        assert!(h.path("src/x/y").is_dir());
        select_row(h, "a.txt");
        h.start_new_folder();
        enter_name(h, "директория/");
        assert!(h.path("директория").is_dir());
        assert_eq!(h.focus(), TREE, "директория клавиш не уводит");
        assert!(
            h.tree().contains(&"директория>*".to_owned()),
            "{:?}",
            h.tree()
        );
        h.start_new_folder();
        press_key(h, "Esc");
        assert!(h.see::<NameField>(&()).is_none());
        assert_eq!(h.focus(), TREE);
    });
}

/// Нажатие вне поля имени закрывает его, а нажатие в самом поле ставит курсор.
#[test]
fn name_field_is_pointed_and_closed_by_a_press_past_it() {
    in_both_orders(FILES, |h| {
        h.open("b.txt", false);
        select_row(h, "a.txt");
        h.key("Shift+F6");
        let name_field = h.see::<NameField>(&()).unwrap();
        assert_eq!(
            (name_field.text.as_str(), name_field.selection),
            ("a.txt", Some((0, 1)))
        );
        let field = place_of(&h.exec, &NAME).unwrap();
        let field_start = Point {
            x: field.x + 7.0,
            y: field.y + 10.0,
        };
        h.exec.move_pointer(field_start);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.click_at(field_start, Button::Left);
        let name_field = h.see::<NameField>(&()).unwrap();
        assert_eq!((name_field.caret, name_field.selection), (Some(0), None));
        h.click_times(field_start, Button::Left, 3);
        assert_eq!(h.see::<NameField>(&()).unwrap().selection, Some((0, 5)));
        // Отдельное нажатие в конце имени: выделяет уже протяжка.
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        let (past_end, middle) = (
            Point {
                x: field.x + field.width - 2.0,
                ..field_start
            },
            Point {
                x: field_start.x + 18.0,
                ..field_start
            },
        );
        h.exec.press(past_end, Button::Left);
        assert_eq!(h.see::<NameField>(&()).unwrap().selection, None);
        h.exec.move_pointer(middle);
        h.exec.release(middle, Button::Left);
        let selection = h.see::<NameField>(&()).unwrap().selection;
        assert!(
            selection.is_some_and(|(start, end)| 0 < start && start < 5 && end == 5),
            "{selection:?}"
        );
        h.click_at(h.row("b.txt"), Button::Left);
        h.settle();
        assert!(h.see::<NameField>(&()).is_none());
        assert!(exists(h, "a.txt"));
        // Строка ввода поиска закрывает поле имени.
        select_row(h, "a.txt");
        h.key("Shift+F6");
        assert_eq!(h.focus(), NAME);
        h.key("Ctrl+F");
        assert!(h.see::<NameField>(&()).is_none(), "строка ввода одна");
    });
}

/// Прочитанное из буфера обмена вставляется только в то поле, которое просило вставку.
#[test]
fn pasted_name_goes_to_the_field_that_asked() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.copy_from_outside("имя.txt\nвторая");
        h.key("Shift+F6");
        h.key("Ctrl+A");
        press_key(h, "Ctrl+V");
        assert_eq!(h.see::<NameField>(&()).unwrap().text, "имя.txt");
        h.key("Ctrl+V");
        h.key("Esc");
        h.key("Shift+F6");
        h.settle();
        assert_eq!(h.see::<NameField>(&()).unwrap().text, "a.txt");
        press_key(h, "Ctrl+A");
        press_key(h, "Ctrl+X");
        assert_eq!(h.copied_text().as_deref(), Some("a.txt"));
        assert_eq!(h.see::<NameField>(&()).unwrap().text, "");
    });
}

/// Поле прокручивается вместе с деревом.
#[test]
fn name_field_rolls_with_the_tree() {
    in_long_list(|h| {
        select_row(h, "f14");
        h.key("Shift+F6");
        let field = place_of(&h.exec, &NAME).unwrap();
        let wheel_point = Point {
            x: 100.0,
            y: field.y + 80.0,
        };
        h.wheel(wheel_point, 1.0);
        assert_eq!(place_of(&h.exec, &NAME).unwrap().y, field.y, "доезд начат");
        h.wait(3000);
        assert_eq!(place_of(&h.exec, &NAME).unwrap().y, field.y - 72.0);
        assert_eq!(h.focus(), NAME);
        h.wheel(wheel_point, 9.0);
        h.wait(3000);
        // Поле ушло под шапку, и нажать на него там нельзя.
        let hidden_field = place_of(&h.exec, &NAME).unwrap();
        h.exec.move_pointer(Point {
            x: hidden_field.x + 5.0,
            y: hidden_field.y.max(60.0),
        });
        assert_ne!(h.exec.cursor_icon(), CursorIcon::Text);
        h.type_in("x");
        assert_eq!(h.see::<NameField>(&()).unwrap().text, "x");
    });
}

/// На поле, ушедшее под шапку панели, нельзя нажать.
#[test]
fn name_field_under_the_head_is_not_pressed() {
    in_long_list(|h| {
        select_row(h, "f14");
        h.key("Shift+F6");
        let tree = place_of(&h.exec, &TREE).unwrap();
        let field = place_of(&h.exec, &NAME).unwrap();
        let scroll_point = Point {
            x: 100.0,
            y: field.y + 80.0,
        };
        let field_center = |h: &Harness| {
            let field = place_of(&h.exec, &NAME).unwrap();

            Point {
                x: field.x + 5.0,
                y: field.y + field.height / 2.0,
            }
        };
        let mut scroll_step = -6.0;
        for _ in 0..200 {
            let y = field_center(h).y;
            if y < tree.y {
                break;
            }
            h.touch(scroll_point, Some((0.0, scroll_step)));
            h.wait(3000);
            if field_center(h).y > y {
                scroll_step = -scroll_step;
            }
        }
        let center = field_center(h);
        assert!(center.y < tree.y && center.y > 0.0, "{center:?} {tree:?}");
        h.exec.move_pointer(center);
        assert_ne!(h.exec.cursor_icon(), CursorIcon::Text);
    });
}

/// Просьба показать путь в дереве прежнего проекта не действует на дерево нового.
#[test]
fn shown_path_of_the_former_project_is_dropped() {
    in_both_orders(FILES, |h| {
        h.exec.send(LayoutMsg::TogglePanel);
        h.exec.send(FilesMsg::Reveal(h.path("src/in/d.txt")));
        h.exec.set_project(h.path("src"));
        h.settle();
        assert_eq!(h.tree(), ["in>", "c.txt"]);
    });
}

/// Проект сменился, пока фокус был у дерева: новое дерево знает, что фокус у него.
#[test]
fn tree_of_another_project_keeps_the_keys() {
    in_both_orders(FILES, |h| {
        press_key(h, "Alt+1");
        assert!(h.see::<FileTree>(&()).unwrap().has_focus);
        h.exec.set_project(h.path("src"));
        h.settle();
        assert!(h.see::<FileTree>(&()).unwrap().has_focus);
    });
}

/// Переименованный открытый файл сохраняет вкладку, правки и историю отмены.
#[test]
fn renamed_open_file_keeps_its_tab_and_edits() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        select_row(h, "a.txt");
        h.key("Shift+F6");
        enter_name(h, "z");
        assert!(exists(h, "z.txt") && !exists(h, "a.txt"));
        assert_eq!((h.text("z.txt"), h.is_dirty("z.txt")), ("xа".into(), true));
        assert_eq!(h.tree(), ["src>", "b.txt", "z.txt*"]);
        assert_eq!(h.questions(), 0, "переезд - не чужая перемена");
        h.click(&h.text_area("z.txt"), 0, 0);
        h.key("Ctrl+Z");
        assert!(!h.is_dirty("z.txt"));
        h.key("y");
        press_key(h, "Ctrl+S");
        assert_eq!(h.on_disk("z.txt"), "yа");
        // Прежнее имя просто закрывает поле, а занятое показывает отказ под ним.
        select_row(h, "z.txt");
        h.key("Shift+F6");
        press_key(h, "Enter");
        assert!(h.see::<NameField>(&()).is_none());
        h.key("Shift+F6");
        enter_name(h, "b");
        assert_eq!(name_error(h), Some("b.txt уже есть в этой директории"));
        assert_eq!(h.on_disk("b.txt"), "б");
    });
}

#[test]
fn renamed_folder_takes_its_tabs_and_open_folders_along() {
    in_both_orders(FILES, |h| {
        expand_folder(h, "src");
        expand_folder(h, "src/in");
        h.open("src/in/d.txt", false);
        h.open("src/c.txt", true);
        h.key("x");
        select_row(h, "src");
        h.key("Shift+F6");
        enter_name(h, "lib");
        let renamed_tree = ["lib<*", " in<", "  d.txt", " c.txt", "a.txt", "b.txt"];
        assert_eq!(h.tree(), renamed_tree);
        assert_eq!(h.text("lib/in/d.txt"), "г");
        assert!(h.is_dirty("lib/c.txt"));
        assert_eq!(h.tabs(), "*d.txt|!*c.txt");
        // Слежка идёт уже за новыми каталогами.
        h.change_on_disk("lib/in/d.txt", "извне");
        h.settle();
        assert_eq!(h.text("lib/in/d.txt"), "извне");
    });
}

/// При панике любого компонента, который меняет путь вслед за переименованием, целы и текст, и файл
/// на диске.
#[test]
fn text_survives_a_panic_of_anyone_who_follows_a_rename() {
    for component in [
        ComponentId::Texts,
        ComponentId::Panes,
        ComponentId::Files,
        ComponentId::History,
    ] {
        in_both_orders(FILES, |h| {
            h.open("a.txt", false);
            h.key("x");
            select_row(h, "a.txt");
            h.key("Shift+F6");
            h.type_in("z");
            h.key("Enter");
            let check_results = h.run_works();
            h.finish(check_results);
            let rename_results = h.run_works();
            h.panic_at(component, ComponentCall::OnEvent, 0);
            h.finish(rename_results);
            h.assert_panicked();
            h.settle();
            h.wait(20_000);
            h.settle();
            assert_eq!(h.on_disk("z.txt"), "а");
            let keeps_old_name = component == ComponentId::Texts;
            let (open_name, closed_name) = if keeps_old_name {
                ("a.txt", "z.txt")
            } else {
                ("z.txt", "a.txt")
            };
            assert_eq!(
                (h.text(open_name), h.is_dirty(open_name)),
                ("xа".into(), true),
                "{component:?}"
            );
            assert_eq!(h.text(closed_name), "<закрыт>");
            assert_eq!(
                h.questions(),
                usize::from(keeps_old_name),
                "файла под прежним именем нет"
            );
        });
    }
}

/// `FileOps` запаниковал, получив итог переименования: файл на диске остаётся переименованным,
/// набранное в тексте не теряется.
#[test]
fn panic_on_the_result_of_a_rename_loses_nothing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        select_row(h, "a.txt");
        h.key("Shift+F6");
        h.type_in("z");
        h.key("Enter");
        let check_results = h.run_works();
        h.finish(check_results);
        let rename_results = h.run_works();
        h.panic_at(ComponentId::FileOps, ComponentCall::Handle, 0);
        h.finish(rename_results);
        h.assert_panicked();
        h.settle();
        assert!(h.see::<NameField>(&()).is_none());
        assert_eq!((h.text("a.txt"), h.is_dirty("a.txt")), ("xа".into(), true));
        assert_eq!(h.on_disk("z.txt"), "а");
        h.watched(&["a.txt", "z.txt"]);
        h.settle();
        assert_eq!(h.questions(), 1, "файл удалён, правки целы");
    });
}

#[test]
fn trash_asks_and_takes_the_clean_tabs_away() {
    in_both_orders(FILES, |h| {
        h.open("src/c.txt", false);
        h.open("b.txt", false);
        select_row(h, "src");
        h.key("Delete");
        assert!(h.title().is_some());
        h.key("Esc");
        assert!(h.title().is_none());
        assert!(exists(h, "src/c.txt"));
        h.key("Delete");
        press_key(h, "Enter");
        assert!(!exists(h, "src"));
        assert_eq!(h.tabs(), "!*b.txt|");
        assert_eq!(h.tree(), ["a.txt", "b.txt"]);
        press_key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("src/in/d.txt"), "г");
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        press_key(h, "Ctrl+Shift+Z");
        assert!(!exists(h, "src"));
    });
}

/// В удаляемой директории есть несохранённые правки: вопрос об удалении не задаётся, файл остаётся.
#[test]
fn unsaved_edits_are_never_thrown_away() {
    in_both_orders(FILES, |h| {
        h.open("src/c.txt", false);
        h.key("x");
        select_row(h, "src");
        press_key(h, "Delete");
        assert!(h.title().is_none());
        assert_eq!(
            notice_text(h),
            Some("в \"src\" несохранённые правки: сначала сохраните или закройте вкладку")
        );
        assert!(exists(h, "src/c.txt"));
    });
}

/// Правки набраны, пока файл переносился в корзину: текст остаётся открытым.
#[test]
fn edits_typed_while_the_file_goes_to_the_trash_stay() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", false);
        select_row(h, "a.txt");
        h.key("Delete");
        h.key("Enter");
        let trash_results = h.run_works();
        h.click_at(h.tab("a.txt"), Button::Left);
        h.key("x");
        h.finish(trash_results);
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!((h.text("a.txt"), h.is_dirty("a.txt")), ("xа".into(), true));
        assert_eq!(h.questions(), 1);
        assert!(!exists(h, "a.txt"));
    });
}

#[test]
fn refused_trash_leaves_everything() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        select_row(h, "a.txt");
        h.no_bin(true);
        h.key("Delete");
        press_key(h, "Enter");
        assert!(notice_text(h).unwrap().ends_with("не попал в корзину"));
        assert!(exists(h, "a.txt"));
        assert_eq!(h.text("a.txt"), "а");
        press_key(h, "Ctrl+Z");
        assert_eq!(notice_text(h), Some("в дереве отменять нечего"));
    });
}

/// Файл в корзине, но вернуть его оттуда редактор не сможет: об этом сказано сразу.
#[test]
fn trash_without_labels_warns_that_undo_is_impossible() {
    in_both_orders(FILES, |h| {
        h.hide_trash_ids();
        select_row(h, "a.txt");
        h.key("Delete");
        press_key(h, "Enter");
        assert!(!exists(h, "a.txt"));
        assert_eq!(
            notice_text(h),
            Some("a.txt в корзине, но отмена вернуть его не сможет")
        );
    });
}

/// Один файл удалён без возможности отмены, а другой остался: сказано о том и о другом.
#[test]
fn trash_tells_both_of_the_refusal_and_of_the_lost_undo() {
    in_both_orders(FILES, |h| {
        h.hide_trash_ids();
        select_row(h, "a.txt");
        h.key("Shift+Down");
        h.key("Delete");
        std::fs::remove_file(h.path("b.txt")).unwrap();
        press_key(h, "Enter");
        assert!(!exists(h, "a.txt"));
        let text = notice_text(h).unwrap();
        assert!(
            text.starts_with("a.txt в корзине, но отмена вернуть его не сможет: "),
            "{text}"
        );
    });
}

/// Возвращённые из корзины файлы вкладок не открывают: до удаления их не было.
#[test]
fn restored_files_are_not_opened() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.key("Shift+Down");
        h.key("Delete");
        press_key(h, "Enter");
        assert!(!exists(h, "a.txt") && !exists(h, "b.txt"));
        press_key(h, "Ctrl+Z");
        assert!(exists(h, "a.txt") && exists(h, "b.txt"));
        assert_eq!(
            (h.text("a.txt"), h.text("b.txt")),
            ("<закрыт>".into(), "<закрыт>".into())
        );
    });
}

#[test]
fn cut_and_copied_are_pasted_into_the_selected_folder() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        select_row(h, "a.txt");
        press_key(h, "Ctrl+V");
        assert!(
            notice_text(h).unwrap().contains("Ctrl+C"),
            "вставлять нечего"
        );
        press_key(h, "Ctrl+X");
        let clipboard = h.see::<FileClipboard>(&()).unwrap();
        assert!(clipboard.is_cut && clipboard.paths == [h.path("a.txt")]);
        select_row(h, "src");
        press_key(h, "Ctrl+V");
        assert!(h.see::<FileClipboard>(&()).is_none());
        assert_eq!(h.text("src/a.txt"), "а", "вкладка едет за файлом");
        assert!(!exists(h, "a.txt"));
        // Директорию нельзя вставить в неё саму.
        select_row(h, "src");
        press_key(h, "Ctrl+C");
        press_key(h, "Ctrl+V");
        assert_eq!(
            notice_text(h),
            Some("директорию нельзя скопировать в неё саму")
        );
        select_row(h, "b.txt");
        press_key(h, "Ctrl+V");
        assert_eq!(h.on_disk("src копия/in/d.txt"), "г");
        assert!(
            h.tree().contains(&"src копия>*".to_owned()),
            "{:?}",
            h.tree()
        );
    });
}

/// Вставки идут подряд, не дожидаясь чтения каталога. Место вставки определяет видимый выбор, а он
/// переходит на копию только тогда, когда она появилась в дереве.
#[test]
fn third_paste_goes_beside_the_second() {
    in_both_orders(FILES, |h| {
        expand_folder(h, "src");
        select_row(h, "src/c.txt");
        h.key("Ctrl+C");
        for _ in 0..3 {
            h.key("Ctrl+V");
            for _ in 0..2 {
                let finished_works = h.run_works();
                h.finish(finished_works);
            }
        }
        h.settle();
        let copies = [
            "c копия 2.txt",
            "c копия 3.txt",
            "c копия.txt",
            "c.txt",
            "in",
        ];
        assert_eq!(sorted_names(h, "src"), copies);
        assert_eq!(sorted_names(h, ""), ["a.txt", "b.txt", "src"]);
        assert!(h.tree().contains(&" c копия 3.txt*".to_owned()));
    });
}

/// Строка, которую пользователь выбрал, пока копия ещё не видна, остаётся выбранной.
#[test]
fn choice_made_meanwhile_is_not_taken_by_the_copy() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.key("Ctrl+C");
        h.key("Ctrl+V");
        for _ in 0..2 {
            let finished_works = h.run_works();
            h.finish(finished_works);
        }
        h.key("Home");
        h.settle();
        assert_eq!(h.tree(), ["src>*", "a копия.txt", "a.txt", "b.txt"]);
    });
}

/// Вставляет `a.txt` и `b.txt` в `src`, где уже есть файлы с такими именами.
fn paste_over_same_names(h: &mut Harness) {
    for name in ["src/a.txt", "src/b.txt"] {
        fs::write(h.path(name), "прежний").unwrap();
    }
    select_row(h, "a.txt");
    h.key("Shift+Down");
    h.key("Ctrl+X");
    select_row(h, "src");
    press_key(h, "Ctrl+V");
    assert!(h.title().is_some());
}

#[test]
fn taken_places_are_asked_about_one_by_one_or_at_once() {
    in_both_orders(FILES, |h| {
        paste_over_same_names(h);
        // Выбрана кнопка "Оставить оба", слева от неё - "Пропустить", ещё левее - "Заменить".
        h.key("Left");
        press_key(h, "Enter");
        assert!(h.title().is_some(), "о втором - тоже вопрос");
        press_key(h, "Enter");
        assert_eq!(h.on_disk("a.txt"), "а", "пропущен");
        assert_eq!(h.on_disk("src/b копия.txt"), "б");
        assert_eq!(h.on_disk("src/b.txt"), "прежний");
    });
    in_both_orders(FILES, |h| {
        paste_over_same_names(h);
        for key in ["Tab", "Space", "Tab", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert!(h.title().is_none(), "ответ обо всех");
        assert_eq!(
            (h.on_disk("src/a.txt"), h.on_disk("src/b.txt")),
            ("а".into(), "б".into())
        );
        // Заменённый файл лежит в корзине, и отмена возвращает его тоже.
        press_key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("src/a.txt"), "прежний");
        assert_eq!(h.on_disk("a.txt"), "а");
    });
    in_both_orders(FILES, |h| {
        paste_over_same_names(h);
        press_key(h, "Esc");
        assert!(h.title().is_none(), "о втором не спрошено");
        assert_eq!(
            sorted_names(h, ""),
            ["a.txt", "b.txt", "src"],
            "отменён весь"
        );
        assert_eq!(h.on_disk("src/a.txt"), "прежний");
    });
}

/// Файл с несохранёнными правками не заменяется. Если правок нет, вкладку заменённого файла
/// занимает перенесённый.
#[test]
fn moved_file_never_replaces_unsaved_edits() {
    in_both_orders(FILES, |h| {
        fs::write(h.path("src/a.txt"), "прежний").unwrap();
        h.open("src/a.txt", false);
        h.key("x");
        select_row(h, "a.txt");
        h.key("Ctrl+X");
        select_row(h, "src");
        press_key(h, "Ctrl+V");
        for key in ["Left", "Left", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert!(notice_text(h).unwrap().contains("несохранённые правки"));
        assert_eq!(h.text("src/a.txt"), "xпрежний");
        assert_eq!(
            (h.on_disk("a.txt"), h.on_disk("src/a.txt")),
            ("а".into(), "прежний".into())
        );
        h.click(&h.text_area("src/a.txt"), 0, 0);
        h.key("Ctrl+Z");
        h.open("a.txt", false);
        select_row(h, "a.txt");
        h.key("Ctrl+X");
        select_row(h, "src");
        press_key(h, "Ctrl+V");
        for key in ["Left", "Left", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert_eq!(h.tabs(), "!*a.txt|");
        assert_eq!(h.text("src/a.txt"), "а");
    });
}

/// Правки набраны в тексте файла, который уже заменяют: оба текста целы.
#[test]
fn edits_typed_while_the_place_is_taken_stay() {
    in_both_orders(FILES, |h| {
        fs::write(h.path("src/a.txt"), "прежний").unwrap();
        h.open("a.txt", false);
        h.open("src/a.txt", false);
        select_row(h, "a.txt");
        h.key("Ctrl+X");
        select_row(h, "src");
        press_key(h, "Ctrl+V");
        for key in ["Left", "Left", "Enter"] {
            h.key(key);
        }
        let move_results = h.run_works();
        h.click(&h.text_area("src/a.txt"), 0, 0);
        h.key("x");
        h.finish(move_results);
        h.settle();
        assert_eq!(
            (h.text("src/a.txt"), h.is_dirty("src/a.txt")),
            ("xпрежний".into(), true)
        );
        assert_eq!(h.text("a.txt"), "а");
    });
}

/// Перенос отказал посередине: перенесённые раньше файлы остаются на новом месте и возвращаются
/// отменой, остальные не тронуты.
#[test]
fn refusal_in_the_middle_keeps_what_is_done_and_what_is_not() {
    in_both_orders(FILES, |h| {
        h.open("b.txt", false);
        select_row(h, "a.txt");
        h.key("Shift+Down");
        h.key("Ctrl+X");
        select_row(h, "src");
        h.key("Ctrl+V");
        let check_results = h.run_works();
        h.finish(check_results);
        // Имя второго файла заняли уже после проверки.
        fs::write(h.path("src/b.txt"), "чужой").unwrap();
        h.settle();
        assert_eq!(notice_text(h), Some("b.txt уже есть в этой директории"));
        assert_eq!(h.on_disk("src/a.txt"), "а");
        assert_eq!(
            (h.on_disk("b.txt"), h.on_disk("src/b.txt")),
            ("б".into(), "чужой".into())
        );
        assert_eq!(h.text("b.txt"), "б");
        select_row(h, "b.txt");
        press_key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("a.txt"), "а");
        assert!(!exists(h, "src/a.txt"));
    });
}

/// Имя занято директорией, в которой лежит сама переносимая: замена унесла бы в корзину и её.
#[test]
fn folder_with_the_moved_inside_is_not_replaced() {
    in_both_orders(&[("in/in/x.txt", "х")], |h| {
        expand_folder(h, "in");
        select_row(h, "in/in");
        h.key("Ctrl+X");
        let tree = place_of(&h.exec, &TREE).unwrap();
        let root_point = Point {
            x: tree.x + 50.0,
            y: tree.y + tree.height - 40.0,
        };
        h.key("Esc");
        h.drag_row("in/in", root_point);
        h.settle();
        assert!(h.title().is_some());
        for key in ["Left", "Left", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert_eq!(h.on_disk("in/in/x.txt"), "х");
        assert!(notice_text(h).is_some());
    });
}

#[test]
fn undo_goes_back_and_forth_and_waits_for_itself() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        select_row(h, "a.txt");
        h.key("Ctrl+X");
        select_row(h, "src");
        press_key(h, "Ctrl+V");
        h.key("Ctrl+Z");
        h.key("Ctrl+Z");
        assert_eq!(notice_text(h), Some("прошлая отмена ещё идёт"));
        h.settle();
        assert_eq!(
            (h.text("a.txt"), notice_text(h)),
            ("а".into(), Some("отменено: перенос a.txt"))
        );
        press_key(h, "Ctrl+Shift+Z");
        assert_eq!(h.text("src/a.txt"), "а");
        // Имя с тех пор занято: отмена ничего не меняет, но её можно повторить.
        fs::write(h.path("a.txt"), "новый").unwrap();
        press_key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("a.txt"), "новый");
        assert_eq!(h.on_disk("src/a.txt"), "а");
        fs::remove_file(h.path("a.txt")).unwrap();
        press_key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("a.txt"), "а");
        press_key(h, "Ctrl+Z");
        assert_eq!(notice_text(h), Some("в дереве отменять нечего"));
    });
}

/// Отмена копирования не убирает копию, которую правили во вкладке или на диске.
#[test]
fn undo_of_a_copy_spares_the_changed_one() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.key("Ctrl+C");
        press_key(h, "Ctrl+V");
        h.open("a копия.txt", false);
        h.key("x");
        select_row(h, "src");
        press_key(h, "Ctrl+Z");
        assert!(notice_text(h).unwrap().contains("несохранённые правки"));
        assert!(exists(h, "a копия.txt"));
        h.close("a копия.txt");
        for key in ["Right", "Enter"] {
            h.key(key);
        }
        h.settle();
        fs::write(h.path("a копия.txt"), "изменён").unwrap();
        select_row(h, "src");
        press_key(h, "Ctrl+Z");
        let refusal = "не отменено: копирование a.txt: a копия.txt изменён с тех пор";
        assert_eq!(notice_text(h), Some(refusal));
        fs::write(h.path("a копия.txt"), "изменён").unwrap();
        assert!(exists(h, "a копия.txt"));
    });
}

/// Работа отмены запаниковала: запись остаётся в истории, и отмену можно повторить.
#[test]
fn undo_lost_with_its_thread_can_be_done_again() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.key("Delete");
        press_key(h, "Enter");
        h.make_bin_panic(true);
        press_key(h, "Ctrl+Z");
        assert!(notice_text(h).is_some());
        h.make_bin_panic(false);
        press_key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("a.txt"), "а");
    });
}

#[test]
fn dragged_rows_land_in_the_folder_under_the_pointer() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        let drop_target = |h: &Harness| h.see::<FileTree>(&()).unwrap().drop_target.clone();
        h.exec.press(h.row("a.txt"), Button::Left);
        h.exec.move_pointer(h.row("b.txt"));
        assert_eq!(drop_target(h), None, "файл там и лежит");
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        let folder_point = h.row("src");
        h.exec.move_pointer(folder_point);
        assert_eq!(drop_target(h), Some(h.path("src")));
        // Директория под указателем раскрывается через паузу.
        h.wait(500);
        assert_eq!(h.tree()[0], "src>");
        h.wait(200);
        h.settle();
        assert_eq!(h.tree()[0], "src<");
        h.exec.release(folder_point, Button::Left);
        h.settle();
        assert_eq!(drop_target(h), None);
        assert_eq!(
            (h.text("src/a.txt"), h.is_dirty("src/a.txt")),
            ("xа".into(), true)
        );
        assert!(!exists(h, "a.txt"));
        // Остальная часть панели - корень проекта, а с Ctrl файл копируется.
        let tree = place_of(&h.exec, &TREE).unwrap();
        let root_point = Point {
            x: tree.x + 50.0,
            y: tree.y + tree.height - 40.0,
        };
        h.hold("Ctrl");
        h.hold("");
        h.exec.press(h.row("src/c.txt"), Button::Left);
        h.exec.move_pointer(root_point);
        h.hold("Ctrl");
        h.exec.release(root_point, Button::Left);
        h.hold("");
        h.settle();
        assert!(exists(h, "c.txt") && exists(h, "src/c.txt"));
        // Вне панели бросить файл некуда.
        let outside_point = Point {
            x: 600.0,
            ..root_point
        };
        h.drag_row("b.txt", outside_point);
        h.settle();
        assert!(exists(h, "b.txt"));
        h.drag_row("src/in", outside_point);
        h.settle();
        assert!(exists(h, "src/in") && !exists(h, "in"), "и вложенное");
    });
}

#[test]
fn several_are_dragged_together_and_esc_puts_them_back() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.key("Shift+Down");
        h.exec.press(h.row("b.txt"), Button::Left);
        assert_eq!(h.see::<FileTree>(&()).unwrap().marked_count, 2);
        h.exec.move_pointer(h.row("src"));
        h.key("Esc");
        h.exec.release(h.row("src"), Button::Left);
        h.settle();
        assert_eq!(sorted_names(h, "src"), ["c.txt", "in"]);
        assert_eq!(h.see::<FileTree>(&()).unwrap().drop_target, None);
        let folder_point = h.row("src");
        h.drag_row("b.txt", folder_point);
        h.settle();
        assert_eq!(sorted_names(h, "src"), ["a.txt", "b.txt", "c.txt", "in"]);
        // После простого нажатия на одну из выделенных строк остаётся выбрана только она.
        h.key("Ctrl+A");
        h.click_at(h.row("src"), Button::Left);
        assert_eq!(h.see::<FileTree>(&()).unwrap().marked_count, 1);
    });
}

#[test]
fn tree_rolls_while_rows_are_held_at_its_edge() {
    in_long_list(|h| {
        let tree = place_of(&h.exec, &TREE).unwrap();
        let bottom_edge = Point {
            x: tree.x + 50.0,
            y: tree.y + tree.height - 2.0,
        };
        h.exec.press(h.row("f10"), Button::Left);
        h.exec.move_pointer(bottom_edge);
        assert_eq!(tree_top(h), 0.0);
        for _ in 0..10 {
            h.wait(20);
        }
        let scrolled_top = tree_top(h);
        assert!(scrolled_top > 0.5, "{scrolled_top}");
        h.exec.move_pointer(Point {
            y: tree.y + tree.height / 2.0,
            ..bottom_edge
        });
        for _ in 0..5 {
            h.wait(20);
        }
        assert_eq!(tree_top(h), scrolled_top, "в середине стоит");
        h.exec.pointer_left();
        assert_eq!(h.see::<FileTree>(&()).unwrap().drop_target, None);
    });
}

/// Слежка идёт за раскрытыми каталогами и каталогами открытых файлов, поэтому изменения глубже
/// корня замечаются сразу.
#[test]
fn change_below_the_root_is_noticed_at_once() {
    in_both_orders(FILES, |h| {
        fs::write(h.path("src/раз.txt"), "").unwrap();
        h.watched(&["src/раз.txt"]);
        h.settle();
        expand_folder(h, "src");
        let folders: Vec<_> = h
            .see::<ExpandedFolders>(&())
            .unwrap()
            .iter()
            .cloned()
            .collect();
        assert_eq!(folders, [h.path("src")]);
        fs::write(h.path("src/два.txt"), "").unwrap();
        h.watched(&["src/два.txt"]);
        h.settle();
        assert!(h.tree().contains(&" два.txt".to_owned()), "{:?}", h.tree());
        // Файл открыт, а его каталог свёрнут.
        h.open("src/in/d.txt", false);
        h.click_row("src");
        h.change_on_disk("src/in/d.txt", "извне");
        h.settle();
        assert_eq!(h.text("src/in/d.txt"), "извне");
        // Файл закрыт, и следить за его каталогом больше незачем.
        let watched_count = h.watched_dir_count();
        h.close("src/in/d.txt");
        h.settle();
        assert_eq!(h.watched_dir_count(), watched_count - 1);
        // Удалённый каталог исчезает из дерева вместе со своими строками.
        expand_folder(h, "src");
        fs::remove_dir_all(h.path("src")).unwrap();
        h.watched(&["src"]);
        h.settle();
        assert_eq!(h.tree(), ["a.txt", "b.txt"]);
        assert_eq!(h.watched_dir_count(), 1 + SETTINGS_DIRS);
    });
}

/// Если файл только переписан, каталог не перечитывается, а после потери событий перечитываются все
/// показанные каталоги.
#[test]
fn folders_are_read_again_only_when_their_names_could_change() {
    in_both_orders(FILES, |h| {
        expand_folder(h, "src");
        h.listed();
        h.watched_as(&[("a.txt", false)]);
        h.settle();
        assert!(h.listed().is_empty());
        h.watched_as(&[("a.txt", true)]);
        h.settle();
        assert_eq!(h.listed(), [h.path("")]);
        h.watch_lost();
        h.settle();
        h.wait(1);
        h.settle();
        let mut listed = h.listed();
        // О потере узнаёт каждая подписка, и каталог бывает перечитан не раз.
        listed.sort();
        listed.dedup();
        assert_eq!(listed, [h.path(""), h.path("src")]);
        fs::write(h.path("new"), "").unwrap();
        h.return_to_window();
        h.settle();
        assert!(h.tree().contains(&"new".to_owned()));
    });
}

#[test]
fn other_project_starts_its_own_tree() {
    in_both_orders(FILES, |h| {
        expand_folder(h, "src");
        press_key(h, "Alt+1");
        assert_eq!(panel_share(h), 0.0);
        let root = h.path("src");
        h.exec.set_project(root.clone());
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.tree(), ["in>", "c.txt"]);
        assert!(panel_share(h) > 0.0);
        assert_eq!(h.watched_dir_count(), 1 + SETTINGS_DIRS);
    });
}

/// Список другого компонента встаёт на место дерева и берёт фокус, а потом дерево возвращается.
#[test]
fn list_of_another_owner_takes_the_place_of_the_tree() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(LayoutMsg::TogglePanel);
        let show_list = |names: &[&str]| {
            ObserverProbeMsg::ShowFileList(names.iter().map(|it| it.to_string()).collect())
        };
        h.exec.send(show_list(&["a.txt", "b.txt"]));
        let list_area = panel_list_area(ComponentId::ObserverProbe);
        assert!(panel_share(h) > 0.0, "панель показана");
        assert_eq!(h.focus(), list_area);
        assert!(h.is_visible(&list_area) && !h.is_visible(&TREE));
        let panel_texts: Vec<String> = h.rows(&PANEL).into_iter().map(|(_, text)| text).collect();
        assert_eq!(panel_texts[..2], ["Файлы", "Недавние"]);
        // Alt+1 прячет панель вместе со списком и так же возвращает.
        h.key("Alt+1");
        assert_eq!(h.focus(), h.text_area("a.txt"));
        h.key("Alt+1");
        assert_eq!(h.focus(), list_area);
        // Когда список обновился, фокус остаётся, где был.
        h.click(&h.text_area("a.txt"), 0, 0);
        h.exec.send(show_list(&["одна"]));
        assert_eq!(h.focus(), h.text_area("a.txt"));
        h.click_label(&PANEL, "Файлы");
        assert!(h.is_visible(&TREE) && !h.is_visible(&list_area));
        assert_eq!(h.focus(), h.text_area("a.txt"));
        h.exec.send(show_list(&["a.txt", "b.txt"]));
        press_key(h, "Down");
        press_key(h, "Enter");
        assert_eq!(
            shown_file_name(h).as_deref(),
            Some("b.txt"),
            "клавиши - владельцу"
        );
        assert!(h.is_visible(&list_area), "список остаётся");
        h.key("Alt+1");
        h.key("Esc");
        assert!(h.is_visible(&TREE));
        assert_eq!(h.focus(), h.text_area("b.txt"), "клавиши - редактору");
        // Просьба показать путь сама возвращает дерево.
        h.exec.send(show_list(&["снова"]));
        h.exec.send(FilesMsg::Reveal(h.path("src/c.txt")));
        h.settle();
        assert!(h.is_visible(&TREE));
    });
}

#[test]
fn panicked_tree_keeps_its_rows_and_drops_what_it_dragged() {
    in_both_orders(FILES, |h| {
        expand_folder(h, "src");
        h.exec.press(h.row("a.txt"), Button::Left);
        h.exec.move_pointer(h.row("src"));
        h.exec.panic_component(ComponentId::Files);
        h.exec.release(h.row("src"), Button::Left);
        h.settle();
        assert!(exists(h, "a.txt"));
        assert_eq!(h.tree().len(), 5);
        select_row(h, "a.txt");
        h.key("Ctrl+C");
        h.key("Shift+F6");
        h.exec.panic_component(ComponentId::FileOps);
        assert!(h.see::<NameField>(&()).is_none());
        assert!(
            h.see::<FileClipboard>(&()).is_some(),
            "запомненное остаётся"
        );
        press_key(h, "Ctrl+V");
        assert!(exists(h, "a копия.txt"));
        // Три паники подряд закрыли бы редактор.
        h.advance_and_wake(PANIC_WINDOW);
        h.exec.panic_component(ComponentId::FileOps);
        press_key(h, "Ctrl+Z");
        assert!(
            !exists(h, "a копия.txt"),
            "история - тоже: {:?}",
            notice_text(h)
        );
    });
}

/// Запись правок началась до переименования: правки оказываются в файле с новым именем.
#[test]
fn save_in_progress_does_not_lose_the_edits_of_a_moved_file() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+S");
        select_row(h, "a.txt");
        h.key("Shift+F6");
        h.type_in("z");
        assert!(h.see::<PendingWrite>(&h.path("a.txt")).is_some());
        h.key("Enter");
        h.settle();
        assert_eq!(h.on_disk("z.txt"), "xа");
        assert!(h.see::<PendingWrite>(&h.path("a.txt")).is_none());
        assert_eq!(
            h.see::<Text>(&h.path("z.txt")).unwrap().snapshot.text(),
            "xа"
        );
        assert!(!Path::new(&h.path("a.txt")).exists());
    });
}

/// Нажатие с Ctrl выделяет строку, а повторное снимает выделение; файл при этом не открывается.
#[test]
fn ctrl_marks_and_a_second_ctrl_takes_the_mark_off() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.exec.modifiers(mods("Ctrl"));
        h.click_at(h.row("b.txt"), Button::Left);
        h.click_at(h.row("a.txt"), Button::Left);
        h.exec.modifiers(mods(""));
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt*"]);
        assert_eq!(shown_file_name(h), None, "отметка файла не открывает");
        assert!(h.is_visible(&EDITOR));
    });
}

/// Поле имени новой директории в пустой директории внизу длинного дерева видно и после чтения директории, а
/// ошибка переименования последней строки - сразу под полем.
#[test]
fn name_field_and_its_error_at_the_bottom_are_in_sight() {
    let names: Vec<String> = (10..60).map(|it| format!("f{it}")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "")).collect();
    let is_in_sight = |h: &Harness, bottom: f64| {
        let tree = place_of(&h.exec, &TREE).unwrap();

        bottom > tree.y && bottom <= tree.y + tree.height + 0.5
    };
    in_both_orders(&files, |h| {
        press_key(h, "Alt+1");
        press_key(h, "End");
        press_key(h, "Shift+F6");
        enter_name(h, "..");
        let error = name_error(h).expect("имя отвергнуто").to_owned();
        let field = place_of(&h.exec, &NAME).unwrap();
        let rows = h.rows(&TREE);
        let (error_row, _) = (rows.iter().find(|(_, text)| *text == error))
            .unwrap_or_else(|| panic!("{error}: {rows:?}"));
        assert!(error_row.y >= field.y + field.height, "{error_row:?}");
        assert!(
            is_in_sight(h, error_row.y + error_row.height),
            "{error_row:?}"
        );
    });
    // Директория стоит в дереве последней, когда она в нём одна.
    in_both_orders(&[], |h| {
        let deep_path = (0..40).fold(h.path(""), |dir, _| dir.join("п"));
        fs::create_dir_all(&deep_path).unwrap();
        h.watched(&["п"]);
        h.settle();
        press_key(h, "Alt+1");
        press_key(h, "Home");
        for _ in 0..40 {
            press_key(h, "Right");
            press_key(h, "Down");
        }
        assert!(h.see::<FileTree>(&()).unwrap().count >= 40);
        h.start_new_folder();
        let field = place_of(&h.exec, &NAME).unwrap();
        assert!(is_in_sight(h, field.y + field.height), "{field:?}");
    });
}

/// Имя, в котором не все знаки видны: Enter без правки оставляет его прежним, записи знаков в новое
/// имя не попадают, а целиком набранное имя принимается.
#[test]
fn name_with_invisible_signs_is_not_spoiled_by_a_rename() {
    use std::os::unix::ffi::OsStrExt;
    for old_name in [&b"\xff.txt"[..], b"a\nb.txt"] {
        let old_name = std::ffi::OsStr::from_bytes(old_name);
        in_both_orders(&[], |h| {
            fs::write(h.path("").join(old_name), "текст").unwrap();
            h.watched(&["\u{fffd}.txt"]);
            h.return_to_window();
            h.settle();
            let is_there = |h: &Harness| h.path("").join(old_name).exists();
            press_key(h, "Alt+1");
            press_key(h, "Home");
            press_key(h, "Shift+F6");
            press_key(h, "Enter");
            assert!(is_there(h) && h.see::<NameField>(&()).is_none());
            press_key(h, "Shift+F6");
            h.key("End");
            enter_name(h, "2");
            assert_eq!(name_error(h), Some(t(UiText::NameHasEscapes)));
            assert!(is_there(h));
            h.key("Ctrl+A");
            enter_name(h, "новое.txt");
            assert!(exists(h, "новое.txt") && !is_there(h));
        });
    }
}

/// `FileOps` запаниковал, пока отмена идёт на диске: вторая рядом с ней не начинается, а итог первой
/// попадает в историю.
#[test]
fn undo_stays_the_only_one_after_a_panic() {
    in_both_orders(FILES, |h| {
        for name in ["a.txt", "b.txt"] {
            select_row(h, name);
            h.key("Delete");
            press_key(h, "Enter");
        }
        h.key("Ctrl+Z");
        h.exec.panic_component(ComponentId::FileOps);
        h.key("Ctrl+Z");
        assert_eq!(notice_text(h), Some("прошлая отмена ещё идёт"));
        h.settle();
        assert_eq!((exists(h, "a.txt"), exists(h, "b.txt")), (false, true));
        press_key(h, "Ctrl+Z");
        assert!(exists(h, "a.txt"));
        press_key(h, "Ctrl+Shift+Z");
        press_key(h, "Ctrl+Shift+Z");
        assert_eq!((exists(h, "a.txt"), exists(h, "b.txt")), (false, false));
    });
}

/// `Files` запаниковал, пока читал раскрытую директорию: она прочитана снова, а не осталась пустой.
#[test]
fn folder_read_during_a_panic_is_read_again() {
    in_both_orders(FILES, |h| {
        let at = h.row("src");
        h.click_at(at, Button::Left);
        h.exec.panic_component(ComponentId::Files);
        h.settle();
        assert!(
            h.tree().iter().any(|row| row.contains("c.txt")),
            "{:?}",
            h.tree()
        );
    });
}

/// Отмечено несколько файлов: один вопрос, в корзину уходят все, и возвращает их одна отмена.
#[test]
fn marked_files_go_to_the_trash_together() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        expand_folder(h, "src");
        h.settle();
        select_row(h, "src/c.txt");
        h.key("Shift+Down");
        h.key("Shift+Down");
        press_key(h, "Delete");
        assert!(h.title().is_some());
        press_key(h, "Enter");
        assert!(h.title().is_none(), "вопрос один");
        assert!(exists(h, "src"));
        for name in ["src/c.txt", "a.txt", "b.txt"] {
            assert!(!exists(h, name), "{name}");
        }
        press_key(h, "Ctrl+Z");
        for (name, text) in [("src/c.txt", "в"), ("a.txt", "а"), ("b.txt", "б")] {
            assert_eq!(h.on_disk(name), text);
        }
        // Каталог, отмеченный вместе со своим содержимым, убирается один раз.
        select_row(h, "src");
        h.key("Shift+Down");
        h.key("Shift+Down");
        h.key("Shift+Down");
        press_key(h, "Delete");
        press_key(h, "Enter");
        assert!(!exists(h, "src"));
        press_key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("src/in/d.txt"), "г");
    });
}

/// Вставить вырезанное не вышло: оно остаётся вырезанным и вставляется в другое место.
#[test]
fn refused_paste_keeps_what_was_cut() {
    in_both_orders(FILES, |h| {
        select_row(h, "src");
        press_key(h, "Ctrl+X");
        press_key(h, "Ctrl+V");
        assert!(
            notice_text(h).is_some(),
            "директорию нельзя вставить в неё саму"
        );
        assert!(h.see::<FileClipboard>(&()).is_some());
        paste_over_same_names(h);
        press_key(h, "Esc");
        let clipboard = h.see::<FileClipboard>(&()).unwrap();
        assert_eq!(clipboard.paths, [h.path("a.txt"), h.path("b.txt")]);
        press_key(h, "Ctrl+V");
        press_key(h, "Enter");
        press_key(h, "Enter");
        assert!(exists(h, "src/a копия.txt") && !exists(h, "a.txt"));
        assert!(h.see::<FileClipboard>(&()).is_none());
    });
}
