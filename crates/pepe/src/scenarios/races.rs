//! Сценарии работ, чей итог пришёл не вовремя: чтения, записи, проверки файлов, ответа сервера, а
//! также выхода во время записи.

use std::time::Duration;

use pepe_core::TextPosition;

use super::{
    harness::{CLOSE, Harness, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    exec::{view::AreaId, work::WorkQueue},
    panes::view::ShownFiles,
    servers::{msg::QuestionKind, view::TYPING_DELAY},
    texts::{msg::TextsMsg, view::Text},
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n")];

/// Открывает другой проект - каталог `name` внутри прежнего.
fn switch_project(h: &mut Harness, name: &str) {
    let root = h.path(name);
    std::fs::create_dir_all(&root).unwrap();
    h.exec.set_project(root);
}

/// Закрывает текст вместе с правками, не спрашивая.
fn close_discarding(h: &mut Harness, name: &str) {
    let paths = vec![h.path(name)];
    h.exec.send(TextsMsg::CloseDiscarding { paths });
}

fn server_answers(h: &Harness) -> Vec<Option<String>> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |log| log.answers.clone())
}

#[test]
fn read_of_the_closed_project_opens_nothing() {
    in_both_orders(FILES, |h| {
        h.ask_open("a.rs", false);
        let finished_reads = h.run_works();
        switch_project(h, "другой");
        h.finish(finished_reads);
        h.settle();
        assert_eq!(h.text("a.rs"), "<закрыт>");
    });
}

#[test]
fn file_left_and_opened_again_while_read_is_opened_once() {
    let leave_actions: [fn(&mut Harness); 2] =
        [|h| switch_project(h, "другой"), |h| h.close("a.rs")];
    for leave in leave_actions {
        in_both_orders(FILES, |h| {
            h.ask_open("a.rs", false);
            let first_reads = h.run_works();
            leave(h);
            h.ask_open("a.rs", false);
            let second_reads = h.run_works();
            h.finish(first_reads);
            assert_eq!(h.text("a.rs"), "<закрыт>", "прежнее чтение заменено");
            h.finish(second_reads);
            h.key("x");
            h.settle();
            assert_eq!((h.text("a.rs"), h.reads()), ("xalpha\n".into(), 2));
        });
    }
}

#[test]
fn file_being_read_is_not_read_again_and_is_shown_as_asked_last() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        h.ask_open("a.rs", false);
        let finished_reads = h.run_works();
        h.ask_open("a.rs", true);
        assert!(h.run_works().is_empty(), "читается");
        h.finish(finished_reads);
        h.settle();
        assert_eq!(h.reads(), 2);
        let shown_files = h.see::<ShownFiles>(&()).unwrap();
        assert_eq!(shown_files.active(), Some(&h.path("a.rs")));
        assert_eq!(h.tabs(), "*b.rs|!*a.rs");
    });
}

/// Ревизию прочитанного с диска сверяет владелец текста, кто бы ему это прочитанное ни прислал.
#[test]
fn text_from_disk_for_a_former_revision_is_dropped() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let path = h.path("a.rs");
        let text = h.see::<Text>(&path).unwrap();
        let (revision, stamp) = (text.revision(), text.disk);
        h.key("x");
        let buffer = pepe_core::Buffer::open(&path).unwrap();
        h.exec.send(TextsMsg::Reload {
            path,
            revision,
            buffer,
            detected_indentation: pepe_core::IndentationLayer::default(),
            stamp,
        });
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Чтение, начатое ответом на вопрос о прежнем открытии файла, не снимает вопроса о новом.
#[test]
fn taken_for_the_former_question_leaves_the_new_one() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "раз\n");
        h.key("Enter");
        let finished_reads = h.run_works();
        close_discarding(h, "a.rs");
        h.open("a.rs", false);
        h.key("y");
        h.change_on_disk("a.rs", "два три\n");
        assert_eq!(h.questions(), 1);
        h.finish(finished_reads);
        // Курсор стоит там, где был при закрытии.
        assert_eq!((h.questions(), h.text("a.rs")), (1, "рyаз\n".into()));
    });
}

#[test]
fn file_that_cannot_be_read_is_not_read_until_it_changes() {
    if !pepe_lib::platform::permissions_are_enforced() {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let reads = h.reads();
        h.rewrite("a.rs", "закрыт от чтения\n");
        let set_mode = |h: &Harness, mode| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(h.path("a.rs"), mode).unwrap();
        };
        set_mode(h, 0o000);
        for _ in 0..2 {
            h.watched(&["a.rs"]);
            h.settle();
            assert_eq!(h.reads(), reads + 1);
        }
        assert_eq!((h.text("a.rs"), h.questions()), ("alpha\n".into(), 0));
        set_mode(h, 0o600);
        h.change_on_disk("a.rs", "снова\n");
        assert_eq!(h.text("a.rs"), "снова\n");
    });
}

/// Проверка файлов началась до того, как текст взяли с диска, а кончилась после.
#[test]
fn check_overtaken_by_the_reload_asks_nothing() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let finished_reads = h.run_works();
        h.watched(&["a.rs"]);
        assert!(h.exec.receive_background());
        let finished_checks = h.run_works();
        h.finish(finished_reads);
        h.key("y");
        h.finish(finished_checks);
        assert_eq!((h.questions(), h.is_dirty("a.rs")), (0, true));
    });
}

/// Вопрос отменён, пока служба серверов держит его до паузы в наборе: ответа на него не будет.
#[test]
fn waiting_question_is_withdrawn_from_the_service() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec
            .send(ObserverProbeMsg::AskOnEdit(QuestionKind::Inlays(0..1)));
        h.key("x");
        h.exec.send(ObserverProbeMsg::Cancel);
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(server_answers(h), []);
        h.key("y");
        h.key("z");
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(
            server_answers(h),
            [Some("9 байт".into())],
            "ответ один - на последний"
        );
    });
}

#[test]
fn taken_from_disk_for_the_former_opening_is_dropped() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let reload_reads = h.run_works();
        assert_eq!(reload_reads.len(), 1);
        close_discarding(h, "a.rs");
        h.ask_open("a.rs", false);
        let open_reads = h.run_works();
        h.finish(open_reads);
        h.key("y");
        h.finish(reload_reads);
        assert_eq!(
            (h.text("a.rs"), h.is_dirty("a.rs")),
            ("сy диска\n".into(), true)
        );
    });
}

#[test]
fn written_for_the_former_opening_does_not_stamp_the_new_one() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let finished_writes = h.run_works();
        close_discarding(h, "a.rs");
        h.rewrite("a.rs", "записано другим\n");
        h.ask_open("a.rs", false);
        let finished_reads = h.run_works();
        h.finish(finished_reads);
        h.key("y");
        h.finish(finished_writes);
        h.settle();
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!((h.questions(), h.is_dirty("a.rs")), (0, true));
    });
}

/// Проверка файлов шла, пока файл записывался, и увидела уже записанное. Итог записи, который
/// меняет отметку файла у текста, приходит и до итога проверки, и после.
#[test]
fn check_overtaken_by_our_own_write_asks_nothing() {
    for is_check_first in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.watched_as(&[("a.rs", false)]);
            assert!(h.exec.receive_background());
            h.key("Ctrl+S");
            let works = h.exec.take_works();
            let (writes, other_works): (Vec<_>, Vec<_>) = works
                .into_iter()
                .partition(|work| work.queue() == WorkQueue::Writes);
            let (checks, other_works) = other_works
                .into_iter()
                .partition(|work| work.queue() == WorkQueue::Reads);
            let run_all = |h: &Harness, works: Vec<crate::exec::work::RunnableWork>| {
                let run_one = |work: crate::exec::work::RunnableWork| work.run(&*h.system);

                works.into_iter().map(run_one).collect::<Vec<_>>()
            };
            let (finished_writes, finished_checks, other_finished) = (
                run_all(h, writes),
                run_all(h, checks),
                run_all(h, other_works),
            );
            h.finish(other_finished);
            assert_eq!((finished_writes.len(), finished_checks.len()), (1, 1));
            if is_check_first {
                h.finish(finished_checks);
                assert_eq!(h.questions(), 0);
                h.finish(finished_writes);
            } else {
                h.finish(finished_writes);
                h.key("y");
                h.finish(finished_checks);
            }
            h.settle();
            assert_eq!(h.questions(), 0);
            assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        });
    }
}

#[test]
fn save_asked_while_writing_writes_the_latest_text() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let first_writes = h.run_works();
        h.key("y");
        h.key("Ctrl+S");
        h.quit();
        h.finish(first_writes);
        assert!(!h.exec.should_close(), "вторая запись впереди");
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("a.rs"), "xyalpha\n");
    });
}

#[test]
fn question_asked_by_the_change_is_answered_about_the_changed_text() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(ObserverProbeMsg::AskOnEdit(QuestionKind::Hover(
            TextPosition { line: 0, column: 0 },
        )));
        h.key("x");
        h.settle();
        h.key("y");
        h.settle();
        let server_answers = server_answers(h);
        assert_eq!(server_answers.len(), 2);
        assert!(
            server_answers[0].as_ref().unwrap().starts_with("xalpha"),
            "{server_answers:?}"
        );
        assert!(
            server_answers[1].as_ref().unwrap().starts_with("xyalpha"),
            "{server_answers:?}"
        );
        // Сохранённый ответ для подсказки тоже относится к нынешнему тексту.
        h.point("a.rs", 0, 0);
        assert!(h.hint().unwrap().starts_with("xyalpha"));
    });
}

#[test]
fn three_signs_go_to_the_server_at_once_after_the_pause() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.take_notices();
        // Набраны пробелы, потому что на них дополнение не спрашивает сервер и не отправляет правку
        // раньше паузы.
        let key_interval = Duration::from_millis(100);
        for key in [" ", " ", " "] {
            h.key(key);
            h.advance_and_wake(key_interval);
            h.work();
        }
        h.advance_and_wake(TYPING_DELAY - key_interval - Duration::from_millis(1));
        h.work();
        assert!(h.take_notices().is_empty());
        h.wait(1);
        h.work();
        assert_eq!(h.take_notices(), ["change a.rs"]);
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert!(h.take_notices().is_empty());
    });
}

/// О записи сервер узнаёт сразу и после последней правки, даже если пауза набора ещё идёт.
#[test]
fn server_is_told_about_the_saved_file() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.take_notices();
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.take_notices(), ["change a.rs", "save a.rs"]);
        h.key("Ctrl+S");
        h.settle();
        assert!(h.take_notices().is_empty(), "записывать нечего");
    });
}

#[test]
fn hover_inside_the_pause_sends_the_text_first_and_the_pause_is_over() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.take_notices();
        h.key("x");
        h.point("a.rs", 0, 0);
        h.work();
        assert_eq!(h.take_notices(), ["change a.rs"]);
        h.work_on_replies();
        assert!(h.hint().unwrap().starts_with("xalpha"));
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert!(h.take_notices().is_empty(), "второй раз не отправлен");
    });
}

#[test]
fn question_about_the_file_waits_for_the_pause() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec
            .send(ObserverProbeMsg::AskOnEdit(QuestionKind::Inlays(0..1)));
        let former_outline = h.outline("a.rs");
        h.take_notices();
        h.key(" ");
        h.settle();
        assert!(h.take_notices().is_empty());
        assert_eq!(server_answers(h), []);
        assert_eq!(h.outline("a.rs"), former_outline);
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(server_answers(h), [Some("7 байт".into())]);
        let revision = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        assert_eq!(h.outline("a.rs"), Some((revision, "7 байт".into())));
    });
}

#[test]
fn long_answer_does_not_hold_the_next_edit() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.work();
        h.take_notices();
        h.key("x");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(h.take_notices(), ["change a.rs"], "ответ ещё не пришёл");
        assert_eq!(h.hint(), None);
        h.work_on_replies();
        assert_eq!(h.hint(), None, "набор снял и вопрос");
    });
}

#[test]
fn quit_right_after_the_save_waits_for_it() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.quit();
        assert!(!h.popup(AreaId::Modal), "правки уже пишутся");
        assert!(!h.exec.should_close());
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
    });
}

#[test]
fn action_after_the_quit_keeps_the_window() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.quit();
        h.key("Left");
        h.settle();
        assert!(!h.exec.should_close());
    });
}

#[test]
fn refused_write_keeps_the_window_and_the_tab() {
    for close_action in [CLOSE, "Ctrl+W"] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.rewrite("a.rs", "чужое\n");
            h.key("Ctrl+S");
            h.act(close_action);
            h.settle();
            assert!(!h.exec.should_close());
            assert_eq!(h.text("a.rs"), "xalpha\n");
            assert_eq!((h.questions(), h.on_disk("a.rs")), (1, "чужое\n".into()));
        });
    }
}

#[test]
fn tab_being_written_closes_after_the_write_without_a_question() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.key("Ctrl+W");
        assert!(!h.popup(AreaId::Modal));
        assert_eq!(h.text("a.rs"), "xalpha\n");
        h.settle();
        assert_eq!(
            (h.text("a.rs"), h.on_disk("a.rs")),
            ("<закрыт>".into(), "xalpha\n".into())
        );
    });
}

/// Компонент, который получает событие выхода после того, кто выход запросил, успевает доделать
/// своё до закрытия окна.
#[test]
fn exit_lets_the_rest_of_the_receivers_finish() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let trace_path = h.path("след.txt");
        h.exec.send(ObserverProbeMsg::Write(trace_path.clone()));
        h.key("x");
        h.quit();
        h.key("Enter");
        let finished_writes = h.run_works();
        h.finish(finished_writes);
        assert!(!h.exec.should_close(), "запись получателя не кончилась");
        h.key("y");
        assert_eq!(h.text("a.rs"), "xalpha\n", "ввод не берётся");
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(std::fs::read_to_string(trace_path).unwrap(), "след");
        assert_eq!(h.see::<ObserverLog>(&()).unwrap().written_files, 1);
    });
}
