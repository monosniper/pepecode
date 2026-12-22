//! Запись нескольких файлов с отказом одного, изменение снаружи перед записью,
//! паника `Disk` посреди записи.

use pepe_lib::platform::set_mode;

use super::harness::in_both_orders;
use crate::{
    disk::msg::DiskMsg,
    exec::{ComponentCall, ComponentId},
    texts::view::Text,
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("ro/b.rs", "beta\n")];

/// То же без прав доступа: отказ записи поддельной системы, он и под root.
#[test]
fn quit_with_one_refused_write_keeps_the_window_and_the_edits() {
    in_both_orders(&[("a.rs", "alpha\n"), ("нельзя.rs", "beta\n")], |h| {
        h.open("a.rs", false);
        h.key("x");
        h.open("нельзя.rs", false);
        h.key("y");
        h.quit();
        h.key("Enter");
        h.settle();
        assert!(
            !h.exec.should_close(),
            "окно закрыто с незаписанным: {:?}",
            h.notice()
        );
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.on_disk("нельзя.rs"), "beta\n");
        assert_eq!(
            (h.text("нельзя.rs"), h.dirty("нельзя.rs")),
            ("ybeta\n".into(), true)
        );
    });
}

/// Окно закрывается с записью двух файлов, один не пишется: окно на месте, записанный на
/// диске, незаписанный правлен.
#[test]
fn quit_with_one_unwritable_file_keeps_the_window_and_the_edits() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.open("ro/b.rs", false);
        h.key("y");
        set_mode(&h.path("ro/b.rs"), 0o400).unwrap();
        h.quit();
        h.key("Enter");
        h.settle();
        set_mode(&h.path("ro/b.rs"), 0o600).unwrap();
        let state = (
            h.on_disk("a.rs"),
            h.on_disk("ro/b.rs"),
            h.text("ro/b.rs"),
            h.dirty("ro/b.rs"),
        );
        assert!(
            !h.exec.should_close(),
            "окно закрыто с незаписанным: {state:?} {:?}",
            h.notice()
        );
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.on_disk("ro/b.rs"), "beta\n");
        assert_eq!(
            (h.text("ro/b.rs"), h.dirty("ro/b.rs")),
            ("ybeta\n".into(), true)
        );
    });
}

/// Файл сменила другая программа после вопроса о правках и до записи: изменение снаружи не затёрто,
/// правки в тексте, окно и вкладка на месте; "Записать мой" пишет их.
#[test]
fn foreign_change_before_the_confirmed_write_is_not_overwritten() {
    for quit in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            match quit {
                true => h.quit(),
                false => h.key("Ctrl+W"),
            }
            h.settle();
            h.rewrite("a.rs", "чужое, длиннее\n");
            h.key("Enter");
            h.settle();
            assert!(!h.exec.should_close());
            assert_eq!(h.on_disk("a.rs"), "чужое, длиннее\n");
            assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("xalpha\n".into(), true));
            assert_eq!(h.questions(), 1, "вопрос о перемене");
            h.key("Left");
            h.key("Enter");
            h.settle();
            assert_eq!(h.on_disk("a.rs"), "xalpha\n");
            assert!(!h.dirty("a.rs"));
        });
    }
}

/// `Disk` запаниковал, пока файл пишется; набрано ещё и записано снова: на диске всё набранное,
/// вопросов нет.
#[test]
fn panic_of_the_disk_during_the_write_then_save_again() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let first = h.run_works();
        h.panic_at(ComponentId::Disk, ComponentCall::Handle, 0);
        let path = h.path("ro/b.rs");
        h.exec.send(DiskMsg::ChatTranscript { path, live: false });
        h.assert_panicked();
        h.key("y");
        h.key("Ctrl+S");
        h.finish(first);
        h.settle();
        h.wait(3000);
        assert_eq!(h.questions(), 0);
        assert_eq!(h.on_disk("a.rs"), "xyalpha\n");
        assert!(!h.dirty("a.rs"));
    });
}

/// `Disk` запаниковал, пока файл пишется, затем Ctrl+W и Ctrl+Q: ни вкладка, ни окно не закрыты без
/// записанного.
#[test]
fn panic_of_the_disk_during_the_write_then_close() {
    for quit in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.key("Ctrl+S");
            let first = h.run_works();
            h.panic_at(ComponentId::Disk, ComponentCall::Handle, 0);
            let path = h.path("ro/b.rs");
            h.exec.send(DiskMsg::ChatTranscript { path, live: false });
            h.assert_panicked();
            h.key("y");
            match quit {
                true => h.quit(),
                false => h.key("Ctrl+W"),
            }
            h.finish(first);
            h.settle();
            h.wait(3000);
            let kept = h.text("a.rs") == "xyalpha\n" && h.dirty("a.rs");
            let written = h.path("a.rs").exists() && h.on_disk("a.rs") == "xyalpha\n";
            assert!(kept || written, "набранное пропало: {:?}", h.text("a.rs"));
        });
    }
}

/// Ctrl+W, "Сохранить", во время записи набрано ещё: вкладка остаётся с набранным; Ctrl+Q,
/// "Сохранить", набрано во время записи: окно остаётся.
#[test]
fn typed_during_the_confirmed_write_keeps_the_tab_and_the_window() {
    for quit in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            match quit {
                true => h.quit(),
                false => h.key("Ctrl+W"),
            }
            h.settle();
            h.key("Enter");
            let first = h.run_works();
            h.key("y");
            h.finish(first);
            h.settle();
            assert!(!h.exec.should_close());
            assert_eq!(h.on_disk("a.rs"), "xalpha\n");
            assert_eq!(
                (h.text("a.rs"), h.dirty("a.rs")),
                ("xyalpha\n".into(), true)
            );
        });
    }
}

/// Ctrl+S, во время записи Ctrl+Z до того, что на диске, затем Ctrl+W или Ctrl+Q: текст не тот,
/// что пишется, - не сохранён. Без ответа не закрыто ничего, "Сохранить" дописывает нынешнее.
#[test]
fn undone_during_the_write_is_asked_about_on_close() {
    for quit in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.key("Ctrl+S");
            let first = h.run_works();
            h.key("Ctrl+Z");
            assert_eq!(h.text("a.rs"), "alpha\n");
            assert!(h.dirty("a.rs"), "на диск идёт другое");
            match quit {
                true => h.quit(),
                false => h.key("Ctrl+W"),
            }
            h.finish(first);
            h.settle();
            assert!(!h.exec.should_close());
            assert_eq!(h.text("a.rs"), "alpha\n", "вкладка на месте");
            assert!(h.title().is_some(), "о правках спрошено");
            h.key("Enter");
            h.settle();
            h.wait(3000);
            assert_eq!(h.on_disk("a.rs"), "alpha\n", "записано нынешнее");
            match quit {
                true => assert!(h.exec.should_close()),
                false => assert!(h.see::<Text>(&h.path("a.rs")).is_none()),
            }
        });
    }
}

/// Файл открытого текста стал не текстом: текст на месте и правится, об этом сказано.
#[test]
fn file_that_is_no_longer_text_keeps_the_text() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        std::fs::write(h.path("a.rs"), [0u8, 159, 146, 150, 0, 255, 0, 1]).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        let text = h.see::<Text>(&h.path("a.rs")).unwrap();
        assert!(text.supported, "текст заменён не текстом");
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("alpha\n".into(), false));
        let said = h
            .notice()
            .map(|(text, _)| text.to_owned())
            .unwrap_or_default();
        assert!(said.contains("a.rs"), "{said}");
        assert_eq!(h.questions(), 0);
    });
}
