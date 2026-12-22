//! Дерево файлов и действия с файлами.

use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use pepe_lib::editor::blink::BLINK_INTERVAL;

use super::{
    harness::{Harness, in_both_orders, mods},
    probes::ObserverProbeMsg,
};
use crate::{
    disk::view::PendingWrite,
    exec::{
        ComponentCall, ComponentId, PANIC_WINDOW,
        input::{Button, CursorIcon, KeyAction, TooltipText},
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
    layout::{msg::LayoutMsg, view::Split},
    panes::view::ShownFiles,
    popup::view::OpenMenu,
    texts::view::Text,
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "а"),
    ("b.txt", "б"),
    ("src/c.txt", "в"),
    ("src/in/d.txt", "г"),
];

/// Фокус у дерева, выбрана строка `name`.
fn at(h: &mut Harness, name: &str) {
    h.choose(name);
    assert_eq!(h.see::<FileTree>(&()).unwrap().marked, 1);
}

/// Каталог `name` раскрыт, фокус у дерева.
fn unfold(h: &mut Harness, name: &str) {
    h.click_row(name);
}

/// Клавиша и всё, что она начала.
fn key(h: &mut Harness, name: &str) {
    h.key(name);
    h.settle();
}

/// Имя `text` вместо выделенного, Enter.
fn name(h: &mut Harness, text: &str) {
    h.type_in(text);
    key(h, "Enter");
}

fn error(h: &Harness) -> Option<&str> {
    h.see::<NameField>(&())?.error.as_deref()
}

fn said(h: &Harness) -> Option<&str> {
    h.notice().map(|(text, _)| text)
}

fn split(h: &Harness) -> f32 {
    h.see::<Split>(&()).unwrap().panel
}

fn exists(h: &Harness, name: &str) -> bool {
    h.path(name).exists()
}

fn shown(h: &Harness) -> Option<String> {
    let path = h.see::<ShownFiles>(&()).unwrap().active()?;

    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// Имена каталога проекта по порядку.
fn names(h: &Harness, dir: &str) -> Vec<String> {
    let names = fs::read_dir(h.path(dir)).unwrap();
    let mut names: Vec<String> = names
        .map(|it| it.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();

    names
}

#[test]
fn click_unfolds_a_folder_and_opens_a_file() {
    in_both_orders(FILES, |h| {
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt"]);
        let at = h.row("src");
        h.exec.move_pointer(at);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_row("src");
        assert_eq!(h.tree(), ["src<*", " in>", " c.txt", "a.txt", "b.txt"]);
        assert_eq!(h.focus(), TREE);
        h.click_row("src/in");
        h.click_row("src/in/d.txt");
        assert_eq!(h.text("src/in/d.txt"), "г");
        assert_eq!(h.focus(), h.text_area("src/in/d.txt"));
        // Свёрнутый помнит раскрытое внутри.
        h.click_row("src");
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        h.click_row("src");
        let whole = ["src<*", " in<", "  d.txt", " c.txt", "a.txt", "b.txt"];
        assert_eq!(h.tree(), whole);
    });
}

/// Каталог свёрнут и раскрыт заново, пока читался; свёрнутый, пока читался, не раскрывается.
#[test]
fn late_listing_of_a_folded_folder_changes_nothing() {
    in_both_orders(FILES, |h| {
        h.click_at(h.row("src"), Button::Left);
        let first = h.run_works();
        h.click_at(h.row("src"), Button::Left);
        h.finish(first);
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        h.click_at(h.row("src"), Button::Left);
        let second = h.run_works();
        fs::write(h.path("src/new.txt"), "").unwrap();
        h.click_at(h.row("src"), Button::Left);
        h.click_at(h.row("src"), Button::Left);
        h.settle();
        h.finish(second);
        assert_eq!(h.tree().len(), 6, "{:?}", h.tree());
    });
}

#[test]
fn unreadable_folder_is_reported_only_when_asked_for() {
    in_both_orders(FILES, |h| {
        let closed = fs::Permissions::from_mode(0o000);
        let open = fs::metadata(h.path("src")).unwrap().permissions();
        fs::set_permissions(h.path("src"), closed).unwrap();
        h.click_row("src");
        fs::set_permissions(h.path("src"), open).unwrap();
        // У root прав хватает и так.
        if said(h).is_some() {
            assert!(
                said(h)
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
        assert!(said(h).is_some());
        assert_eq!(h.tree()[1], "упадёт<*");
    });
}

#[test]
fn keys_walk_the_tree() {
    in_both_orders(FILES, |h| {
        key(h, "Alt+1");
        assert_eq!((h.focus(), h.tree()[0].as_str()), (TREE, "src>"));
        key(h, "Down");
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"], "первая строка");
        key(h, "Right");
        assert_eq!(h.tree(), ["src<*", " in>", " c.txt", "a.txt", "b.txt"]);
        key(h, "Right");
        assert_eq!(h.tree()[1], " in>*");
        key(h, "Down");
        key(h, "Right");
        assert_eq!(h.tree()[2], " c.txt*", "файл не раскрыть");
        key(h, "Left");
        assert_eq!(h.tree()[0], "src<*", "к каталогу");
        key(h, "Left");
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        key(h, "Shift+Down");
        assert_eq!(h.tree(), ["src>*", "a.txt*", "b.txt"]);
        key(h, "Shift+Down");
        key(h, "Shift+Up");
        assert_eq!(h.tree(), ["src>*", "a.txt*", "b.txt"]);
        key(h, "End");
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt*"]);
        key(h, "Ctrl+A");
        assert_eq!(h.tree(), ["src>*", "a.txt*", "b.txt*"]);
        key(h, "Home");
        key(h, "PageDown");
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt*"]);
        key(h, "Enter");
        assert_eq!(h.focus(), h.text_area("b.txt"));
        key(h, "Alt+1");
        key(h, "Up");
        key(h, "Shift+Enter");
        assert_eq!(h.tabs(), "*b.txt|!*a.txt", "в соседней панели");
    });
}

/// Много файлов: виден не весь список.
fn long(scenario: impl Fn(&mut Harness)) {
    let names: Vec<String> = (10..60).map(|it| format!("f{it}")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "")).collect();
    in_both_orders(&files, scenario);
}

fn top(h: &Harness) -> f64 {
    h.see::<FileTree>(&()).unwrap().top
}

#[test]
fn selected_row_stays_in_sight_and_the_wheel_is_stopped_by_a_key() {
    long(|h| {
        key(h, "Alt+1");
        for _ in 0..3 {
            key(h, "PageDown");
        }
        let page = place_of(&h.exec, &TREE).unwrap().height / 24.0;
        let selected = h.see::<FileTree>(&()).unwrap().selected.unwrap() as f64;
        assert!(
            (top(h) + page - selected - 1.0).abs() < 1e-9,
            "у нижнего края"
        );
        let at = place_of(&h.exec, &TREE).unwrap();
        let at = Point {
            x: at.x + 50.0,
            y: at.y + 50.0,
        };
        let before = top(h);
        h.wheel(at, -1.0);
        assert!(top(h) < before);
        assert!(h.exec.is_animating(), "доезд");
        h.wait(40);
        key(h, "Up");
        assert!(!h.exec.is_animating());
        h.wheel(at, 99.0);
        h.wait(3000);
        assert!((top(h) - (50.0 - page)).abs() < 1e-9, "до последней строки");
        h.exec.move_pointer(at);
        h.wheel(at, -99.0);
        h.wait(3000);
        key(h, "End");
        assert!((top(h) - (50.0 - page)).abs() < 1e-9);
        // Над шапкой колесо листает то же дерево.
        let head = place_of(&h.exec, &PANEL).unwrap();
        h.wheel(
            Point {
                x: head.x + 100.0,
                y: head.y + 5.0,
            },
            -1.0,
        );
        assert!(top(h) < 50.0 - page);
    });
}

/// Esc возвращает фокус редактору, а выбранная строка остаётся на виду.
#[test]
fn esc_in_the_tree_scrolls_to_the_selected() {
    long(|h| {
        h.open("f10", false);
        at(h, "f11");
        let rows = place_of(&h.exec, &TREE).unwrap();
        let over = Point {
            x: rows.x + 50.0,
            y: rows.y + 50.0,
        };
        h.wheel(over, 9.0);
        h.wait(3000);
        assert!(top(h) > 2.0);
        key(h, "Esc");
        assert_eq!(top(h), 1.0);
        assert_eq!(h.focus(), h.text_area("f10"));
    });
}

/// Левое нажатие в дерево мимо меню только закрывает меню: строка не выбрана и не открыта
/// (панель под меню нажатий не берёт).
#[test]
fn press_past_a_menu_selects_the_row() {
    in_both_orders(FILES, |h| {
        h.click_at(h.row("b.txt"), Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_some());
        let (tree, was) = (h.tree(), shown(h));
        let at = h.row("a.txt");
        h.exec.press(at, Button::Left);
        assert!(h.see::<OpenMenu>(&()).is_none());
        assert_eq!(h.tree(), tree);
        h.exec.release(at, Button::Left);
        h.settle();
        assert_eq!(shown(h), was);
        // Правой кнопкой в ту же строку меню закрывается, в другую - переезжает к ней.
        h.click_at(at, Button::Right);
        let beside = Point {
            x: at.x - 30.0,
            ..at
        };
        h.click_at(beside, Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_none());
        h.click_at(h.row("a.txt"), Button::Right);
        h.click_at(h.row("src"), Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_some());
        assert_eq!(h.tree()[0], "src>*");
    });
}

/// Нажатие в свёрнутую панель мимо меню только закрывает меню; без меню -
/// возвращает панель.
#[test]
fn press_on_the_rail_past_a_menu_only_closes_it() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        key(h, "Alt+1");
        key(h, "Alt+1");
        assert_eq!(split(h), 0.0);
        let text = h.text_area("a.txt");
        h.click_at(h.at(&text, 0, 0), Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_some());
        let collapsed_panel = place_of(&h.exec, &COLLAPSED_PANEL).unwrap();
        let files = Point {
            x: collapsed_panel.x + collapsed_panel.width / 2.0,
            y: collapsed_panel.y + 18.0,
        };
        h.click_at(files, Button::Left);
        assert!(h.see::<OpenMenu>(&()).is_none());
        assert_eq!(split(h), 0.0);
        h.click_at(files, Button::Left);
        assert!(split(h) > 0.0);
    });
}

/// Показанный по просьбе путь виден выбранным без фокуса у панели, остаётся таким и после ввода в
/// дерево, а перестаёт быть выбранным, когда фокус из него уходит.
#[test]
fn found_path_goes_out_with_the_focus() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(LayoutMsg::TogglePanel);
        let path = h.path("src/in/d.txt");
        h.exec.send(FilesMsg::Reveal(path.clone()));
        h.settle();
        let tree = ["src<", " in<", "  d.txt*", " c.txt", "a.txt", "b.txt"];
        assert_eq!(h.tree(), tree);
        assert!(split(h) > 0.0);
        assert_eq!(h.focus(), h.text_area("a.txt"));
        let found = |h: &Harness| h.see::<FileTree>(&()).unwrap().revealed_path.clone();
        key(h, "x");
        assert_eq!(found(h), Some(path.clone()), "набор в тексте - не уход");
        key(h, "Alt+1");
        key(h, "Down");
        assert_eq!(found(h), Some(path));
        key(h, "Esc");
        assert_eq!(found(h), None);
        // Корень и чужое в дереве не показать.
        for path in [h.path(""), "/нет".into()] {
            h.exec.send(FilesMsg::Reveal(path));
        }
        assert_eq!(found(h), None);
    });
}

#[test]
fn shown_row_stands_below_the_top() {
    long(|h| {
        h.exec.send(FilesMsg::Reveal(h.path("f50")));
        h.settle();
        let page = place_of(&h.exec, &TREE).unwrap().height / 24.0;
        let lead = (page * SPACE_ABOVE_SHARE).floor();
        assert_eq!(top(h), (40.0 - lead).min(50.0 - page));
    });
}

#[test]
fn panel_hides_comes_back_and_takes_the_keys() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        key(h, "Alt+1");
        assert_eq!(h.focus(), TREE);
        key(h, "Alt+1");
        assert_eq!((split(h), h.focus()), (0.0, h.text_area("a.txt")));
        // Свёрнутая панель возвращает панель и даёт ей фокус; подсказка называет сочетание.
        let collapsed_panel = place_of(&h.exec, &COLLAPSED_PANEL).unwrap();
        let files = Point {
            x: collapsed_panel.x + collapsed_panel.width / 2.0,
            y: collapsed_panel.y + 18.0,
        };
        h.exec.move_pointer(files);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        let tip = h.see::<Tooltip>(&()).unwrap().as_ref().map(|tip| &tip.text);
        let (name, act) = ("Файлы", Some(KeyAction::PanelFiles));
        assert_eq!(tip, Some(&TooltipText::Button { name, action: act }));
        h.click_at(files, Button::Left);
        assert!(split(h) > 0.0);
        assert_eq!(h.focus(), TREE);
        // Кнопка шапки прячет панель, у кого бы ни был фокус.
        h.click(&h.text_area("a.txt"), 0, 0);
        let panel = place_of(&h.exec, &PANEL).unwrap();
        let hide = Point {
            x: panel.x + panel.width - 18.0,
            y: panel.y + 18.0,
        };
        h.click_at(hide, Button::Left);
        assert_eq!((split(h), h.focus()), (0.0, h.text_area("a.txt")));
        key(h, "Alt+1");
        assert_eq!(h.focus(), TREE, "спрятанная показана сразу с клавишами");
    });
}

/// Пока фокус у дерева, курсора в тексте нет; строка ввода, открытая из дерева, возвращает
/// фокус ему.
#[test]
fn caret_is_drawn_only_while_the_keys_are_in_the_editor() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let keys = |h: &Harness| h.see::<FileTree>(&()).unwrap().has_focus;
        let drawn = |h: &Harness| h.pixels();
        let own = drawn(h);
        key(h, "Alt+1");
        let tree = drawn(h);
        assert_ne!(tree, own);
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none(),
            "мигать нечему"
        );
        assert!(keys(h));
        key(h, "Ctrl+F");
        assert!(keys(h), "строка поиска клавиши вернёт");
        key(h, "Esc");
        assert_eq!(h.focus(), TREE);
        assert_eq!(drawn(h), tree);
        // Вернувшийся курсор виден сразу, сколько бы его ни было: мигание - сначала.
        h.focus_window(true);
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none(),
            "клавиши у дерева - мигать нечему"
        );
        let hovered = drawn(h);
        h.advance_and_wake(BLINK_INTERVAL);
        key(h, "Esc");
        assert!(!keys(h));
        assert_eq!(drawn(h), own);
        assert_ne!(hovered, own);
        key(h, "Ctrl+F");
        assert!(!keys(h));
    });
}

/// Нажатие в пустом месте панели фокуса у редактора не забирает.
#[test]
fn press_in_the_empty_panel_leaves_the_keys() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let tree = place_of(&h.exec, &TREE).unwrap();
        let empty = Point {
            x: tree.x + 50.0,
            y: tree.y + tree.height - 5.0,
        };
        for button in [Button::Left, Button::Right] {
            h.click_at(empty, button);
            assert_eq!(h.focus(), h.text_area("a.txt"));
            assert!(h.see::<OpenMenu>(&()).is_none());
        }
    });
}

fn offered(h: &Harness) -> Vec<String> {
    let menu = h.see::<OpenMenu>(&()).expect("меню");

    menu.items.iter().map(|item| item.text.clone()).collect()
}

#[test]
fn row_menu_keeps_the_marked_and_offers_paste_after_a_copy() {
    in_both_orders(FILES, |h| {
        at(h, "a.txt");
        h.hold("Ctrl");
        h.click_at(h.row("b.txt"), Button::Left);
        h.hold("");
        assert_eq!(h.tree(), ["src>", "a.txt*", "b.txt*"]);
        h.click_at(h.row("a.txt"), Button::Right);
        assert_eq!(h.tree(), ["src>", "a.txt*", "b.txt*"]);
        let file = offered(h);
        assert_eq!(file.len(), 10, "{file:?}");
        key(h, "Esc");
        key(h, "Ctrl+C");
        assert_eq!(h.see::<FileClipboard>(&()).unwrap().paths.len(), 2);
        h.click_at(h.row("src"), Button::Right);
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        // Папку рядом не открыть, зато есть что вставить.
        let folder = offered(h);
        assert_eq!(folder.len(), 10);
        assert_ne!(file, folder);
        h.type_in("встав");
        key(h, "Enter");
        assert!(exists(h, "src/a.txt") && exists(h, "src/b.txt"));
        // Shift выделяет до нажатой.
        at(h, "src");
        h.hold("Shift");
        h.click_at(h.row("a.txt"), Button::Left);
        h.hold("");
        assert_eq!(h.tree(), ["src>*", "a.txt*", "b.txt"]);
    });
}

#[test]
fn paths_of_the_marked_rows_are_copied() {
    in_both_orders(FILES, |h| {
        at(h, "a.txt");
        h.key("Ctrl+A");
        h.click_at(h.row("a.txt"), Button::Right);
        let name = offered(h).pop().unwrap();
        h.type_in(&name);
        key(h, "Enter");
        assert_eq!(h.copied().as_deref(), Some("src\na.txt\nb.txt"));
        assert!(said(h).unwrap().contains("src, a.txt, b.txt"));
    });
}

#[test]
fn plus_button_makes_a_file_in_the_root() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let panel = place_of(&h.exec, &PANEL).unwrap();
        let add = Point {
            x: panel.x + panel.width - 48.0,
            y: panel.y + 18.0,
        };
        h.exec.move_pointer(add);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(add, Button::Left);
        assert_eq!(offered(h).len(), 2);
        h.click_at(add, Button::Left);
        assert!(h.see::<OpenMenu>(&()).is_none(), "та же кнопка закрывает");
        h.click_at(add, Button::Left);
        key(h, "Enter");
        assert_eq!(h.focus(), NAME);
        name(h, "new.txt");
        assert_eq!(shown(h).as_deref(), Some("new.txt"));
        assert_eq!(h.focus(), h.text_area("new.txt"));
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt", "new.txt*"]);
    });
}

/// Новое - под выбранным каталогом, с недостающими каталогами; отказ виден под полем и снимается
/// правкой.
#[test]
fn name_field_makes_files_and_folders_and_shows_refusals() {
    in_both_orders(FILES, |h| {
        at(h, "src");
        key(h, "Insert");
        assert_eq!(h.focus(), NAME);
        let naming = h.see::<NameField>(&()).unwrap();
        assert_eq!(
            (naming.new_is_folder, &naming.target),
            (Some(false), &h.path("src"))
        );
        assert_eq!(h.tree()[0], "src<*", "каталог раскрыт");
        key(h, "Enter");
        assert!(error(h).is_some(), "без имени");
        name(h, "../x");
        assert!(error(h).unwrap().contains("../x"));
        key(h, "Ctrl+A");
        h.type_in("c.txt");
        assert_eq!(error(h), None);
        key(h, "Enter");
        assert_eq!(error(h), Some("c.txt уже есть в этой папке"));
        key(h, "Left");
        assert!(error(h).is_some(), "курсор отказа не снимает");
        key(h, "Ctrl+A");
        name(h, "x/y.txt");
        assert!(h.see::<NameField>(&()).is_none());
        assert_eq!(h.text("src/x/y.txt"), "");
        at(h, "a.txt");
        key(h, "Insert");
        name(h, "папка/");
        assert!(h.path("папка").is_dir());
        assert_eq!(h.focus(), TREE, "папка клавиш не уводит");
        assert!(h.tree().contains(&"папка>*".to_owned()), "{:?}", h.tree());
        key(h, "Insert");
        key(h, "Esc");
        assert!(h.see::<NameField>(&()).is_none());
        assert_eq!(h.focus(), TREE);
    });
}

/// Поле имени закрывает нажатие мимо; в самом поле указатель ставит курсор.
#[test]
fn name_field_is_pointed_and_closed_by_a_press_past_it() {
    in_both_orders(FILES, |h| {
        h.open("b.txt", false);
        at(h, "a.txt");
        h.key("Shift+F6");
        let naming = h.see::<NameField>(&()).unwrap();
        assert_eq!(
            (naming.text.as_str(), naming.selection),
            ("a.txt", Some((0, 1)))
        );
        let field = place_of(&h.exec, &NAME).unwrap();
        let left = Point {
            x: field.x + 7.0,
            y: field.y + 10.0,
        };
        h.exec.move_pointer(left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.click_at(left, Button::Left);
        let naming = h.see::<NameField>(&()).unwrap();
        assert_eq!((naming.caret, naming.selection), (Some(0), None));
        h.click_times(left, Button::Left, 3);
        assert_eq!(h.see::<NameField>(&()).unwrap().selection, Some((0, 5)));
        h.exec.press(left, Button::Left);
        h.exec.move_pointer(Point { x: 700.0, ..left });
        h.exec.release(Point { x: 700.0, ..left }, Button::Left);
        assert_eq!(h.see::<NameField>(&()).unwrap().selection, Some((0, 5)));
        h.click_at(h.row("b.txt"), Button::Left);
        h.settle();
        assert!(h.see::<NameField>(&()).is_none());
        assert!(exists(h, "a.txt"));
        // Над тем же полем строка не наводится.
        at(h, "a.txt");
        h.key("Shift+F6");
        assert_eq!(h.focus(), NAME);
        h.key("Ctrl+F");
        assert!(h.see::<NameField>(&()).is_none(), "строка ввода одна");
    });
}

/// Вставка в поле: прочитанное достаётся тому полю, которое просило.
#[test]
fn pasted_name_goes_to_the_field_that_asked() {
    in_both_orders(FILES, |h| {
        at(h, "a.txt");
        h.copy_from_outside("имя.txt\nвторая");
        h.key("Shift+F6");
        h.key("Ctrl+A");
        key(h, "Ctrl+V");
        assert_eq!(h.see::<NameField>(&()).unwrap().text, "имя.txt");
        h.key("Ctrl+V");
        h.key("Esc");
        h.key("Shift+F6");
        h.settle();
        assert_eq!(h.see::<NameField>(&()).unwrap().text, "a.txt");
        key(h, "Ctrl+A");
        key(h, "Ctrl+X");
        assert_eq!(h.copied().as_deref(), Some("a.txt"));
        assert_eq!(h.see::<NameField>(&()).unwrap().text, "");
    });
}

/// Поле прокручивается вместе с деревом.
#[test]
fn name_field_rolls_with_the_tree() {
    long(|h| {
        at(h, "f14");
        h.key("Shift+F6");
        let field = place_of(&h.exec, &NAME).unwrap();
        let over = Point {
            x: 100.0,
            y: field.y + 80.0,
        };
        h.wheel(over, 1.0);
        assert_eq!(place_of(&h.exec, &NAME).unwrap().y, field.y, "доезд начат");
        h.wait(3000);
        assert_eq!(place_of(&h.exec, &NAME).unwrap().y, field.y - 72.0);
        assert_eq!(h.focus(), NAME);
        h.wheel(over, 9.0);
        h.wait(3000);
        // Поле ушло за шапку: там его не нажать.
        let gone = place_of(&h.exec, &NAME).unwrap();
        h.exec.move_pointer(Point {
            x: gone.x + 5.0,
            y: gone.y.max(60.0),
        });
        assert_ne!(h.exec.cursor_icon(), CursorIcon::Text);
        h.type_in("x");
        assert_eq!(h.see::<NameField>(&()).unwrap().text, "x");
    });
}

/// Поле, ушедшее за шапку, там не нажать.
#[test]
fn name_field_under_the_head_is_not_pressed() {
    long(|h| {
        at(h, "f14");
        h.key("Shift+F6");
        let tree = place_of(&h.exec, &TREE).unwrap();
        let field = place_of(&h.exec, &NAME).unwrap();
        let over = Point {
            x: 100.0,
            y: field.y + 80.0,
        };
        let mid = |h: &Harness| {
            let it = place_of(&h.exec, &NAME).unwrap();

            Point {
                x: it.x + 5.0,
                y: it.y + it.height / 2.0,
            }
        };
        let mut by = -6.0;
        for _ in 0..200 {
            let y = mid(h).y;
            if y < tree.y {
                break;
            }
            h.touch(over, Some((0.0, by)));
            h.wait(3000);
            if mid(h).y > y {
                by = -by;
            }
        }
        let at = mid(h);
        assert!(at.y < tree.y && at.y > 0.0, "{at:?} {tree:?}");
        h.exec.move_pointer(at);
        assert_ne!(h.exec.cursor_icon(), CursorIcon::Text);
    });
}

/// Показ в дереве прежнего проекта не доходит до дерева нового.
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

/// Другой проект, пока фокус у дерева: новое дерево знает, что фокус у него.
#[test]
fn tree_of_another_project_keeps_the_keys() {
    in_both_orders(FILES, |h| {
        key(h, "Alt+1");
        assert!(h.see::<FileTree>(&()).unwrap().has_focus);
        h.exec.set_project(h.path("src"));
        h.settle();
        assert!(h.see::<FileTree>(&()).unwrap().has_focus);
    });
}

/// Переименованный открытый файл уносит вкладку, правки и историю отмены.
#[test]
fn renamed_open_file_keeps_its_tab_and_edits() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        at(h, "a.txt");
        h.key("Shift+F6");
        name(h, "z");
        assert!(exists(h, "z.txt") && !exists(h, "a.txt"));
        assert_eq!((h.text("z.txt"), h.dirty("z.txt")), ("xа".into(), true));
        assert_eq!(h.tree(), ["src>", "b.txt", "z.txt*"]);
        assert_eq!(h.questions(), 0, "переезд - не чужая перемена");
        h.click(&h.text_area("z.txt"), 0, 0);
        h.key("Ctrl+Z");
        assert!(!h.dirty("z.txt"));
        h.key("y");
        key(h, "Ctrl+S");
        assert_eq!(h.on_disk("z.txt"), "yа");
        // То же имя - поле просто закрыто; занятое - отказ под полем.
        at(h, "z.txt");
        h.key("Shift+F6");
        key(h, "Enter");
        assert!(h.see::<NameField>(&()).is_none());
        h.key("Shift+F6");
        name(h, "b");
        assert_eq!(error(h), Some("b.txt уже есть в этой папке"));
        assert_eq!(h.on_disk("b.txt"), "б");
    });
}

#[test]
fn renamed_folder_takes_its_tabs_and_open_folders_along() {
    in_both_orders(FILES, |h| {
        unfold(h, "src");
        unfold(h, "src/in");
        h.open("src/in/d.txt", false);
        h.open("src/c.txt", true);
        h.key("x");
        at(h, "src");
        h.key("Shift+F6");
        name(h, "lib");
        let tree = ["lib<*", " in<", "  d.txt", " c.txt", "a.txt", "b.txt"];
        assert_eq!(h.tree(), tree);
        assert_eq!(h.text("lib/in/d.txt"), "г");
        assert!(h.dirty("lib/c.txt"));
        assert_eq!(h.tabs(), "*d.txt|!*c.txt");
        // Слежка - за новыми каталогами.
        h.change_on_disk("lib/in/d.txt", "извне");
        h.settle();
        assert_eq!(h.text("lib/in/d.txt"), "извне");
    });
}

/// Паника каждого, кто следует за переездом: текст цел, файл на диске - тоже.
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
            at(h, "a.txt");
            h.key("Shift+F6");
            h.type_in("z");
            h.key("Enter");
            let checked = h.run_works();
            h.finish(checked);
            let moved = h.run_works();
            h.panic_at(component, ComponentCall::OnEvent, 0);
            h.finish(moved);
            h.assert_panicked();
            h.settle();
            h.wait(20_000);
            h.settle();
            assert_eq!(h.on_disk("z.txt"), "а");
            let old = component == ComponentId::Texts;
            let (name, gone) = if old {
                ("a.txt", "z.txt")
            } else {
                ("z.txt", "a.txt")
            };
            assert_eq!(
                (h.text(name), h.dirty(name)),
                ("xа".into(), true),
                "{component:?}"
            );
            assert_eq!(h.text(gone), "<закрыт>");
            assert_eq!(
                h.questions(),
                usize::from(old),
                "файла под прежним именем нет"
            );
        });
    }
}

/// `FileOps` запаниковал на итоге: сделанное на диске остаётся, набранное в тексте - тоже.
#[test]
fn panic_on_the_result_of_a_rename_loses_nothing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        at(h, "a.txt");
        h.key("Shift+F6");
        h.type_in("z");
        h.key("Enter");
        let checked = h.run_works();
        h.finish(checked);
        let moved = h.run_works();
        h.panic_at(ComponentId::FileOps, ComponentCall::Handle, 0);
        h.finish(moved);
        h.assert_panicked();
        h.settle();
        assert!(h.see::<NameField>(&()).is_none());
        assert_eq!((h.text("a.txt"), h.dirty("a.txt")), ("xа".into(), true));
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
        at(h, "src");
        h.key("Delete");
        assert!(h.title().is_some());
        h.key("Esc");
        assert!(h.title().is_none());
        assert!(exists(h, "src/c.txt"));
        h.key("Delete");
        key(h, "Enter");
        assert!(!exists(h, "src"));
        assert_eq!(h.tabs(), "!*b.txt|");
        assert_eq!(h.tree(), ["a.txt", "b.txt"]);
        key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("src/in/d.txt"), "г");
        assert_eq!(h.tree(), ["src>*", "a.txt", "b.txt"]);
        key(h, "Ctrl+Shift+Z");
        assert!(!exists(h, "src"));
    });
}

/// Под путём несохранённые правки - вопроса нет, файл на месте.
#[test]
fn unsaved_edits_are_never_thrown_away() {
    in_both_orders(FILES, |h| {
        h.open("src/c.txt", false);
        h.key("x");
        at(h, "src");
        key(h, "Delete");
        assert!(h.title().is_none());
        assert_eq!(
            said(h),
            Some("в \"src\" несохранённые правки: сначала сохраните или закройте вкладку")
        );
        assert!(exists(h, "src/c.txt"));
    });
}

/// Правки появились, пока файл уносили в корзину: текст остаётся открытым.
#[test]
fn edits_typed_while_the_file_goes_to_the_trash_stay() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", false);
        at(h, "a.txt");
        h.key("Delete");
        h.key("Enter");
        let gone = h.run_works();
        h.click_at(h.tab("a.txt"), Button::Left);
        h.key("x");
        h.finish(gone);
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!((h.text("a.txt"), h.dirty("a.txt")), ("xа".into(), true));
        assert_eq!(h.questions(), 1);
        assert!(!exists(h, "a.txt"));
    });
}

#[test]
fn refused_trash_leaves_everything() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        at(h, "a.txt");
        h.no_bin(true);
        h.key("Delete");
        key(h, "Enter");
        assert_eq!(said(h), Some("корзина отказала"));
        assert!(exists(h, "a.txt"));
        assert_eq!(h.text("a.txt"), "а");
        key(h, "Ctrl+Z");
        assert_eq!(said(h), Some("в дереве отменять нечего"));
    });
}

#[test]
fn cut_and_copied_are_pasted_into_the_selected_folder() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        at(h, "a.txt");
        key(h, "Ctrl+V");
        assert!(said(h).unwrap().contains("Ctrl+C"), "вставлять нечего");
        key(h, "Ctrl+X");
        let clip = h.see::<FileClipboard>(&()).unwrap();
        assert!(clip.cut && clip.paths == [h.path("a.txt")]);
        at(h, "src");
        key(h, "Ctrl+V");
        assert!(h.see::<FileClipboard>(&()).is_none());
        assert_eq!(h.text("src/a.txt"), "а", "вкладка едет за файлом");
        assert!(!exists(h, "a.txt"));
        // Папку в неё саму не вставить.
        at(h, "src");
        key(h, "Ctrl+C");
        key(h, "Ctrl+V");
        assert_eq!(said(h), Some("папку нельзя скопировать в неё саму"));
        at(h, "b.txt");
        key(h, "Ctrl+V");
        assert_eq!(h.on_disk("src копия/in/d.txt"), "г");
        assert!(
            h.tree().contains(&"src копия>*".to_owned()),
            "{:?}",
            h.tree()
        );
    });
}

/// Вставка за вставкой, не дожидаясь чтения каталога: куда - решает видимый выбор, а он встаёт на
/// копию, только когда она есть в дереве.
#[test]
fn third_paste_goes_beside_the_second() {
    in_both_orders(FILES, |h| {
        unfold(h, "src");
        at(h, "src/c.txt");
        h.key("Ctrl+C");
        for _ in 0..3 {
            h.key("Ctrl+V");
            for _ in 0..2 {
                let done = h.run_works();
                h.finish(done);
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
        assert_eq!(names(h, "src"), copies);
        assert_eq!(names(h, ""), ["a.txt", "b.txt", "src"]);
        assert!(h.tree().contains(&" c копия 3.txt*".to_owned()));
    });
}

/// Выбор пользователя, сделанный, пока копия ещё не видна, остаётся.
#[test]
fn choice_made_meanwhile_is_not_taken_by_the_copy() {
    in_both_orders(FILES, |h| {
        at(h, "a.txt");
        h.key("Ctrl+C");
        h.key("Ctrl+V");
        for _ in 0..2 {
            let done = h.run_works();
            h.finish(done);
        }
        h.key("Home");
        h.settle();
        assert_eq!(h.tree(), ["src>*", "a копия.txt", "a.txt", "b.txt"]);
    });
}

/// В `src` лежат тёзки `a.txt` и `b.txt`, оба перетаскивают туда.
fn collide(h: &mut Harness) {
    for name in ["src/a.txt", "src/b.txt"] {
        fs::write(h.path(name), "прежний").unwrap();
    }
    at(h, "a.txt");
    h.key("Shift+Down");
    h.key("Ctrl+X");
    at(h, "src");
    key(h, "Ctrl+V");
    assert!(h.title().is_some());
}

#[test]
fn taken_places_are_asked_about_one_by_one_or_at_once() {
    in_both_orders(FILES, |h| {
        collide(h);
        // Стоит "оставить оба"; слева - "пропустить", ещё левее - "заменить".
        h.key("Left");
        key(h, "Enter");
        assert!(h.title().is_some(), "о втором - тоже вопрос");
        key(h, "Enter");
        assert_eq!(h.on_disk("a.txt"), "а", "пропущен");
        assert_eq!(h.on_disk("src/b копия.txt"), "б");
        assert_eq!(h.on_disk("src/b.txt"), "прежний");
    });
    in_both_orders(FILES, |h| {
        collide(h);
        for key in ["Tab", "Space", "Tab", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert!(h.title().is_none(), "ответ обо всех");
        assert_eq!(
            (h.on_disk("src/a.txt"), h.on_disk("src/b.txt")),
            ("а".into(), "б".into())
        );
        // Замещённое - в корзине: отмена возвращает и его.
        key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("src/a.txt"), "прежний");
        assert_eq!(h.on_disk("a.txt"), "а");
    });
    in_both_orders(FILES, |h| {
        collide(h);
        key(h, "Esc");
        assert!(h.title().is_none(), "о втором не спрошено");
        assert_eq!(names(h, ""), ["a.txt", "b.txt", "src"], "отменён весь");
        assert_eq!(h.on_disk("src/a.txt"), "прежний");
    });
}

/// Файл с правками не замещается; без правок - его вкладка уступает приехавшей.
#[test]
fn moved_file_never_replaces_unsaved_edits() {
    in_both_orders(FILES, |h| {
        fs::write(h.path("src/a.txt"), "прежний").unwrap();
        h.open("src/a.txt", false);
        h.key("x");
        at(h, "a.txt");
        h.key("Ctrl+X");
        at(h, "src");
        key(h, "Ctrl+V");
        for key in ["Left", "Left", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert!(said(h).unwrap().contains("несохранённые правки"));
        assert_eq!(h.text("src/a.txt"), "xпрежний");
        assert_eq!(
            (h.on_disk("a.txt"), h.on_disk("src/a.txt")),
            ("а".into(), "прежний".into())
        );
        h.click(&h.text_area("src/a.txt"), 0, 0);
        h.key("Ctrl+Z");
        h.open("a.txt", false);
        at(h, "a.txt");
        h.key("Ctrl+X");
        at(h, "src");
        key(h, "Ctrl+V");
        for key in ["Left", "Left", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert_eq!(h.tabs(), "!*a.txt|");
        assert_eq!(h.text("src/a.txt"), "а");
    });
}

/// Правки в тексте, чьё место уже занимают: оба текста целы.
#[test]
fn edits_typed_while_the_place_is_taken_stay() {
    in_both_orders(FILES, |h| {
        fs::write(h.path("src/a.txt"), "прежний").unwrap();
        h.open("a.txt", false);
        h.open("src/a.txt", false);
        at(h, "a.txt");
        h.key("Ctrl+X");
        at(h, "src");
        key(h, "Ctrl+V");
        for key in ["Left", "Left", "Enter"] {
            h.key(key);
        }
        let moved = h.run_works();
        h.click(&h.text_area("src/a.txt"), 0, 0);
        h.key("x");
        h.finish(moved);
        h.settle();
        assert_eq!(
            (h.text("src/a.txt"), h.dirty("src/a.txt")),
            ("xпрежний".into(), true)
        );
        assert_eq!(h.text("a.txt"), "а");
    });
}

/// Отказ посередине: унесённое раньше - на новом месте и отменяется, остальное не тронуто.
#[test]
fn refusal_in_the_middle_keeps_what_is_done_and_what_is_not() {
    in_both_orders(FILES, |h| {
        h.open("b.txt", false);
        at(h, "a.txt");
        h.key("Shift+Down");
        h.key("Ctrl+X");
        at(h, "src");
        h.key("Ctrl+V");
        let checked = h.run_works();
        h.finish(checked);
        // Место второго заняли после проверки.
        fs::write(h.path("src/b.txt"), "чужой").unwrap();
        h.settle();
        assert_eq!(said(h), Some("b.txt уже есть в этой папке"));
        assert_eq!(h.on_disk("src/a.txt"), "а");
        assert_eq!(
            (h.on_disk("b.txt"), h.on_disk("src/b.txt")),
            ("б".into(), "чужой".into())
        );
        assert_eq!(h.text("b.txt"), "б");
        at(h, "b.txt");
        key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("a.txt"), "а");
        assert!(!exists(h, "src/a.txt"));
    });
}

/// Место занято папкой, в которой лежит само переносимое: заменить её - унести в корзину и его.
#[test]
fn folder_with_the_moved_inside_is_not_replaced() {
    in_both_orders(&[("in/in/x.txt", "х")], |h| {
        unfold(h, "in");
        at(h, "in/in");
        h.key("Ctrl+X");
        let empty = place_of(&h.exec, &TREE).unwrap();
        let root = Point {
            x: empty.x + 50.0,
            y: empty.y + empty.height - 40.0,
        };
        h.key("Esc");
        h.drag_row("in/in", root);
        h.settle();
        assert!(h.title().is_some());
        for key in ["Left", "Left", "Enter"] {
            h.key(key);
        }
        h.settle();
        assert_eq!(h.on_disk("in/in/x.txt"), "х");
        assert!(said(h).is_some());
    });
}

#[test]
fn undo_goes_back_and_forth_and_waits_for_itself() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        at(h, "a.txt");
        h.key("Ctrl+X");
        at(h, "src");
        key(h, "Ctrl+V");
        h.key("Ctrl+Z");
        h.key("Ctrl+Z");
        assert_eq!(said(h), Some("прошлая отмена ещё идёт"));
        h.settle();
        assert_eq!(
            (h.text("a.txt"), said(h)),
            ("а".into(), Some("отменено: перенос a.txt"))
        );
        key(h, "Ctrl+Shift+Z");
        assert_eq!(h.text("src/a.txt"), "а");
        // Место занято с тех пор: ничего не сделано, запись остаётся.
        fs::write(h.path("a.txt"), "новый").unwrap();
        key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("a.txt"), "новый");
        assert_eq!(h.on_disk("src/a.txt"), "а");
        fs::remove_file(h.path("a.txt")).unwrap();
        key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("a.txt"), "а");
        key(h, "Ctrl+Z");
        assert_eq!(said(h), Some("в дереве отменять нечего"));
    });
}

/// Отмена копии: правленая во вкладке или на диске не убирается.
#[test]
fn undo_of_a_copy_spares_the_changed_one() {
    in_both_orders(FILES, |h| {
        at(h, "a.txt");
        h.key("Ctrl+C");
        key(h, "Ctrl+V");
        h.open("a копия.txt", false);
        h.key("x");
        at(h, "src");
        key(h, "Ctrl+Z");
        assert!(said(h).unwrap().contains("несохранённые правки"));
        assert!(exists(h, "a копия.txt"));
        h.close("a копия.txt");
        for key in ["Right", "Enter"] {
            h.key(key);
        }
        h.settle();
        fs::write(h.path("a копия.txt"), "изменён").unwrap();
        at(h, "src");
        key(h, "Ctrl+Z");
        let changed = "не отменено: копирование a.txt: a копия.txt изменён с тех пор";
        assert_eq!(said(h), Some(changed));
        fs::write(h.path("a копия.txt"), "изменён").unwrap();
        assert!(exists(h, "a копия.txt"));
    });
}

/// Работа отмены запаниковала: запись остаётся, и её можно повторить.
#[test]
fn undo_lost_with_its_thread_can_be_done_again() {
    in_both_orders(FILES, |h| {
        at(h, "a.txt");
        h.key("Delete");
        key(h, "Enter");
        h.make_bin_panic(true);
        key(h, "Ctrl+Z");
        assert!(said(h).is_some());
        h.make_bin_panic(false);
        key(h, "Ctrl+Z");
        assert_eq!(h.on_disk("a.txt"), "а");
    });
}

#[test]
fn dragged_rows_land_in_the_folder_under_the_pointer() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        let drop = |h: &Harness| h.see::<FileTree>(&()).unwrap().drop_target.clone();
        h.exec.press(h.row("a.txt"), Button::Left);
        h.exec.move_pointer(h.row("b.txt"));
        assert_eq!(drop(h), None, "файл там и лежит");
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        let src = h.row("src");
        h.exec.move_pointer(src);
        assert_eq!(drop(h), Some(h.path("src")));
        // Над папкой она раскрывается.
        h.wait(500);
        assert_eq!(h.tree()[0], "src>");
        h.wait(200);
        h.settle();
        assert_eq!(h.tree()[0], "src<");
        h.exec.release(src, Button::Left);
        h.settle();
        assert_eq!(drop(h), None);
        assert_eq!(
            (h.text("src/a.txt"), h.dirty("src/a.txt")),
            ("xа".into(), true)
        );
        assert!(!exists(h, "a.txt"));
        // Над остальной панелью - корень, с Ctrl - копия.
        let tree = place_of(&h.exec, &TREE).unwrap();
        let root = Point {
            x: tree.x + 50.0,
            y: tree.y + tree.height - 40.0,
        };
        h.hold("Ctrl");
        h.hold("");
        h.exec.press(h.row("src/c.txt"), Button::Left);
        h.exec.move_pointer(root);
        h.hold("Ctrl");
        h.exec.release(root, Button::Left);
        h.hold("");
        h.settle();
        assert!(exists(h, "c.txt") && exists(h, "src/c.txt"));
        // Мимо панели бросать некуда.
        let out = Point { x: 600.0, ..root };
        h.drag_row("b.txt", out);
        h.settle();
        assert!(exists(h, "b.txt"));
        h.drag_row("src/in", out);
        h.settle();
        assert!(exists(h, "src/in") && !exists(h, "in"), "и вложенное");
    });
}

#[test]
fn several_are_dragged_together_and_esc_puts_them_back() {
    in_both_orders(FILES, |h| {
        at(h, "a.txt");
        h.key("Shift+Down");
        h.exec.press(h.row("b.txt"), Button::Left);
        assert_eq!(h.see::<FileTree>(&()).unwrap().marked, 2);
        h.exec.move_pointer(h.row("src"));
        h.key("Esc");
        h.exec.release(h.row("src"), Button::Left);
        h.settle();
        assert_eq!(names(h, "src"), ["c.txt", "in"]);
        assert_eq!(h.see::<FileTree>(&()).unwrap().drop_target, None);
        let src = h.row("src");
        h.drag_row("b.txt", src);
        h.settle();
        assert_eq!(names(h, "src"), ["a.txt", "b.txt", "c.txt", "in"]);
        // Нажатая среди выделенных и не унесённая - выбрана одна.
        h.key("Ctrl+A");
        h.click_at(h.row("src"), Button::Left);
        assert_eq!(h.see::<FileTree>(&()).unwrap().marked, 1);
    });
}

#[test]
fn tree_rolls_while_rows_are_held_at_its_edge() {
    long(|h| {
        let tree = place_of(&h.exec, &TREE).unwrap();
        let low = Point {
            x: tree.x + 50.0,
            y: tree.y + tree.height - 2.0,
        };
        h.exec.press(h.row("f10"), Button::Left);
        h.exec.move_pointer(low);
        assert_eq!(top(h), 0.0);
        for _ in 0..10 {
            h.wait(20);
        }
        let rolled = top(h);
        assert!(rolled > 0.5, "{rolled}");
        h.exec.move_pointer(Point {
            y: tree.y + tree.height / 2.0,
            ..low
        });
        for _ in 0..5 {
            h.wait(20);
        }
        assert_eq!(top(h), rolled, "в середине стоит");
        h.exec.pointer_left();
        assert_eq!(h.see::<FileTree>(&()).unwrap().drop_target, None);
    });
}

/// Слежка идёт за раскрытыми каталогами и каталогами открытых файлов: изменение глубже корня
/// замечена сразу.
#[test]
fn change_below_the_root_is_noticed_at_once() {
    in_both_orders(FILES, |h| {
        fs::write(h.path("src/раз.txt"), "").unwrap();
        h.watched(&["src/раз.txt"]);
        h.settle();
        unfold(h, "src");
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
        // Открытый файл свёрнутого каталога.
        h.open("src/in/d.txt", false);
        h.click_row("src");
        h.change_on_disk("src/in/d.txt", "извне");
        h.settle();
        assert_eq!(h.text("src/in/d.txt"), "извне");
        // Закрыт - слушать нечего.
        let before = h.watched_dir_count();
        h.close("src/in/d.txt");
        h.settle();
        assert_eq!(h.watched_dir_count(), before - 1);
        // Раскрытый пропал: его строки - тоже.
        unfold(h, "src");
        fs::remove_dir_all(h.path("src")).unwrap();
        h.watched(&["src"]);
        h.settle();
        assert_eq!(h.tree(), ["a.txt", "b.txt"]);
        assert_eq!(h.watched_dir_count(), 1);
    });
}

/// Переписанный файл каталога не перечитывает, потерянные события - все показанные.
#[test]
fn folders_are_read_again_only_when_their_names_could_change() {
    in_both_orders(FILES, |h| {
        unfold(h, "src");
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
        assert_eq!(h.listed().len(), 2);
        fs::write(h.path("new"), "").unwrap();
        h.focus_window(false);
        h.focus_window(true);
        h.settle();
        assert!(h.tree().contains(&"new".to_owned()));
    });
}

#[test]
fn other_project_starts_its_own_tree() {
    in_both_orders(FILES, |h| {
        unfold(h, "src");
        key(h, "Alt+1");
        assert_eq!(split(h), 0.0);
        let root = h.path("src");
        h.exec.set_project(root.clone());
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.tree(), ["in>", "c.txt"]);
        assert!(split(h) > 0.0);
        assert_eq!(h.watched_dir_count(), 1);
    });
}

/// Список владельца стоит на месте дерева, берёт фокус и возвращает дерево.
#[test]
fn list_of_another_owner_takes_the_place_of_the_tree() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(LayoutMsg::TogglePanel);
        let rows = |names: &[&str]| {
            ObserverProbeMsg::ShowFileList(names.iter().map(|it| it.to_string()).collect())
        };
        h.exec.send(rows(&["a.txt", "b.txt"]));
        let area = panel_list_area(ComponentId::ObserverProbe);
        assert!(split(h) > 0.0, "панель показана");
        assert_eq!(h.focus(), area);
        assert!(h.visible(&area) && !h.visible(&TREE));
        let head: Vec<String> = h.rows(&PANEL).into_iter().map(|(_, text)| text).collect();
        assert_eq!(head[..2], ["Файлы", "Список"]);
        // Alt+1 прячет панель вместе со списком и возвращает их.
        h.key("Alt+1");
        assert_eq!(h.focus(), h.text_area("a.txt"));
        h.key("Alt+1");
        assert_eq!(h.focus(), area);
        // Строк стало больше: фокус остаётся, где был.
        h.click(&h.text_area("a.txt"), 0, 0);
        h.exec.send(rows(&["одна"]));
        assert_eq!(h.focus(), h.text_area("a.txt"));
        h.click_label(&PANEL, "Файлы");
        assert!(h.visible(&TREE) && !h.visible(&area));
        assert_eq!(h.focus(), h.text_area("a.txt"));
        h.exec.send(rows(&["a.txt", "b.txt"]));
        key(h, "Down");
        key(h, "Enter");
        assert_eq!(shown(h).as_deref(), Some("b.txt"), "клавиши - владельцу");
        assert!(h.visible(&area), "список остаётся");
        h.key("Alt+1");
        h.key("Esc");
        assert!(h.visible(&TREE));
        assert_eq!(h.focus(), h.text_area("b.txt"), "клавиши - редактору");
        // Показ пути возвращает дерево сам.
        h.exec.send(rows(&["снова"]));
        h.exec.send(FilesMsg::Reveal(h.path("src/c.txt")));
        h.settle();
        assert!(h.visible(&TREE));
    });
}

#[test]
fn panicked_tree_keeps_its_rows_and_drops_what_it_dragged() {
    in_both_orders(FILES, |h| {
        unfold(h, "src");
        h.exec.press(h.row("a.txt"), Button::Left);
        h.exec.move_pointer(h.row("src"));
        h.exec.panic_component(ComponentId::Files);
        h.exec.release(h.row("src"), Button::Left);
        h.settle();
        assert!(exists(h, "a.txt"));
        assert_eq!(h.tree().len(), 5);
        at(h, "a.txt");
        h.key("Ctrl+C");
        h.key("Shift+F6");
        h.exec.panic_component(ComponentId::FileOps);
        assert!(h.see::<NameField>(&()).is_none());
        assert!(
            h.see::<FileClipboard>(&()).is_some(),
            "запомненное остаётся"
        );
        key(h, "Ctrl+V");
        assert!(exists(h, "a копия.txt"));
        // Три паники подряд закрыли бы редактор.
        h.advance_and_wake(PANIC_WINDOW);
        h.exec.panic_component(ComponentId::FileOps);
        key(h, "Ctrl+Z");
        assert!(!exists(h, "a копия.txt"), "история - тоже: {:?}", said(h));
    });
}

/// Запись правок, начатая до переезда, доходит, а набранное после - переезжает с текстом.
#[test]
fn save_in_progress_does_not_lose_the_edits_of_a_moved_file() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+S");
        at(h, "a.txt");
        h.key("Shift+F6");
        h.type_in("z");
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

/// Подсказка места и модификаторы: у кнопки шапки подписи нет.
#[test]
fn ctrl_marks_and_a_second_ctrl_takes_the_mark_off() {
    in_both_orders(FILES, |h| {
        at(h, "a.txt");
        h.exec.modifiers(mods("Ctrl"));
        h.click_at(h.row("b.txt"), Button::Left);
        h.click_at(h.row("a.txt"), Button::Left);
        h.exec.modifiers(mods(""));
        assert_eq!(h.tree(), ["src>", "a.txt", "b.txt*"]);
        assert_eq!(shown(h), None, "отметка файла не открывает");
        assert!(h.visible(&EDITOR));
    });
}
