//! Аварийные копии правленых текстов: когда пишутся, когда удаляются и как их предлагают вернуть.

use std::{fs, path::PathBuf};

use pepe_lib::session::{projects::session_name, rescue_files};
use pepe_ui::text::{UiText, t};

use super::harness::{
    HEIGHT, Harness, WIDTH, in_both_orders, in_both_orders_from, in_both_orders_not_started, window,
};
use crate::{
    exec::{
        AfterExit,
        view::Project,
        work::{Answer, WorkQueue},
    },
    session::{
        msg::SessionMsg,
        view::{COPY_DELAY, COPY_RETRY_DELAY},
    },
    texts::{msg::TextsMsg, view::Text},
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n")];

/// Проходит время, за которое правки затихают, и все работы кончаются.
fn pass_copy_delay(h: &mut Harness) {
    h.advance_and_wake(COPY_DELAY);
    h.settle();
}

/// Ещё одно окно того же проекта.
fn second_window(h: &Harness, is_order_reversed: bool) -> Harness {
    let root = h.see::<Project>(&()).unwrap().clone();
    let mut second = Harness::with_project(root, window(WIDTH, HEIGHT), is_order_reversed);
    second.begin();

    second
}

#[test]
fn edit_returns_after_a_sudden_end() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::new(FILES, is_order_reversed);
        h.open("a.rs", false);
        h.key("x");
        pass_copy_delay(&mut h);
        h.end_suddenly();
        let mut next = second_window(&h, is_order_reversed);
        assert!(next.title().is_some(), "вопрос о спасённом");
        next.key("Enter");
        next.settle();
        assert_eq!(next.text("a.rs"), "xalpha\n");
        assert!(next.is_dirty("a.rs"));
        assert_eq!(next.on_disk("a.rs"), "alpha\n");
        // Копия прежнего окна уступает место копии нынешнего.
        pass_copy_delay(&mut next);
        assert_eq!(next.rescue_copy_count(), 1);
        next.key("Ctrl+S");
        next.settle();
        assert_eq!(next.rescue_copy_count(), 0);
        next.check();
    }
}

#[test]
fn copy_waits_until_the_edits_are_quiet() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        for _ in 0..3 {
            h.key("x");
            h.advance_and_wake(COPY_DELAY / 2);
            h.settle();
        }
        assert!(h.copied_files().is_empty(), "правки ещё идут");
        h.advance_and_wake(COPY_DELAY / 2);
        h.settle();
        assert_eq!(h.copied_files(), [h.path("a.rs")]);
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("xxxalpha\n"));
        let (now, deadline) = (h.exec.now(), h.exec.next_deadline());
        assert!(deadline.is_none_or(|at| at > now), "срок копии прошёл");
        // Прочие изменения текста и время новых копий не дают.
        h.key("Right");
        for _ in 0..3 {
            pass_copy_delay(h);
        }
        assert!(h.copied_files().is_empty());
    });
}

#[test]
fn edit_without_a_project_is_copied() {
    for is_order_reversed in [false, true] {
        let dir = Harness::folder(FILES);
        let mut h = Harness::with_root(
            dir,
            PathBuf::new(),
            window(WIDTH, HEIGHT),
            is_order_reversed,
        );
        h.begin();
        h.open("a.rs", false);
        h.key("x");
        pass_copy_delay(&mut h);
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("xalpha\n"));
        h.check();
    }
}

/// Копия каждого текста пишется один раз, хотя правки шли в двух.
#[test]
fn only_the_edited_text_is_copied_again() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.open("b.rs", false);
        h.key("y");
        pass_copy_delay(h);
        let mut copied_files = h.copied_files();
        copied_files.sort();
        assert_eq!(copied_files, [h.path("a.rs"), h.path("b.rs")]);
        h.key("z");
        pass_copy_delay(h);
        assert_eq!(h.copied_files(), [h.path("b.rs")]);
        assert_eq!(h.rescue_copy_count(), 2);
    });
}

#[test]
fn text_without_edits_has_no_copy() {
    let written: fn(&mut Harness) = |h| h.key("Ctrl+S");
    let undone: fn(&mut Harness) = |h| h.key("Ctrl+Z");
    let closed: fn(&mut Harness) = |h| {
        let paths = vec![h.path("a.rs")];
        h.exec.send(TextsMsg::CloseDiscarding { paths });
    };
    let exited: fn(&mut Harness) = |h| h.exec.send(SessionMsg::Exit(AfterExit::Quit));
    for (name, action) in [
        ("запись", written),
        ("отмена", undone),
        ("закрытие", closed),
        ("выход", exited),
    ] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            pass_copy_delay(h);
            assert_eq!(
                h.rescued_text("a.rs").as_deref(),
                Some("xalpha\n"),
                "{name}"
            );
            action(h);
            h.settle();
            assert_eq!(h.rescued_text("a.rs"), None, "{name}");
        });
        // Правки исчезли раньше, чем затихли: копия не пишется.
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            action(h);
            h.settle();
            pass_copy_delay(h);
            assert!(h.copied_files().is_empty(), "{name}");
        });
    }
}

#[test]
fn renamed_file_has_one_copy_under_its_new_name() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        pass_copy_delay(h);
        h.rename("a.rs", "c.rs");
        h.settle();
        pass_copy_delay(h);
        assert_eq!(h.rescued_text("a.rs"), None);
        assert_eq!(h.rescued_text("c.rs").as_deref(), Some("xalpha\n"));
    });
}

/// Копия открытого окна - не след сбоя.
#[test]
fn copy_of_an_open_window_is_not_offered_to_another() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::new(FILES, is_order_reversed);
        h.open("a.rs", false);
        h.key("x");
        pass_copy_delay(&mut h);
        let mut second = second_window(&h, is_order_reversed);
        assert_eq!(second.title(), None);
        second.open("a.rs", false);
        second.key("y");
        pass_copy_delay(&mut second);
        assert_eq!(h.rescue_copy_count(), 2);
        second.key("Ctrl+S");
        second.settle();
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("xalpha\n"));
        h.check();
        second.check();
    }
}

/// Запись файла не ждёт, пока запишется копия.
#[test]
fn save_does_not_wait_for_the_copy() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.advance_and_wake(COPY_DELAY);
        let works = h.exec.take_works().into_iter();
        let (copies, _): (Vec<_>, Vec<_>) =
            works.partition(|work| work.queue() == WorkQueue::Rescue);
        assert_eq!(copies.len(), 1);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert!(!h.is_dirty("a.rs"));
        let finished_works = copies.into_iter().map(|work| work.run(&*h.system));
        h.finish(finished_works.collect());
        h.settle();
        assert_eq!(h.rescued_text("a.rs"), None);
    });
}

/// После паники `Session` копия пишется, хотя назначенный срок потерян.
#[test]
fn copy_survives_a_panic_of_the_session() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.exec.panic_component(crate::exec::ComponentId::Session);
        h.settle();
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued_text("a.rs"), None);
    });
}

/// Паника `Session` отменила уже начатую запись копии, а сразу копия не записалась: она пишется
/// снова без новых правок.
#[test]
fn copy_cancelled_by_a_panic_is_written_again() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.advance_and_wake(COPY_DELAY);
        h.no_rescue(true);
        h.exec.panic_component(crate::exec::ComponentId::Session);
        assert_eq!(h.rescued_text("a.rs"), None);
        h.no_rescue(false);
        h.advance_and_wake(COPY_DELAY);
        h.settle();
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("xalpha\n"));
    });
}

#[test]
fn unreadable_copy_is_reported() {
    in_both_orders_not_started(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        let directory = h.state_file("recovery").join(session_name(&root));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("битая"), "/a.rs\n").unwrap();
        fs::write(directory.join(".целая.1.2.pepe-save"), "/a.rs\n1\nполо").unwrap();
        h.begin();
        assert_eq!(h.title(), None);
        let (text, _) = h.notice().expect("сообщение о копии");
        assert!(
            text.contains("битая") && !text.contains("целая.1"),
            "{text}"
        );
    });
}

/// Из двух копий одного файла возвращается новая, а прежняя остаётся до следующего запуска.
#[test]
fn newest_of_two_copies_is_restored() {
    in_both_orders_not_started(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        let directory = h.state_file("recovery").join(session_name(&root));
        for text in ["старая\n", "новая\n"] {
            rescue_files::write_abandoned(&directory, &h.path("a.rs"), text).unwrap();
        }
        h.begin();
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "новая\n");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("старая\n"));
    });
}

/// Восстановленные правки отброшены: в следующий раз о них не спросят.
#[test]
fn discarded_restored_text_is_forgotten() {
    let closed: fn(&mut Harness) = |h| {
        let paths = vec![h.path("a.rs")];
        h.exec.send(TextsMsg::CloseDiscarding { paths });
    };
    let exited: fn(&mut Harness) = |h| h.exec.send(SessionMsg::Exit(AfterExit::Quit));
    for action in [closed, exited] {
        for is_order_reversed in [false, true] {
            let mut h = Harness::not_started(FILES, is_order_reversed);
            let root = h.see::<Project>(&()).unwrap().clone();
            let directory = h.state_file("recovery").join(session_name(&root));
            rescue_files::write_abandoned(&directory, &h.path("a.rs"), "правка\n").unwrap();
            h.begin();
            h.key("Enter");
            h.settle();
            assert_eq!(h.text("a.rs"), "правка\n");
            action(&mut h);
            h.settle();
            assert_eq!(h.rescue_copy_count(), 0);
        }
    }
}

/// Запись на месте оборвал сбой: прежнее содержимое файла предлагают вернуть.
#[test]
fn backup_left_by_a_broken_write_is_offered() {
    in_both_orders_not_started(&[("a.rs", "alp")], |h| {
        let directory = h.state_file("backups");
        rescue_files::write_abandoned(&directory, &h.path("a.rs"), "alpha\n").unwrap();
        h.begin();
        assert!(h.title().is_some(), "вопрос о спасённом");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "alpha\n");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
        assert!(!directory.exists());
    });
}

/// Окно проекта с копией правки `a.rs`, оставшейся после сбоя, до открытия.
fn window_after_a_crash(is_order_reversed: bool) -> Harness {
    let h = Harness::not_started(FILES, is_order_reversed);
    let root = h.see::<Project>(&()).unwrap().clone();
    let directory = h.state_file("recovery").join(session_name(&root));
    rescue_files::write_abandoned(&directory, &h.path("a.rs"), "правка\n").unwrap();

    h
}

/// Файл после сбоя удалили: правки открываются без него, и запись создаёт файл заново.
#[test]
fn rescued_text_of_a_deleted_file_is_opened() {
    in_both_orders_from(window_after_a_crash, |h| {
        fs::remove_file(h.path("a.rs")).unwrap();
        h.begin();
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "правка\n");
        assert!(h.is_dirty("a.rs"));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "правка\n");
        assert_eq!(h.rescue_copy_count(), 0);
    });
}

/// Файл после сбоя на месте, но не читается: правки открыты, а писать ли поверх, решает
/// пользователь.
#[test]
fn rescued_text_of_an_unreadable_file_is_opened_with_a_question() {
    in_both_orders_from(window_after_a_crash, |h| {
        h.begin();
        h.no_reads(true);
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "правка\n");
        assert_eq!(h.questions(), 1);
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
    });
}

/// Файл после сбоя стал двоичным: правок в нём не показать, и копия остаётся до следующего запуска
/// даже после закрытия вкладки и выхода.
#[test]
fn copy_of_a_text_that_became_binary_is_kept() {
    in_both_orders_from(window_after_a_crash, |h| {
        fs::write(h.path("a.rs"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.begin();
        h.key("Enter");
        h.settle();
        let (notice, _) = h.notice().expect("сообщение о копии");
        assert!(notice.contains("a.rs"), "{notice}");
        h.close("a.rs");
        h.settle();
        h.exec.send(SessionMsg::Exit(AfterExit::Quit));
        h.settle();
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("правка\n"));
    });
}

/// Копия не записалась: об этом сказано один раз, а запись повторяется после паузы, пока не
/// удастся.
#[test]
fn copy_that_was_not_written_is_tried_again() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.no_rescue(true);
        h.key("x");
        pass_copy_delay(h);
        assert_eq!(h.rescued_text("a.rs"), None);
        let message = t(UiText::CopyNotWritten);
        assert_eq!(h.notice().map(|it| it.0), Some(message));
        h.key("Right");
        assert_eq!(h.notice(), None);
        h.advance_and_wake(COPY_RETRY_DELAY);
        h.settle();
        assert_eq!((h.copied_files().len(), h.notice()), (2, None));
        h.no_rescue(false);
        h.advance_and_wake(COPY_RETRY_DELAY);
        h.settle();
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("xalpha\n"));
        h.advance_and_wake(COPY_RETRY_DELAY);
        h.settle();
        assert_eq!(h.copied_files().len(), 1, "записанная не пишется снова");
    });
}

/// Паника застала правку до срока её копии, а копия не записалась: об этом сказано.
#[test]
fn refused_copy_at_a_panic_is_told() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.no_rescue(true);
        h.exec.panic_component(crate::exec::ComponentId::Search);
        assert_eq!(h.rescued_text("a.rs"), None);
        assert_eq!(h.notice().map(|it| it.0), Some(t(UiText::CopyNotWritten)));
    });
}

/// Набирают без остановки: копия пишется и посреди набора, а не только когда он затихнет.
#[test]
fn copy_does_not_wait_for_the_end_of_endless_typing() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        for _ in 0..30 {
            h.key("x");
            h.advance_and_wake(COPY_DELAY / 2);
            h.settle();
        }
        assert!(h.rescued_text("a.rs").is_some());
    });
}

/// Файл с отказавшей копией записан: об отказе следующей копии говорят снова.
#[test]
fn failure_after_the_unprotected_file_is_saved_is_told_again() {
    in_both_orders(FILES, |h| {
        let message = t(UiText::CopyNotWritten);
        h.no_rescue(true);
        h.open("a.rs", false);
        h.key("x");
        pass_copy_delay(h);
        assert_eq!(h.notice().map(|it| it.0), Some(message));
        h.key("Ctrl+S");
        h.settle();
        h.open("b.rs", false);
        h.key("y");
        assert_ne!(h.notice().map(|it| it.0), Some(message));
        pass_copy_delay(h);
        assert_eq!(h.notice().map(|it| it.0), Some(message));
    });
}

/// Копия одного файла не пишется, а копии другого пишутся: о сбое говорят один раз, а не после
/// каждой удачной записи.
#[test]
fn failure_of_one_copy_is_told_once_while_others_are_written() {
    in_both_orders(FILES, |h| {
        let notice = |h: &Harness| h.notice().map(|it| it.0.to_owned());
        let write_ended = |h: &mut Harness, name: &str, is_written: bool| {
            let path = h.path(name);
            let revision = h.see::<Text>(&path).unwrap().revision();
            h.exec.send(SessionMsg::CopyWritten {
                path,
                revision,
                answer: Answer::Fresh(is_written),
            });
        };
        for name in ["b.rs", "a.rs"] {
            h.open(name, false);
            h.key("x");
        }
        let message = Some(t(UiText::CopyNotWritten).to_owned());
        write_ended(h, "b.rs", false);
        assert_eq!(notice(h), message);
        h.key("y");
        assert_eq!(notice(h), None);
        write_ended(h, "a.rs", true);
        write_ended(h, "b.rs", false);
        assert_eq!(notice(h), None);
        write_ended(h, "b.rs", true);
        write_ended(h, "b.rs", false);
        assert_eq!(notice(h), message, "сбой после удачи - новый");
    });
}
