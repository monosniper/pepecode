//! Запись нескольких файлов, когда один из них записать нельзя, изменения снаружи перед записью и
//! паника `Disk` во время записи.

use pepe_lib::platform::{mode, set_mode};
use pepe_ui::text::{UiText, t};

use super::harness::{Harness, in_both_orders};
use crate::{
    disk::msg::DiskMsg,
    exec::{ComponentCall, ComponentId, view::FileQuestion},
    texts::{msg::TextsMsg, view::Text},
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("ro/b.rs", "beta\n")];

/// В записи отказывает поддельная система, а не права доступа, поэтому сценарий проверяет отказ и
/// под root.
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

/// Окно закрывают с записью двух файлов, один из которых только для чтения. Окно остаётся, первый
/// файл записан, а у второго остаются правки и появляется вопрос.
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
        assert!(
            !h.exec.should_close(),
            "окно закрыто с незаписанным: {:?}",
            h.notice()
        );
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.on_disk("ro/b.rs"), "beta\n");
        assert_eq!(
            (h.text("ro/b.rs"), h.dirty("ro/b.rs")),
            ("ybeta\n".into(), true)
        );
        assert_eq!(read_only_question(h, "ro/b.rs"), Some(true));
    });
}

/// Говорит ли вопрос о файле `name` о том, что файл только для чтения; `None` - вопроса нет.
fn read_only_question(h: &Harness, name: &str) -> Option<bool> {
    let question = h.see::<FileQuestion>(&(ComponentId::Disk, h.path(name)))?;

    Some(question.title == t(UiText::FileIsReadOnly))
}

/// Правит `ro/b.rs`, закрывает его для записи и нажимает Ctrl+S: на диске остаётся прежнее,
/// появляется вопрос.
fn save_read_only(h: &mut Harness) {
    h.open("ro/b.rs", false);
    h.key("y");
    set_mode(&h.path("ro/b.rs"), 0o400).unwrap();
    h.key("Ctrl+S");
    h.settle();
    assert_eq!(read_only_question(h, "ro/b.rs"), Some(true));
    assert_eq!(h.on_disk("ro/b.rs"), "beta\n");
}

#[test]
fn read_only_file_is_left_alone_by_enter_and_escape() {
    for answer in ["Enter", "Esc"] {
        in_both_orders(FILES, |h| {
            save_read_only(h);
            h.key(answer);
            h.settle();
            assert_eq!((h.questions(), h.on_disk("ro/b.rs")), (0, "beta\n".into()));
            assert_eq!(
                (h.text("ro/b.rs"), h.dirty("ro/b.rs")),
                ("ybeta\n".into(), true)
            );
            h.key("Ctrl+S");
            h.settle();
            assert_eq!(h.questions(), 1, "следующая запись спрашивает снова");
        });
    }
}

#[test]
fn agreed_write_replaces_the_read_only_file_and_keeps_its_mode() {
    in_both_orders(FILES, |h| {
        save_read_only(h);
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.questions(), h.dirty("ro/b.rs")), (0, false));
        assert_eq!(h.on_disk("ro/b.rs"), "ybeta\n");
        assert_eq!(mode(&h.path("ro/b.rs")).unwrap() & 0o777, 0o400);
        // Согласие действует только на одну запись.
        h.key("z");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.questions(), 1);
        assert_eq!(h.on_disk("ro/b.rs"), "ybeta\n");
    });
}

/// Файл, о котором спрашивали, снова можно писать, и следующая запись удалась: вопрос снимается.
#[test]
fn later_write_that_succeeded_takes_the_read_only_question_off() {
    in_both_orders(FILES, |h| {
        save_read_only(h);
        set_mode(&h.path("ro/b.rs"), 0o600).unwrap();
        h.exec.send(TextsMsg::SaveAnswered(vec![h.path("ro/b.rs")]));
        h.settle();
        assert_eq!((h.questions(), h.dirty("ro/b.rs")), (0, false));
        assert_eq!(h.on_disk("ro/b.rs"), "ybeta\n");
    });
}

/// Файл только для чтения изменён снаружи. Сначала вопрос об изменении, после "Записать свои" - о
/// защите. Согласие с обоими записывает файл, а новое изменение до второго ответа спрашивается
/// заново.
#[test]
fn foreign_change_and_read_only_are_asked_one_after_another() {
    for is_changed_again in [false, true] {
        in_both_orders(FILES, |h| {
            save_read_only(h);
            let rewrite_read_only = |h: &mut Harness, text: &str| {
                set_mode(&h.path("ro/b.rs"), 0o600).unwrap();
                h.change_on_disk("ro/b.rs", text);
                set_mode(&h.path("ro/b.rs"), 0o400).unwrap();
            };
            rewrite_read_only(h, "чужое\n");
            assert_eq!(read_only_question(h, "ro/b.rs"), Some(false));
            h.key("Left");
            h.key("Enter");
            h.settle();
            assert_eq!(read_only_question(h, "ro/b.rs"), Some(true));
            if is_changed_again {
                rewrite_read_only(h, "чужое ещё раз\n");
                assert_eq!(read_only_question(h, "ro/b.rs"), Some(false));
                return;
            }
            h.key("Left");
            h.key("Enter");
            h.settle();
            assert_eq!((h.questions(), h.dirty("ro/b.rs")), (0, false));
            assert_eq!(h.on_disk("ro/b.rs"), "ybeta\n");
        });
    }
}

/// Другая программа изменила файл после вопроса о правках, но до записи. Её изменение не затёрто,
/// правки остаются в тексте, окно и вкладка не закрываются, а "Записать мой" записывает правки.
#[test]
fn foreign_change_before_the_confirmed_write_is_not_overwritten() {
    for is_quit in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            match is_quit {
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

/// `Disk` запаниковал, пока файл пишется, после чего набрано ещё и нажато Ctrl+S: на диске всё
/// набранное, вопросов нет.
#[test]
fn panic_of_the_disk_during_the_write_then_save_again() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let first_write = h.run_works();
        h.panic_at(ComponentId::Disk, ComponentCall::Handle, 0);
        let path = h.path("ro/b.rs");
        h.exec.send(DiskMsg::ChatTranscript { path, live: false });
        h.assert_panicked();
        h.key("y");
        h.key("Ctrl+S");
        h.finish(first_write);
        h.settle();
        h.wait(3000);
        assert_eq!(h.questions(), 0);
        assert_eq!(h.on_disk("a.rs"), "xyalpha\n");
        assert!(!h.dirty("a.rs"));
    });
}

/// `Disk` запаниковал, пока файл пишется, после чего нажато Ctrl+W или Ctrl+Q: набранное остаётся в
/// тексте или записано.
#[test]
fn panic_of_the_disk_during_the_write_then_close() {
    for is_quit in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.key("Ctrl+S");
            let first_write = h.run_works();
            h.panic_at(ComponentId::Disk, ComponentCall::Handle, 0);
            let path = h.path("ro/b.rs");
            h.exec.send(DiskMsg::ChatTranscript { path, live: false });
            h.assert_panicked();
            h.key("y");
            match is_quit {
                true => h.quit(),
                false => h.key("Ctrl+W"),
            }
            h.finish(first_write);
            h.settle();
            h.wait(3000);
            let is_in_text = h.text("a.rs") == "xyalpha\n" && h.dirty("a.rs");
            let is_written = h.path("a.rs").exists() && h.on_disk("a.rs") == "xyalpha\n";
            assert!(
                is_in_text || is_written,
                "набранное пропало: {:?}",
                h.text("a.rs")
            );
        });
    }
}

/// После Ctrl+W или Ctrl+Q выбрано "Сохранить", и во время записи набрано ещё: вкладка и окно
/// остаются вместе с набранным.
#[test]
fn typed_during_the_confirmed_write_keeps_the_tab_and_the_window() {
    for is_quit in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            match is_quit {
                true => h.quit(),
                false => h.key("Ctrl+W"),
            }
            h.settle();
            h.key("Enter");
            let first_write = h.run_works();
            h.key("y");
            h.finish(first_write);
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

/// Во время записи Ctrl+Z вернул текст, который был на диске, затем нажато Ctrl+W или Ctrl+Q.
/// Пишется уже другой текст, поэтому нынешний считается несохранённым: без ответа ничего не
/// закрывается, а "Сохранить" записывает нынешний.
#[test]
fn undone_during_the_write_is_asked_about_on_close() {
    for is_quit in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.key("Ctrl+S");
            let first_write = h.run_works();
            h.key("Ctrl+Z");
            assert_eq!(h.text("a.rs"), "alpha\n");
            assert!(h.dirty("a.rs"), "на диск идёт другое");
            match is_quit {
                true => h.quit(),
                false => h.key("Ctrl+W"),
            }
            h.finish(first_write);
            h.settle();
            assert!(!h.exec.should_close());
            assert_eq!(h.text("a.rs"), "alpha\n", "вкладка на месте");
            assert!(h.title().is_some(), "о правках спрошено");
            h.key("Enter");
            h.settle();
            h.wait(3000);
            assert_eq!(h.on_disk("a.rs"), "alpha\n", "записано нынешнее");
            match is_quit {
                true => assert!(h.exec.should_close()),
                false => assert!(h.see::<Text>(&h.path("a.rs")).is_none()),
            }
        });
    }
}

/// Файл открытого текста стал двоичным: текст остаётся и правится, об этом сказано в строке
/// статуса.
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
        let notice_text = h
            .notice()
            .map(|(text, _)| text.to_owned())
            .unwrap_or_default();
        assert!(notice_text.contains("a.rs"), "{notice_text}");
        assert_eq!(h.questions(), 0);
    });
}
