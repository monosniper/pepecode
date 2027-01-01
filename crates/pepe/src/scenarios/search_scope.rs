//! Сценарии области поиска по проекту: директория с вложенными и без них, маска и её список,
//! библиотеки, недавние маски и директории, плашка, меню дерева, замена в директории.

use pepe_lib::search::project_search::MAX_LINES;
use pepe_ui::{
    draw::parts::Tone,
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::{
    harness::{Harness, in_both_orders, window},
    panics::panic_at_every_point_in,
    search::{button_point, panel_texts, shows_text},
    session::{pass_save_deadline, read_session, write_session},
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon},
        view::Point,
    },
    popup::view::OpenMenu,
    search::view::{
        INPUT_LINE, MAX_RECENT_SCOPES, RecentScopes, SCOPE_LIST, SearchKind, TYPING_DELAY,
    },
};

const FILES: &[(&str, &str)] = &[
    ("app/Http/view.twig", "id\n"),
    ("app/User.php", "id\nid\n"),
    ("app/UserTest.php", "id\n"),
    ("config/auth.php", "id\n"),
    ("readme.md", "id\n"),
];

/// Дожидается поиска, который начнётся, когда набор затих.
fn search(h: &mut Harness) {
    h.advance_and_wake(TYPING_DELAY);
    h.work();
}

/// Открывает поиск по проекту и ищет `id`.
fn open_search(h: &mut Harness) {
    h.resize(1300.0, 800.0);
    h.key("Ctrl+Shift+F");
    h.type_in("id");
    search(h);
}

/// Имена файлов, под которыми стоит найденное.
fn found_files(h: &Harness) -> Vec<&'static str> {
    let texts = panel_texts(h);
    let names = FILES.iter().map(|(path, _)| *path);

    names
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap();
            // Шапка предпросмотра повторяет имя выбранного файла.
            texts.iter().any(|text| text == name)
        })
        .collect()
}

fn list_texts(h: &Harness) -> Vec<String> {
    h.rows(&SCOPE_LIST)
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

fn choose_directory(h: &mut Harness, path: &str) {
    h.key("Alt+D");
    h.key("Ctrl+A");
    h.key("Backspace");
    h.type_in(path);
    h.work();
    h.key("Enter");
    // Набранную директорию, которой нет в списке, сначала ищут на диске.
    h.work();
    search(h);
}

fn set_mask(h: &mut Harness, mask: &str) {
    h.key("Alt+K");
    h.key("Ctrl+A");
    h.type_in(mask);
    search(h);
}

/// Точка в `offset` правее надписи `text` окошка.
fn right_of(h: &Harness, text: &str, offset: f64) -> Point {
    let (rect, _) = (h.rows(&INPUT_LINE).into_iter())
        .find(|(_, shown_text)| shown_text == text)
        .unwrap();

    Point {
        x: rect.x + rect.width + offset,
        y: rect.y + rect.height / 2.0,
    }
}

fn scope(h: &Harness) -> &str {
    &h.prompt().unwrap().scope
}

#[test]
fn directory_is_completed_chosen_and_searched() {
    in_both_orders(FILES, |h| {
        open_search(h);
        assert_eq!(found_files(h).len(), 5);
        assert_eq!(scope(h), "");
        h.key("Alt+D");
        h.work();
        assert_eq!(h.prompt().unwrap().focused_field, 2);
        let listed = [t(UiText::ProjectRoot), "3 файла", "app/"];
        assert_eq!(list_texts(h)[..3], listed.map(str::to_owned));
        h.type_in("a");
        assert_eq!(found_files(h).len(), 5, "путь ещё не выбран");
        h.key("Tab");
        assert!(shows_text(h, "app/"), "{:?}", panel_texts(h));
        assert!(list_texts(h).contains(&"app/Http/".to_owned()));
        h.key("Tab");
        assert!(shows_text(h, "app/Http/"), "{:?}", panel_texts(h));
        let listed = ["В app/Http/", t(UiText::NoSubdirectories)];
        assert_eq!(list_texts(h)[..2], listed.map(str::to_owned));
        h.key("Enter");
        search(h);
        assert_eq!(scope(h), "в app/Http");
        assert_eq!(found_files(h), ["app/Http/view.twig"]);
        assert!(!h.is_visible(&SCOPE_LIST));
        assert_eq!(h.prompt().unwrap().focused_field, 0, "фокус у искомого");
        assert!(
            shows_text(h, "1 совпадение в 1 файле"),
            "{:?}",
            panel_texts(h)
        );
    });
}

#[test]
fn nested_directories_are_left_out_without_the_mark() {
    in_both_orders(FILES, |h| {
        open_search(h);
        choose_directory(h, "app/");
        assert_eq!(found_files(h).len(), 3);
        let nested_point = h.label(&INPUT_LINE, t(UiText::WithNested));
        h.click_at(nested_point, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        search(h);
        assert_eq!(found_files(h), ["app/User.php", "app/UserTest.php"]);
        assert_eq!(scope(h), "в app без вложенных");
        // Пустая директория без вложенных - файлы корня.
        choose_directory(h, "");
        assert_eq!(found_files(h), ["readme.md"]);
        h.click_at(nested_point, Button::Left);
        search(h);
        assert_eq!((found_files(h).len(), scope(h)), (5, ""));
    });
}

#[test]
fn mask_narrows_the_search_and_its_exclusion_too() {
    in_both_orders(FILES, |h| {
        open_search(h);
        set_mask(h, "*.php,!*Test.php");
        assert_eq!(found_files(h), ["app/User.php", "config/auth.php"]);
        assert_eq!(scope(h), "*.php, !*Test.php");
        choose_directory(h, "app");
        assert_eq!(found_files(h), ["app/User.php"]);
        assert_eq!(scope(h), "в app, *.php, !*Test.php");
        // Второе Alt+K сбрасывает маску, а её помнят недавние.
        h.key("Alt+K");
        h.key("Alt+K");
        search(h);
        assert_eq!((found_files(h).len(), scope(h)), (3, "в app"));
        assert_eq!(h.prompt().unwrap().focused_field, 0);
        assert!(shows_text(h, "*"), "{:?}", panel_texts(h));
        let masks = &h.see::<RecentScopes>(&()).unwrap().masks;
        assert_eq!(*masks, ["*.php, !*Test.php"]);
    });
}

/// Без маски в поле стоит `*`, и о сужении плашка не говорит. Стёртая маска - тоже все файлы.
#[test]
fn star_is_the_mask_of_all_files() {
    in_both_orders(FILES, |h| {
        open_search(h);
        assert!(shows_text(h, t(UiText::Mask)) && shows_text(h, "*"));
        assert_eq!((found_files(h).len(), scope(h)), (5, ""));
        set_mask(h, "*.md");
        assert_eq!((found_files(h), scope(h)), (vec!["readme.md"], "*.md"));
        h.key("Enter");
        h.key("Alt+K");
        h.key("Backspace");
        search(h);
        assert_eq!((found_files(h).len(), scope(h)), (5, ""));
        h.key("Enter");
        h.key("Alt+K");
        assert_eq!(
            h.prompt().unwrap().selection,
            Some((0, 1)),
            "в поле снова *"
        );
        h.type_in(" *, ");
        search(h);
        assert_eq!((found_files(h).len(), scope(h)), (5, ""));
        h.key("Esc");
        assert_eq!(h.see::<RecentScopes>(&()).unwrap().masks, ["*.md"]);
    });
}

/// Сеанс прежнего вида помнил маску и при снятом флажке: ищут всё равно во всех файлах, а она -
/// среди недавних. `*` из недавних уходит: в списке она и так первая.
#[test]
fn masks_of_an_old_session_are_only_recent() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        write_session(&h, "search-mask *.md\nsearch-mask *\nsearch-dir app\n");
        h.exec.start();
        h.settle();
        open_search(&mut h);
        assert_eq!((found_files(&h).len(), scope(&h)), (5, ""));
        assert_eq!(h.see::<RecentScopes>(&()).unwrap().masks, ["*.md"]);
    }
}

/// Файлы вне области не занимают места в пределе показанных строк.
#[test]
fn foreign_files_do_not_spend_the_limit_of_lines() {
    let many_lines = "id\n".repeat(MAX_LINES + 1);
    in_both_orders(&[("a.txt", &many_lines), ("b.md", "id\n")], |h| {
        open_search(h);
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, MAX_LINES);
        assert!(!shows_text(h, "b.md"));
        set_mask(h, "*.md");
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 1);
        assert!(
            shows_text(h, "1 совпадение в 1 файле"),
            "{:?}",
            panel_texts(h)
        );
    });
}

#[test]
fn wrong_mask_is_refused_and_nothing_is_searched() {
    in_both_orders(FILES, |h| {
        open_search(h);
        set_mask(h, "*.md");
        h.walks();
        h.type_in(", !");
        search(h);
        assert!(shows_text(h, t(UiText::WrongMask)), "{:?}", panel_texts(h));
        assert_eq!(scope(h), "", "плашка о неверной маске не говорит");
        assert_eq!(h.walks(), (0, 0));
        assert_eq!(found_files(h), ["readme.md"], "найденное прежнее");
        h.key("Backspace");
        h.key("Backspace");
        search(h);
        assert!(!shows_text(h, t(UiText::WrongMask)));
        assert_eq!(found_files(h), ["readme.md"]);
    });
}

#[test]
fn missing_directory_is_refused_and_the_former_one_stays() {
    in_both_orders(FILES, |h| {
        open_search(h);
        choose_directory(h, "app");
        for path in ["нет", "../", "app/User.php"] {
            choose_directory(h, path);
            assert!(shows_text(h, t(UiText::NoSuchDirectory)), "{path}");
            assert_eq!((scope(h), found_files(h).len()), ("в app", 3), "{path}");
        }
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        h.work();
        assert!(!shows_text(h, t(UiText::NoSuchDirectory)));
        assert!(shows_text(h, "app"), "в поле снова выбранная");
    });
}

/// Переключатель добавляет к своим файлам библиотеки, стоит и в следующем окне, а плашка его не
/// трогает.
#[test]
fn libraries_are_searched_when_it_is_asked() {
    in_both_orders(FILES, |h| {
        let vendor = h.path("vendor/pkg");
        std::fs::create_dir_all(&vendor).unwrap();
        std::fs::write(vendor.join("lib.php"), "id\n").unwrap();
        let label = t(UiText::SearchInVendor);
        open_search(h);
        assert!(!shows_text(h, "lib.php"));
        h.click_label(&INPUT_LINE, label);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.advance_and_wake(TYPING_DELAY);
        assert!(
            found_files(h).is_empty(),
            "ответ прошлого поиска не подходит"
        );
        h.work();
        assert!(shows_text(h, "lib.php"), "{:?}", panel_texts(h));
        assert_eq!((found_files(h).len(), scope(h)), (5, ""));
        // Маска и сброс плашки действуют вместе с библиотеками.
        set_mask(h, "*.php");
        assert!(shows_text(h, "lib.php") && !shows_text(h, "readme.md"));
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        search(h);
        assert!(shows_text(h, "lib.php") && !shows_text(h, "readme.md"));
        let status = "5 совпадений в 4 файлах";
        let badge = right_of(h, status, 24.0);
        h.click_at(badge, Button::Left);
        search(h);
        assert!(shows_text(h, "lib.php") && shows_text(h, "readme.md"));
        h.click_label(&INPUT_LINE, label);
        search(h);
        assert!(!shows_text(h, "lib.php"));
        assert_eq!(found_files(h).len(), 5);
    });
}

/// Замена берёт тот же список файлов: библиотеки - только с переключателем.
#[test]
fn replace_reaches_the_libraries_only_when_they_are_searched() {
    in_both_orders(&[("a.php", "id\n")], |h| {
        std::fs::create_dir_all(h.path("vendor")).unwrap();
        // Первый файл открывает предпросмотр, поэтому на диске видна замена во втором.
        for file in ["vendor/first.php", "vendor/lib.php"] {
            std::fs::write(h.path(file), "id\n").unwrap();
        }
        for (is_vendor, replaced) in [(false, "id\n"), (true, "key\n")] {
            h.resize(1300.0, 800.0);
            h.key("Ctrl+Shift+R");
            h.type_in("key");
            h.key("Shift+Tab");
            h.key("Ctrl+A");
            h.type_in("id");
            if is_vendor {
                h.click_label(&INPUT_LINE, t(UiText::SearchInVendor));
            }
            search(h);
            h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
            h.settle();
            h.key("Esc");
            assert_eq!(h.on_disk("vendor/lib.php"), replaced, "{is_vendor}");
        }
    });
}

/// Директории, которых нет в списке git, принимаются набранными.
#[test]
fn ignored_directory_is_searched_when_it_is_typed() {
    in_both_orders(FILES, |h| {
        let vendor = h.path("vendor/pkg");
        std::fs::create_dir_all(&vendor).unwrap();
        std::fs::write(vendor.join("a.php"), "id\n").unwrap();
        open_search(h);
        assert!(!shows_text(h, "a.php"));
        choose_directory(h, "vendor");
        assert_eq!(scope(h), "в vendor");
        assert!(shows_text(h, "a.php"), "{:?}", panel_texts(h));
    });
}

/// Ответ о набранной директории приходит, когда ищут уже во всём проекте, и ничего не меняет.
#[test]
fn late_answer_about_the_typed_directory_is_dropped() {
    in_both_orders(FILES, |h| {
        std::fs::create_dir_all(h.path("vendor")).unwrap();
        open_search(h);
        h.key("Alt+D");
        h.work();
        h.type_in("vendor");
        h.key("Enter");
        h.click_label(&INPUT_LINE, t(UiText::WholeProject));
        h.work();
        search(h);
        assert_eq!((scope(h), found_files(h).len()), ("", 5));
    });
}

/// Фокус выделяет прежнее, и набранное его заменяет.
#[test]
fn field_with_new_focus_is_typed_over() {
    in_both_orders(FILES, |h| {
        open_search(h);
        set_mask(h, "*.php");
        h.key("Enter");
        h.key("Alt+K");
        assert_eq!(h.prompt().unwrap().selection, Some((0, 5)));
        h.type_in("*.md");
        search(h);
        assert_eq!(scope(h), "*.md");
    });
}

/// Стрелка маски уводит фокус из поля директории, и набранное в нём принимается.
#[test]
fn mask_takes_the_focus_and_the_typed_directory_is_accepted() {
    in_both_orders(FILES, |h| {
        open_search(h);
        h.key("Alt+D");
        h.work();
        h.key("Esc");
        let arrow = button_point(h, t(UiText::RecentMasks));
        h.type_in("app");
        h.click_at(arrow, Button::Left);
        assert_eq!(h.prompt().unwrap().focused_field, 3);
        search(h);
        assert_eq!((scope(h), found_files(h).len()), ("в app", 3));
    });
}

/// Искомое то же, а маска другая: ответ прошлого поиска не подходит.
#[test]
fn cached_answer_is_kept_for_its_own_mask() {
    in_both_orders(FILES, |h| {
        open_search(h);
        for (mask, count, cached_count) in [
            ("*.md", 1, 0),
            ("*.twig", 1, 0),
            ("*.php", 3, 0),
            ("*.md", 1, 1),
        ] {
            h.key("Alt+K");
            h.type_in(mask);
            h.advance_and_wake(TYPING_DELAY);
            assert_eq!(found_files(h).len(), cached_count, "{mask}, сразу");
            h.work();
            assert_eq!(found_files(h).len(), count, "{mask}");
            h.key("Enter");
        }
    });
}

#[test]
fn recent_masks_are_listed_newest_first_and_chosen() {
    in_both_orders(FILES, |h| {
        open_search(h);
        for number in 0..MAX_RECENT_SCOPES {
            set_mask(h, &format!("*.{number}"));
            h.key("Enter");
        }
        set_mask(h, "*.md");
        h.key("Enter");
        let masks = &h.see::<RecentScopes>(&()).unwrap().masks;
        assert_eq!(masks.len(), MAX_RECENT_SCOPES);
        assert_eq!((&*masks[0], &*masks[1]), ("*.md", "*.9"));
        let arrow = button_point(h, t(UiText::RecentMasks));
        h.click_at(arrow, Button::Left);
        let first_texts = [t(UiText::AllFiles), "*", t(UiText::RecentMasks), "*.md"];
        assert_eq!(list_texts(h)[..4], first_texts.map(str::to_owned));
        h.click_at(arrow, Button::Left);
        assert!(!h.is_visible(&SCOPE_LIST), "второе нажатие закрывает");
        h.click_at(arrow, Button::Left);
        h.click_label(&SCOPE_LIST, "*.9");
        search(h);
        assert_eq!((scope(h), found_files(h).len()), ("*.9", 0));
        // Клавишами: первая стрелка открывает список, следующая выбирает строку.
        h.key("Alt+K");
        for _ in 0..4 {
            h.key("Down");
        }
        h.key("Enter");
        search(h);
        assert_eq!(scope(h), "*.md");
        // Первой стоит маска всех файлов.
        h.click_at(arrow, Button::Left);
        h.click_label(&SCOPE_LIST, t(UiText::AllFiles));
        search(h);
        assert_eq!((scope(h), found_files(h).len()), ("", 5));
        assert_eq!(h.see::<RecentScopes>(&()).unwrap().masks[0], "*.md");
    });
}

#[test]
fn escape_closes_the_list_first_and_then_the_window() {
    in_both_orders(FILES, |h| {
        open_search(h);
        h.key("Alt+D");
        assert!(h.is_visible(&SCOPE_LIST));
        h.key("Esc");
        assert!(!h.is_visible(&SCOPE_LIST) && h.prompt().is_some());
        h.key("Esc");
        assert!(h.prompt().is_none());
    });
}

#[test]
fn directory_is_chosen_in_the_tree_of_directories() {
    in_both_orders(FILES, |h| {
        open_search(h);
        h.key("Alt+D");
        h.work();
        h.key("Esc");
        let button = button_point(h, t(UiText::ChooseInProjectTree));
        h.click_at(button, Button::Left);
        h.work();
        let texts = list_texts(h);
        assert!(texts.contains(&"config".into()) && !texts.contains(&"Http".into()));
        assert!(!texts.contains(&"readme.md".into()), "только директории");
        // Стрелки раскрывают и выбирают.
        h.key("Down");
        h.key("Right");
        assert!(
            list_texts(h).contains(&"Http".into()),
            "{:?}",
            list_texts(h)
        );
        h.key("Down");
        h.key("Left");
        h.key("Left");
        assert!(!list_texts(h).contains(&"Http".into()));
        h.key("Enter");
        search(h);
        assert_eq!((scope(h), found_files(h).len()), ("в app", 3));
        // Указатель: стрелка раскрывает, имя выбирает.
        h.click_at(button, Button::Left);
        h.work();
        let (name_rect, _) = (h.rows(&SCOPE_LIST).into_iter())
            .find(|(_, text)| text == "app")
            .unwrap();
        let arrow = Point {
            x: name_rect.x - 34.0,
            y: name_rect.y + 8.0,
        };
        h.click_at(arrow, Button::Left);
        assert!(h.is_visible(&SCOPE_LIST), "выбрана строка, а не стрелка");
        h.click_label(&SCOPE_LIST, "Http");
        search(h);
        assert_eq!(scope(h), "в app/Http");
    });
}

#[test]
fn badge_resets_the_directory_and_the_mask() {
    in_both_orders(FILES, |h| {
        open_search(h);
        choose_directory(h, "app");
        set_mask(h, "*.php");
        let badge = "в app, *.php";
        assert_eq!(found_files(h), ["app/User.php", "app/UserTest.php"]);
        let cross = right_of(h, badge, 10.0);
        h.exec.move_pointer(cross);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(cross, Button::Left);
        search(h);
        assert_eq!((found_files(h).len(), scope(h)), (5, ""));
        assert!(!shows_text(h, badge));
    });
}

#[test]
fn scope_is_remembered_by_the_next_window() {
    in_both_orders(FILES, |h| {
        open_search(h);
        choose_directory(h, "app");
        set_mask(h, "*.php");
        h.key("Esc");
        assert!(h.prompt().is_none());
        h.key("Ctrl+Shift+F");
        search(h);
        assert_eq!(scope(h), "в app, *.php");
        assert_eq!(found_files(h), ["app/User.php", "app/UserTest.php"]);
    });
}

#[test]
fn tree_menu_searches_in_its_directory() {
    in_both_orders(FILES, |h| {
        h.resize(1300.0, 800.0);
        h.click_at(h.row("app"), Button::Right);
        let menu = h.see::<OpenMenu>(&()).unwrap();
        let item = |title| {
            menu.items
                .iter()
                .find(|item| item.text == t(title))
                .unwrap()
        };
        let find_item = item(UiText::FindInFolder);
        assert_eq!(find_item.detail, "app, с вложенными");
        assert_eq!(find_item.key, Some(KeyAction::FindProject));
        assert_eq!(
            item(UiText::ReplaceInFolder).key,
            Some(KeyAction::ReplaceProject)
        );
        h.type_in("найти в дир");
        h.key("Enter");
        h.type_in("id");
        search(h);
        assert_eq!((scope(h), found_files(h).len()), ("в app", 3));
        h.key("Esc");
        h.click_at(h.row("readme.md"), Button::Right);
        let menu = h.see::<OpenMenu>(&()).unwrap();
        assert!(
            !menu.texts().contains(&t(UiText::FindInFolder)),
            "у файла его нет"
        );
    });
}

#[test]
fn shortcut_in_the_tree_takes_the_selected_row() {
    in_both_orders(FILES, |h| {
        h.resize(1300.0, 800.0);
        h.click_row("app");
        h.settle();
        h.click_row("app/Http");
        h.key("Ctrl+Shift+R");
        let prompt = h.prompt().unwrap();
        assert_eq!(prompt.kind, SearchKind::Grep);
        assert!(prompt.replacement.is_some());
        assert_eq!(prompt.scope, "в app/Http");
        h.key("Esc");
        h.key("Up");
        h.key("Ctrl+Shift+F");
        assert_eq!(scope(h), "в app");
        h.key("Esc");
        // На файле - весь проект, хотя прошлый поиск шёл в директории.
        h.choose("readme.md");
        h.key("Ctrl+Shift+F");
        assert_eq!(scope(h), "");
    });
}

#[test]
fn replace_changes_only_the_files_of_the_scope() {
    in_both_orders(FILES, |h| {
        h.resize(1300.0, 800.0);
        h.open("app/User.php", false);
        h.key("Ctrl+Shift+R");
        h.type_in("key");
        h.key("Shift+Tab");
        h.type_in("id");
        search(h);
        choose_directory(h, "app");
        set_mask(h, "*.php");
        assert_eq!(found_files(h), ["app/User.php", "app/UserTest.php"]);
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        h.settle();
        let report = Phrase::Replaced { count: 3, files: 2 }.to_string();
        assert_eq!(h.notice(), Some((&*report, Tone::Done)));
        assert_eq!(
            h.text("app/User.php"),
            "key\nkey\n",
            "открытый - во вкладке"
        );
        assert_eq!(h.on_disk("app/UserTest.php"), "key\n");
        for untouched in ["app/Http/view.twig", "config/auth.php", "readme.md"] {
            assert_eq!(h.on_disk(untouched), "id\n", "{untouched}");
        }
    });
}

/// Замены не было ни на диске, ни в тексте файла, который открыт в предпросмотре.
fn assert_nothing_replaced(h: &Harness) {
    let mut open_count = 0;
    for (path, text) in FILES {
        assert_eq!(h.on_disk(path), *text, "{path}");
        let shown_text = h.text(path);
        if shown_text != "<закрыт>" {
            open_count += 1;
            assert_eq!(shown_text, *text, "{path}");
        }
    }
    assert!(open_count > 0, "предпросмотра нет");
}

/// Набранная, но не принятая директория: первое нажатие "Заменить все" принимает её, а заменять
/// начинает только следующее, когда найденное уже оттуда.
#[test]
fn replace_waits_until_the_typed_directory_is_searched() {
    in_both_orders(FILES, |h| {
        h.resize(1300.0, 800.0);
        h.key("Ctrl+Shift+R");
        h.type_in("key");
        h.key("Shift+Tab");
        h.type_in("id");
        search(h);
        h.key("Alt+D");
        h.work();
        h.type_in("config");
        h.key("Esc");
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        h.settle();
        assert_nothing_replaced(h);
        search(h);
        assert_eq!(scope(h), "в config");
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        h.settle();
        assert_eq!(h.text("config/auth.php"), "key\n", "он в предпросмотре");
        for (path, text) in FILES
            .iter()
            .filter(|(path, _)| !path.starts_with("config/"))
        {
            assert_eq!(h.on_disk(path), *text, "{path}");
        }
    });
}

/// Набранной директории нет: "Заменить все" не меняет и найденное в прежней.
#[test]
fn nothing_is_replaced_while_the_typed_directory_is_wrong() {
    in_both_orders(FILES, |h| {
        h.resize(1300.0, 800.0);
        h.key("Ctrl+Shift+R");
        h.type_in("key");
        h.key("Shift+Tab");
        h.type_in("id");
        search(h);
        h.key("Alt+D");
        h.work();
        h.type_in("нет");
        h.key("Esc");
        for _ in 0..2 {
            h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
            h.settle();
        }
        assert!(shows_text(h, t(UiText::NoSuchDirectory)));
        assert_eq!(found_files(h).len(), 5, "найденное прежнее");
        assert_nothing_replaced(h);
    });
}

/// В узком окне поля маски нет, и Tab в него не ведёт.
#[test]
fn tab_skips_the_field_without_a_place() {
    in_both_orders(FILES, |h| {
        open_search(h);
        for (width, field) in [(620.0, 0), (1300.0, 3)] {
            h.resize(width, 700.0);
            h.key("Tab");
            assert_eq!(h.prompt().unwrap().focused_field, field, "{width}");
        }
    });
}

#[test]
fn tab_goes_round_the_shown_fields() {
    in_both_orders(FILES, |h| {
        open_search(h);
        let focused_field = |h: &Harness| h.prompt().unwrap().focused_field;
        h.key("Tab");
        assert_eq!(focused_field(h), 3);
        h.key("Tab");
        assert_eq!(focused_field(h), 0, "других полей нет");
        choose_directory(h, "app");
        set_mask(h, "*.php");
        h.key("Enter");
        let mut fields = Vec::new();
        for _ in 0..3 {
            h.key("Tab");
            fields.push(focused_field(h));
            // Выбранная директория дополняется до слэша.
            if focused_field(h) == 2 {
                h.key("Tab");
                h.key("Backspace");
                h.key("Esc");
                h.key("Shift+Tab");
                h.key("Shift+Tab");
                fields.push(focused_field(h));
            }
        }
        // Второй раз - после правки директории: она ведёт к маске.
        assert_eq!(fields, [2, 3, 0, 2, 3]);
        // Дополненная директория ведёт к маске и сама.
        choose_directory(h, "config");
        while focused_field(h) != 2 {
            h.key("Tab");
        }
        h.key("Tab");
        assert_eq!(focused_field(h), 2, "директория дополнена");
        h.key("Tab");
        assert_eq!(focused_field(h), 3);
    });
}

/// Недавние маски и директории переживают перезапуск вместе с сеансом.
#[test]
fn recent_scopes_are_kept_in_the_session() {
    for is_order_reversed in [false, true] {
        let h = &mut Harness::new(FILES, is_order_reversed);
        open_search(h);
        choose_directory(h, "app/Http");
        set_mask(h, "*.php, *.twig");
        h.key("Esc");
        pass_save_deadline(h);
        let session = read_session(h).unwrap();
        assert!(session.contains("search-mask *.php, *.twig\n"), "{session}");
        assert!(session.contains("search-dir app/Http\n"), "{session}");
        let root = h.see::<crate::exec::view::Project>(&()).unwrap().clone();
        h.end_suddenly();
        let mut next = Harness::with_project(root, window(1300.0, 700.0), is_order_reversed);
        next.begin();
        next.settle();
        let recent = next.see::<RecentScopes>(&()).unwrap();
        assert_eq!(recent.masks, ["*.php, *.twig"]);
        assert_eq!(recent.directories, ["app/Http"]);
        next.check();
    }
}

/// В недавних уже была директория с новым именем: вторая такая же строка не нужна.
#[test]
fn renamed_directory_is_not_repeated_among_the_recent() {
    in_both_orders(FILES, |h| {
        open_search(h);
        choose_directory(h, "config");
        choose_directory(h, "app/Http");
        h.key("Esc");
        std::fs::remove_dir_all(h.path("config")).unwrap();
        h.rename("app/Http", "config");
        h.work();
        assert_eq!(h.see::<RecentScopes>(&()).unwrap().directories, ["config"]);
    });
}

/// Файлов в проекте больше предела: часть директорий в список не попала, и об этом сказано.
#[test]
fn cut_list_of_directories_says_so() {
    in_both_orders(FILES, |h| {
        open_search(h);
        h.truncate_scans();
        choose_directory(h, "app/Http");
        let expected_message = Phrase::WalkLimit(pepe_lib::search::files::MAX_FILES).to_string();
        assert_eq!(h.notice().map(|it| it.0), Some(&*expected_message));
    });
}

#[test]
fn recent_directory_follows_a_renamed_one() {
    in_both_orders(FILES, |h| {
        open_search(h);
        choose_directory(h, "app/Http");
        h.key("Esc");
        h.rename("app", "src");
        h.work();
        assert_eq!(
            h.see::<RecentScopes>(&()).unwrap().directories,
            ["src/Http"]
        );
        h.key("Ctrl+Shift+F");
        search(h);
        assert_eq!(scope(h), "в src/Http");
        assert!(shows_text(h, "view.twig"));
    });
}

#[test]
fn panicked_search_keeps_the_recent_masks() {
    fn search_masked(h: &mut Harness) {
        open_search(h);
        set_mask(h, "*.php");
        h.key("Enter");
    }
    fn use_the_scope(h: &mut Harness) {
        h.key("Alt+D");
        h.work();
        h.type_in("app");
        h.key("Down");
        h.key("Enter");
        search(h);
        h.key("Esc");
    }
    for call in [ComponentCall::Input, ComponentCall::Handle] {
        let panic_count = panic_at_every_point_in(
            FILES,
            (ComponentId::Search, call),
            (search_masked, use_the_scope),
            |h, panic_name| {
                h.settle();
                let masks = &h.see::<RecentScopes>(&()).unwrap().masks;
                assert_eq!(*masks, ["*.php"], "{panic_name}");
                assert!(!h.is_visible(&SCOPE_LIST), "{panic_name}");
            },
        );
        assert!(panic_count > 0, "{call:?}");
    }
}
