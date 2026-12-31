//! Файлы на диске и в дереве: изменённые и удалённые снаружи файлы, перетаскивание, переименование
//! и отмена действий.

use std::fs;

use pepe_ui::{
    draw::parts::{Focus, Tone},
    text::{Phrase, UiText, Wording, shown, t},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::{Button, CursorIcon},
        view::AreaId,
    },
    file_ops::view::NameField,
    files::view::FileTree,
    popup::view::{Dialog, DialogView},
    search::view::TYPING_DELAY,
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "а"),
    ("b.txt", "б"),
    ("src/c.txt", "в foo"),
    ("src/in/d.txt", "г"),
];

/// Отдаёт фокус дереву и выбирает в нём строку `name`.
fn select_row(h: &mut Harness, path: &str) {
    h.choose(path);
    assert_eq!(h.see::<FileTree>(&()).unwrap().marked_count, 1);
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

fn exists(h: &Harness, path: &str) -> bool {
    h.path(path).exists()
}

fn notice_text(h: &Harness) -> Option<&str> {
    h.notice().map(|(text, _)| text)
}

fn question<'a>(h: &'a Harness, path: &str) -> &'a DialogView {
    let id = AreaId::FileQuestion((ComponentId::Disk, h.path(path)));

    h.see::<Dialog>(&id).expect("вопрос о файле")
}

fn button_names(dialog: &DialogView) -> Vec<&str> {
    dialog
        .buttons
        .iter()
        .map(|(name, _)| name.as_str())
        .collect()
}

/// Файл переехал, пока читался: он открывается по новому пути.
#[test]
fn file_moved_while_it_is_read_opens_at_its_new_path() {
    in_both_orders(&[("a.txt", "а\n")], |h| {
        h.ask_open("a.txt", false);
        let finished_reads = h.run_works();
        h.rename("a.txt", "b.txt");
        h.finish(finished_reads);
        h.settle();
        assert_eq!(h.tabs(), "!*b.txt|");
        assert_eq!(h.text("b.txt"), "а\n");
    });
}

/// Перенос строк, выбранный для закрытого файла, переезжает вместе с ним.
#[test]
fn wrap_of_a_closed_file_moves_with_it() {
    in_both_orders(&[("a.txt", &"слово ".repeat(200))], |h| {
        h.open("a.txt", false);
        let row_count = |h: &Harness, name: &str| h.rows(&h.text_area(name)).len();
        let unwrapped_count = row_count(h, "a.txt");
        h.key("Alt+Z");
        h.settle();
        let wrapped_count = row_count(h, "a.txt");
        assert!(wrapped_count > unwrapped_count);
        h.close("a.txt");
        h.rename("a.txt", "b.txt");
        h.settle();
        h.open("b.txt", false);
        assert_eq!(row_count(h, "b.txt"), wrapped_count);
    });
}

/// Изменённый на диске файл не читается: без правок об этом один раз сказано в строке статуса, а
/// при правках появляется вопрос.
#[test]
fn changed_file_that_is_not_read_is_reported_once_or_asked_about_with_edits() {
    in_both_orders(&[("a.rs", "alpha\n"), ("b.rs", "beta\n")], |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.key("x");
        let read_count = h.reads();
        h.rewrite("a.rs", "с диска\n");
        h.no_reads(true);
        h.watched(&["a.rs"]);
        h.settle();
        let path = h.path("a.rs");
        let error =
            Wording::from(Phrase::NotRead(shown(path.display()))).because(UiText::NoPermission);
        assert_eq!(h.notice(), Some((&*error.to_string(), Tone::Error)));
        assert_eq!((h.text("a.rs"), h.questions()), ("alpha\n".into(), 0));
        assert_eq!(h.reads(), read_count + 1);
        h.key("Esc");
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.reads(), read_count + 1, "отметка запомнена");
        // При правках задаётся тот же вопрос, что и об изменённом файле.
        h.rewrite("b.rs", "с диска\n");
        h.watched(&["b.rs"]);
        h.settle();
        assert_eq!(h.questions(), 1);
        let dialog = question(h, "b.rs");
        assert_eq!(dialog.title, t(UiText::FileChangedOnDisk));
        assert_eq!(
            (h.text("b.rs"), h.is_dirty("b.rs")),
            ("xbeta\n".into(), true)
        );
        h.no_reads(false);
    });
}

/// Вопрос упоминает несохранённые правки только тогда, когда они есть; основная кнопка стоит
/// последней и выбрана сразу.
#[test]
fn disk_question_tells_of_unsaved_edits_only_when_there_are_some() {
    in_both_orders(
        &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")],
        |h| {
            let edits_phrase = "несохранённые правки";
            h.open("a.rs", false);
            h.key("x");
            h.open("b.rs", false);
            h.open("c.rs", false);
            h.key("y");
            fs::remove_file(h.path("a.rs")).unwrap();
            fs::remove_file(h.path("b.rs")).unwrap();
            h.rewrite("c.rs", "с диска\n");
            h.watched(&["a.rs", "b.rs", "c.rs"]);
            h.settle();
            assert_eq!(h.questions(), 3);
            let deleted_with_edits = question(h, "a.rs");
            assert_eq!(deleted_with_edits.title, t(UiText::FileDeletedFromDisk));
            assert_eq!(deleted_with_edits.text, t(UiText::DeletedWithEdits));
            assert!(deleted_with_edits.text.contains(edits_phrase));
            assert_eq!(
                button_names(deleted_with_edits),
                [t(UiText::SaveAgain), t(UiText::CloseTab), t(UiText::Later)]
            );
            assert_eq!(deleted_with_edits.focus, Focus::Button(2));
            let deleted_unedited = question(h, "b.rs");
            assert_eq!(deleted_unedited.text, t(UiText::DeletedTabCloses));
            assert!(!deleted_unedited.text.contains(edits_phrase));
            assert_eq!(button_names(deleted_unedited), [t(UiText::CloseTab)]);
            let changed = question(h, "c.rs");
            assert!(changed.text.contains(edits_phrase));
            assert_eq!(
                button_names(changed),
                [
                    t(UiText::WriteOwn),
                    t(UiText::TakeFromDisk),
                    t(UiText::Later)
                ]
            );
            assert_eq!(changed.focus, Focus::Button(2));
        },
    );
}

/// Вопрос о файле с правками появляется посреди набора: ни Enter, ни Esc правок не отбрасывают и
/// чужого не затирают, а запись спрашивает снова.
#[test]
fn key_meant_for_the_text_loses_neither_the_edits_nor_the_file() {
    for key in ["Enter", "Esc"] {
        in_both_orders(FILES, |h| {
            h.open("a.txt", false);
            h.key("x");
            let edited = h.text("a.txt");
            h.change_on_disk("a.txt", "с диска\n");
            assert_eq!(h.questions(), 1);
            h.key(key);
            h.settle();
            assert_eq!(h.questions(), 0, "{key}");
            assert_eq!((h.text("a.txt"), h.is_dirty("a.txt")), (edited, true));
            assert_eq!(h.on_disk("a.txt"), "с диска\n");
            h.key("Ctrl+S");
            h.settle();
            assert_eq!(h.questions(), 1, "запись спрашивает снова");
            assert_eq!(h.on_disk("a.txt"), "с диска\n");
        });
    }
}

/// Директорию нельзя бросить ни в неё саму, ни в её вложенную директорию: отпущенная там, она остаётся на
/// месте.
#[test]
fn folder_is_not_dropped_into_itself_or_its_inner_folder() {
    in_both_orders(FILES, |h| {
        h.click_row("src");
        h.click_row("src/in");
        let drop_target = |h: &Harness| h.see::<FileTree>(&()).unwrap().drop_target.clone();
        h.exec.press(h.row("src"), Button::Left);
        h.exec.move_pointer(h.row("src/in"));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing, "протяжка идёт");
        assert_eq!(drop_target(h), None, "во вложенную");
        h.exec.move_pointer(h.row("src"));
        assert_eq!(drop_target(h), None, "в себя");
        h.exec.move_pointer(h.row("src/in/d.txt"));
        assert_eq!(drop_target(h), None);
        let inner_folder = h.row("src/in");
        h.exec.move_pointer(inner_folder);
        h.exec.release(inner_folder, Button::Left);
        h.settle();
        assert!(exists(h, "src/in/d.txt") && exists(h, "src/c.txt"));
        assert!(!exists(h, "src/in/src"));
        assert_eq!(h.tree()[0], "src<*");
        // Esc отменяет перетаскивание, и директория, отпущенная над чужой строкой, не переносится.
        h.exec.press(h.row("src/in"), Button::Left);
        h.exec.move_pointer(h.row("b.txt"));
        h.key("Esc");
        h.exec.release(h.row("b.txt"), Button::Left);
        h.settle();
        assert!(exists(h, "src/in/d.txt"));
    });
}

/// Находит строку по всему проекту и файл по имени, затем переименовывает директорию `src` в `lib`.
fn find_and_rename(h: &mut Harness) {
    h.grep("foo");
    h.work();
    assert_eq!(h.prompt().unwrap().rows.unwrap().count, 1);
    h.key("Esc");
    h.key("Ctrl+Shift+N");
    h.type_in("c.txt");
    h.work();
    h.key("Esc");
    select_row(h, "src");
    h.key("Shift+F6");
    enter_name(h, "lib");
    assert!(exists(h, "lib/c.txt"));
}

/// После переименования директории найденное открывается по новому пути - и в поиске по проекту, и в
/// поиске файла.
#[test]
fn found_lines_lead_to_the_new_path_of_a_renamed_folder() {
    in_both_orders(FILES, |h| {
        find_and_rename(h);
        h.watched_as(&[("src", false), ("lib", true)]);
        h.settle();
        h.key("Ctrl+Shift+F");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        h.key("Enter");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "!*c.txt|");
        assert_eq!(h.text("lib/c.txt"), "в foo");
        h.close("lib/c.txt");
        h.settle();
        h.key("Ctrl+Shift+N");
        h.type_in("c.txt");
        h.work();
        h.key("Enter");
        h.work();
        assert_eq!(h.text("lib/c.txt"), "в foo");
        assert_eq!(h.text("src/c.txt"), "<закрыт>");
    });
}

/// Найденные по проекту строки получают новый путь сразу, не дожидаясь события слежки за каталогом.
#[test]
fn found_lines_move_with_the_renamed_folder_at_once() {
    in_both_orders(FILES, |h| {
        find_and_rename(h);
        // Из дерева поиск пошёл бы в выбранной директории.
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        h.work();
        h.key("Enter");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.text("lib/c.txt"), "в foo");
    });
}

/// Поле имени выделяет всё до последнего расширения, а имя, которое начинается с точки, - целиком.
#[test]
fn rename_field_selects_the_stem_before_the_last_dot() {
    in_both_orders(&[("archive.tar.gz", "а"), (".env", "б")], |h| {
        let selection = |h: &Harness| h.see::<NameField>(&()).unwrap().selection;
        select_row(h, "archive.tar.gz");
        h.key("Shift+F6");
        assert_eq!(selection(h), Some((0, 11)));
        enter_name(h, "x");
        assert!(exists(h, "x.gz") && !exists(h, "archive.tar.gz"));
        select_row(h, ".env");
        h.key("Shift+F6");
        assert_eq!(selection(h), Some((0, 4)));
        enter_name(h, "y");
        assert!(exists(h, "y") && !exists(h, ".env"));
    });
}

/// Повтор отменённого копирования возвращает копию из корзины с прежним текстом.
#[test]
fn redo_brings_the_undone_copy_back() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.key("Ctrl+C");
        press_key(h, "Ctrl+V");
        assert!(exists(h, "a копия.txt"));
        select_row(h, "b.txt");
        press_key(h, "Ctrl+Z");
        assert!(!exists(h, "a копия.txt"));
        press_key(h, "Ctrl+Shift+Z");
        assert_eq!(h.on_disk("a копия.txt"), "а");
        assert!(
            h.tree().iter().any(|row| row.starts_with("a копия.txt")),
            "{:?}",
            h.tree()
        );
    });
}

/// Отмена создания директории убирает и созданные для неё директории, а повтор создаёт их снова.
#[test]
fn undone_creation_removes_the_new_folders_too() {
    in_both_orders(FILES, |h| {
        select_row(h, "a.txt");
        h.start_new_folder();
        enter_name(h, "new/b");
        assert!(exists(h, "new/b"));
        select_row(h, "a.txt");
        press_key(h, "Ctrl+Z");
        assert!(!exists(h, "new"), "{:?}", notice_text(h));
        press_key(h, "Ctrl+Shift+Z");
        assert!(exists(h, "new/b"), "{:?}", notice_text(h));
    });
}
