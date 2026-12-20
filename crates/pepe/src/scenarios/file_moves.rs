//! Файлы на диске и в дереве: сверка изменённого, вопрос об удалённом, перенос, имя, отмена.

use std::fs;

use pepe_ui::{
    draw::base::{Focus, Tone},
    text::{Phrase, Text as Label, t},
};

use super::harness::{Harness, both};
use crate::{
    exec::{
        Part,
        input::{Button, Cursor},
        view::AreaId,
    },
    file_ops::view::Naming,
    files::view::Tree,
    popup::view::{Dialog, DialogView},
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "а"),
    ("b.txt", "б"),
    ("src/c.txt", "в foo"),
    ("src/in/d.txt", "г"),
];

/// Клавиши - дереву, выбрана строка `name`.
fn at(h: &mut Harness, name: &str) {
    h.choose(name);
    assert_eq!(h.see::<Tree>(&()).unwrap().marked, 1);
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

fn exists(h: &Harness, name: &str) -> bool {
    h.path(name).exists()
}

fn said(h: &Harness) -> Option<&str> {
    h.notice().map(|(text, _)| text)
}

fn question<'a>(h: &'a Harness, name: &str) -> &'a DialogView {
    let id = AreaId::Standing((Part::Disk, h.path(name)));

    h.see::<Dialog>(&id).expect("вопрос о файле")
}

fn buttons(dialog: &DialogView) -> Vec<&str> {
    dialog
        .buttons
        .iter()
        .map(|(name, _)| name.as_str())
        .collect()
}

/// Изменённый на диске файл не читается: без правок - отказ в строке статуса один раз, с
/// правками - вопрос.
#[test]
fn changed_file_that_is_not_read_is_told_once_or_asked_about_with_edits() {
    both(&[("a.rs", "alpha\n"), ("b.rs", "beta\n")], |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.key("x");
        let reads = h.reads();
        h.rewrite("a.rs", "с диска\n");
        h.no_reads(true);
        h.watched(&["a.rs"]);
        h.settle();
        let path = h.path("a.rs");
        let error = Phrase::NotRead {
            path: &path.display(),
            error: &"нет прав",
        };
        assert_eq!(h.notice(), Some((&*error.to_string(), Tone::Error)));
        assert_eq!((h.text("a.rs"), h.questions()), ("alpha\n".into(), 0));
        assert_eq!(h.reads(), reads + 1);
        h.key("Esc");
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.reads(), reads + 1, "отметка запомнена");
        // С правками - вопрос, как об изменённом.
        h.rewrite("b.rs", "с диска\n");
        h.watched(&["b.rs"]);
        h.settle();
        assert_eq!(h.questions(), 1);
        let dialog = question(h, "b.rs");
        assert_eq!(dialog.title, t(Label::FileChangedOnDisk));
        assert_eq!((h.text("b.rs"), h.dirty("b.rs")), ("xbeta\n".into(), true));
        h.no_reads(false);
    });
}

/// Пояснение вопроса говорит о несохранённых правках тогда и только тогда, когда они есть;
/// основная кнопка - последняя и выбрана сразу.
#[test]
fn disk_question_tells_of_unsaved_edits_only_when_there_are_some() {
    both(
        &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")],
        |h| {
            let edits = "несохранённые правки";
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
            let deleted = question(h, "a.rs");
            assert_eq!(deleted.title, t(Label::FileDeletedFromDisk));
            assert_eq!(deleted.text, t(Label::DeletedWithEdits));
            assert!(deleted.text.contains(edits));
            assert_eq!(buttons(deleted), [t(Label::SaveAgain), t(Label::CloseTab)]);
            assert_eq!(deleted.focus, Focus::Button(1));
            let clean = question(h, "b.rs");
            assert_eq!(clean.text, t(Label::DeletedTabCloses));
            assert!(!clean.text.contains(edits));
            assert_eq!(buttons(clean), [t(Label::CloseTab)]);
            let changed = question(h, "c.rs");
            assert!(changed.text.contains(edits));
            assert_eq!(
                buttons(changed),
                [t(Label::WriteMine), t(Label::TakeFromDisk)]
            );
            assert_eq!(changed.focus, Focus::Button(1));
        },
    );
}

/// Папка над собой и над своей вложенной папкой - не место сброса; отпущенная там, она на месте.
#[test]
fn folder_is_not_dropped_into_itself_or_its_inner_folder() {
    both(FILES, |h| {
        h.click_row("src");
        h.click_row("src/in");
        let drop = |h: &Harness| h.see::<Tree>(&()).unwrap().drop.clone();
        h.exec.press(h.row("src"), Button::Left);
        h.exec.pointer(h.row("src/in"));
        assert_eq!(h.exec.cursor(), Cursor::Grabbing, "протяжка идёт");
        assert_eq!(drop(h), None, "во вложенную");
        h.exec.pointer(h.row("src"));
        assert_eq!(drop(h), None, "в себя");
        h.exec.pointer(h.row("src/in/d.txt"));
        assert_eq!(drop(h), None);
        let inner = h.row("src/in");
        h.exec.pointer(inner);
        h.exec.release(inner, Button::Left);
        h.settle();
        assert!(exists(h, "src/in/d.txt") && exists(h, "src/c.txt"));
        assert!(!exists(h, "src/in/src"));
        assert_eq!(h.tree()[0], "src<*");
        // Esc отменяет протяжку: отпущенное над чужой папкой не переносится.
        h.exec.press(h.row("src/in"), Button::Left);
        h.exec.pointer(h.row("b.txt"));
        h.key("Esc");
        h.exec.release(h.row("b.txt"), Button::Left);
        h.settle();
        assert!(exists(h, "src/in/d.txt"));
    });
}

/// Найдено по проекту и в поиске файла, затем папка `src` переименована в `lib`.
fn found_and_renamed(h: &mut Harness) {
    h.grep("foo");
    h.work();
    assert_eq!(h.prompt().unwrap().rows.unwrap().count, 1);
    h.key("Esc");
    h.key("Ctrl+Shift+N");
    h.type_in("c.txt");
    h.work();
    h.key("Esc");
    at(h, "src");
    h.key("Shift+F6");
    name(h, "lib");
    assert!(exists(h, "lib/c.txt"));
}

/// Найденное открывается по новому пути переименованной папки: и по проекту, и поиском файла.
#[test]
fn found_lines_lead_to_the_new_path_of_a_renamed_folder() {
    both(FILES, |h| {
        found_and_renamed(h);
        h.watched_as(&[("src", false), ("lib", true)]);
        h.settle();
        h.key("Ctrl+Shift+F");
        h.wait(120);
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

/// Строки найденного по проекту переезжают вместе с папкой сразу, до вести слежки.
#[test]
#[ignore = "ошибка: после переименования папки деревом прежний список поиска по проекту ведёт на старый путь, пока не скажет слежка: Enter закрывает окошко и ничего не открывает, а строки найденного должны переезжать с папкой сразу"]
fn found_lines_move_with_the_renamed_folder_at_once() {
    both(FILES, |h| {
        found_and_renamed(h);
        h.key("Ctrl+Shift+F");
        h.work();
        h.key("Enter");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.text("lib/c.txt"), "в foo");
    });
}

/// Поле имени выделяет основу без последнего расширения; у имени с точкой в начале - всё имя.
#[test]
fn rename_field_selects_the_stem_before_the_last_dot() {
    both(&[("archive.tar.gz", "а"), (".env", "б")], |h| {
        let selection = |h: &Harness| h.see::<Naming>(&()).unwrap().selection;
        at(h, "archive.tar.gz");
        h.key("Shift+F6");
        assert_eq!(selection(h), Some((0, 11)));
        name(h, "x");
        assert!(exists(h, "x.gz") && !exists(h, "archive.tar.gz"));
        at(h, ".env");
        h.key("Shift+F6");
        assert_eq!(selection(h), Some((0, 4)));
        name(h, "y");
        assert!(exists(h, "y") && !exists(h, ".env"));
    });
}

/// Повтор отменённой копии возвращает её из корзины с прежним текстом.
#[test]
fn redo_brings_the_undone_copy_back() {
    both(FILES, |h| {
        at(h, "a.txt");
        h.key("Ctrl+C");
        key(h, "Ctrl+V");
        assert!(exists(h, "a копия.txt"));
        at(h, "b.txt");
        key(h, "Ctrl+Z");
        assert!(!exists(h, "a копия.txt"));
        key(h, "Ctrl+Shift+Z");
        assert_eq!(h.on_disk("a копия.txt"), "а");
        assert!(
            h.tree().iter().any(|row| row.starts_with("a копия.txt")),
            "{:?}",
            h.tree()
        );
    });
}

/// Отмена созданного файла убирает и созданные для него папки; повтор создаёт их снова.
#[test]
fn undone_creation_removes_the_new_folders_too() {
    both(FILES, |h| {
        at(h, "a.txt");
        key(h, "Insert");
        name(h, "new/b.txt");
        assert!(exists(h, "new/b.txt"));
        at(h, "a.txt");
        key(h, "Ctrl+Z");
        assert!(!exists(h, "new"), "{:?}", said(h));
        key(h, "Ctrl+Shift+Z");
        assert!(exists(h, "new/b.txt"), "{:?}", said(h));
    });
}
