//! Итог работы, который пришёл не вовремя: чтение, запись, сверка, ответ сервера, выход.

use super::{
    harness::{Harness, both},
    probes::{Note, WitnessMsg},
};
use crate::{
    exec::{view::AreaId, work::Lane},
    panes::view::Shown,
    servers::{msg::Kind, view::Outline},
    texts::{msg::TextsMsg, view::Text},
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n")];

/// Другой проект - вложенный каталог.
fn project(h: &mut Harness, name: &str) {
    let root = h.path(name);
    std::fs::create_dir_all(&root).unwrap();
    h.exec.project(root);
}

/// Закрыть текст вместе с правками, не спрашивая.
fn drop_text(h: &mut Harness, name: &str) {
    let paths = vec![h.path(name)];
    h.exec.send(TextsMsg::Drop { paths });
}

fn answers(h: &Harness) -> Vec<Option<String>> {
    h.see::<Note>(&())
        .map_or(Vec::new(), |note| note.answers.clone())
}

#[test]
fn read_of_the_closed_project_opens_nothing() {
    both(FILES, |h| {
        h.ask_open("a.rs", false);
        let read = h.start();
        project(h, "другой");
        h.finish(read);
        h.settle();
        assert_eq!(h.text("a.rs"), "<закрыт>");
    });
}

#[test]
fn file_left_and_opened_again_while_read_is_opened_once() {
    let leave: [fn(&mut Harness); 2] = [|h| project(h, "другой"), |h| h.close("a.rs")];
    for leave in leave {
        both(FILES, |h| {
            h.ask_open("a.rs", false);
            let first = h.start();
            leave(h);
            h.ask_open("a.rs", false);
            let second = h.start();
            h.finish(first);
            assert_eq!(h.text("a.rs"), "<закрыт>", "прежнее чтение заменено");
            h.finish(second);
            h.key("x");
            h.settle();
            assert_eq!((h.text("a.rs"), h.reads()), ("xalpha\n".into(), 2));
        });
    }
}

#[test]
fn file_being_read_is_not_read_again_and_is_shown_as_asked_last() {
    both(FILES, |h| {
        h.ask_open("a.rs", false);
        let read = h.start();
        h.ask_open("a.rs", true);
        assert!(h.start().is_empty(), "читается");
        h.finish(read);
        h.settle();
        assert_eq!(h.reads(), 1);
        let shown = h.see::<Shown>(&()).unwrap();
        assert_eq!(
            (shown.right, &shown.shown[1]),
            (true, &Some(h.path("a.rs")))
        );
    });
}

/// Ревизию итога сверяет владелец текста, кто бы его ни прислал.
#[test]
fn text_from_disk_for_a_former_revision_is_dropped() {
    both(FILES, |h| {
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
            stamp,
            force: false,
        });
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Чтение по вопросу прежнего открытия вопроса нового не снимает.
#[test]
fn taken_for_the_former_question_leaves_the_new_one() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "раз\n");
        h.key("Enter");
        let taken = h.start();
        drop_text(h, "a.rs");
        h.open("a.rs", false);
        h.key("y");
        h.change_on_disk("a.rs", "два три\n");
        assert_eq!(h.questions(), 1);
        h.finish(taken);
        assert_eq!((h.questions(), h.text("a.rs")), (1, "yраз\n".into()));
    });
}

#[test]
fn file_that_cannot_be_read_is_not_read_until_it_changes() {
    use std::os::unix::fs::PermissionsExt;
    both(FILES, |h| {
        h.open("a.rs", false);
        let reads = h.reads();
        h.rewrite("a.rs", "закрыт от чтения\n");
        let allow = |h: &Harness, mode| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(h.path("a.rs"), mode).unwrap();
        };
        allow(h, 0o000);
        for _ in 0..2 {
            h.watched(&["a.rs"]);
            h.settle();
            assert_eq!(h.reads(), reads + 1);
        }
        assert_eq!((h.text("a.rs"), h.questions()), ("alpha\n".into(), 0));
        allow(h, 0o600);
        h.change_on_disk("a.rs", "снова\n");
        assert_eq!(h.text("a.rs"), "снова\n");
    });
}

/// Текст уже взят с диска, когда пришёл итог сверки, начатой до этого.
#[test]
fn check_overtaken_by_the_reload_asks_nothing() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let taken = h.start();
        h.watched(&["a.rs"]);
        assert!(h.exec.arrive());
        let check = h.start();
        h.finish(taken);
        h.key("y");
        h.finish(check);
        assert_eq!((h.questions(), h.dirty("a.rs")), (0, true));
    });
}

/// Снятый вопрос службе, которая держит его до паузы, остаётся без ответа.
#[test]
fn waiting_question_is_withdrawn_from_the_service() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(WitnessMsg::Ask(Kind::Outline));
        h.key("x");
        h.exec.send(WitnessMsg::Cancel);
        h.wait(300);
        h.settle();
        assert_eq!(answers(h), []);
        h.key("y");
        h.key("z");
        h.wait(300);
        h.settle();
        assert_eq!(
            answers(h),
            [Some("9 байт".into())],
            "ответ один - на последний"
        );
    });
}

#[test]
fn taken_from_disk_for_the_former_opening_is_dropped() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let taken = h.start();
        assert_eq!(taken.len(), 1);
        drop_text(h, "a.rs");
        h.ask_open("a.rs", false);
        let read = h.start();
        h.finish(read);
        h.key("y");
        h.finish(taken);
        assert_eq!(
            (h.text("a.rs"), h.dirty("a.rs")),
            ("yс диска\n".into(), true)
        );
    });
}

#[test]
fn written_for_the_former_opening_does_not_stamp_the_new_one() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let written = h.start();
        drop_text(h, "a.rs");
        h.rewrite("a.rs", "записано другим\n");
        h.ask_open("a.rs", false);
        let read = h.start();
        h.finish(read);
        h.key("y");
        h.finish(written);
        h.settle();
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!((h.questions(), h.dirty("a.rs")), (0, true));
    });
}

/// Сверка шла, пока файл писался: видела записанное, а отметка у текста ещё прежняя или уже
/// новая.
#[test]
fn check_overtaken_by_our_own_write_asks_nothing() {
    for check_first in [false, true] {
        both(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.watched(&["a.rs"]);
            assert!(h.exec.arrive());
            h.key("Ctrl+S");
            let works = h.exec.take_works();
            let (writes, rest): (Vec<_>, Vec<_>) = works
                .into_iter()
                .partition(|work| work.lane() == Lane::Writes);
            let (checks, sends) = rest
                .into_iter()
                .partition(|work| work.lane() == Lane::Reads);
            let run = |h: &Harness, works: Vec<crate::exec::work::Taken>| {
                let run = |work: crate::exec::work::Taken| work.run(&*h.world);

                works.into_iter().map(run).collect::<Vec<_>>()
            };
            let (write, check, sent) = (run(h, writes), run(h, checks), run(h, sends));
            h.finish(sent);
            assert_eq!((write.len(), check.len()), (1, 1));
            if check_first {
                h.finish(check);
                assert_eq!(h.questions(), 0);
                h.finish(write);
            } else {
                h.finish(write);
                h.key("y");
                h.finish(check);
            }
            h.settle();
            assert_eq!(h.questions(), 0);
            assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        });
    }
}

#[test]
fn save_asked_while_writing_writes_the_latest_text() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let first = h.start();
        h.key("y");
        h.key("Ctrl+S");
        h.key("Ctrl+Q");
        h.finish(first);
        assert!(!h.exec.closed(), "вторая запись впереди");
        h.settle();
        assert!(h.exec.closed());
        assert_eq!(h.on_disk("a.rs"), "xyalpha\n");
    });
}

#[test]
fn question_asked_by_the_change_is_answered_about_the_changed_text() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(WitnessMsg::Ask(Kind::Hover((0, 0))));
        h.key("x");
        h.settle();
        h.key("y");
        h.settle();
        let answers = answers(h);
        assert_eq!(answers.len(), 2);
        assert!(
            answers[0].as_ref().unwrap().starts_with("xalpha"),
            "{answers:?}"
        );
        assert!(
            answers[1].as_ref().unwrap().starts_with("xyalpha"),
            "{answers:?}"
        );
        // Сохранённый ответ - тоже о нынешнем тексте.
        h.point("a.rs", 0, 0);
        assert!(h.hint().unwrap().starts_with("xyalpha"));
    });
}

#[test]
fn three_letters_go_to_the_server_at_once_after_the_pause() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.notes();
        for letter in ["x", "y", "z"] {
            h.key(letter);
            h.wait(100);
            h.work();
        }
        h.wait(199);
        h.work();
        assert!(h.notes().is_empty());
        h.wait(1);
        h.work();
        assert_eq!(h.notes(), ["change a.rs"]);
        h.wait(1000);
        h.work();
        assert!(h.notes().is_empty());
    });
}

#[test]
fn hover_inside_the_pause_sends_the_text_first_and_the_pause_is_over() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.notes();
        h.key("x");
        h.point("a.rs", 0, 0);
        h.work();
        assert_eq!(h.notes(), ["change a.rs"]);
        h.reply();
        assert!(h.hint().unwrap().starts_with("xalpha"));
        h.wait(1000);
        h.work();
        assert!(h.notes().is_empty(), "второй раз не отправлен");
    });
}

#[test]
fn question_about_the_file_waits_for_the_pause() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(WitnessMsg::Ask(Kind::Outline));
        let former = h.see::<Outline>(&h.path("a.rs")).unwrap().clone();
        h.notes();
        h.key("x");
        h.settle();
        assert!(h.notes().is_empty());
        assert_eq!(answers(h), []);
        assert_eq!(h.see::<Outline>(&h.path("a.rs")), Some(&former));
        h.wait(300);
        h.settle();
        assert_eq!(answers(h), [Some("7 байт".into())]);
        let revision = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        let outline = h.see::<Outline>(&h.path("a.rs")).unwrap();
        assert_eq!(
            (outline.revision, outline.text.as_deref()),
            (revision, Some("7 байт"))
        );
    });
}

#[test]
fn long_answer_does_not_hold_the_next_edit() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.work();
        h.notes();
        h.key("x");
        h.wait(300);
        h.work();
        assert_eq!(h.notes(), ["change a.rs"], "ответ ещё не пришёл");
        assert_eq!(h.hint(), None);
        h.reply();
        assert!(
            h.hint().unwrap().starts_with("alpha"),
            "место сдвинуто по журналу"
        );
    });
}

#[test]
fn quit_right_after_the_save_waits_for_it() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.key("Ctrl+Q");
        assert!(!h.popup(AreaId::Modal), "правки уже пишутся");
        assert!(!h.exec.closed());
        h.settle();
        assert!(h.exec.closed());
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
    });
}

#[test]
fn action_after_the_quit_keeps_the_window() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.key("Ctrl+Q");
        h.key("Left");
        h.settle();
        assert!(!h.exec.closed());
    });
}

#[test]
fn refused_write_keeps_the_window_and_the_tab() {
    for act in ["Ctrl+Q", "Ctrl+W"] {
        both(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.rewrite("a.rs", "чужое\n");
            h.key("Ctrl+S");
            h.key(act);
            h.settle();
            assert!(!h.exec.closed());
            assert_eq!(h.text("a.rs"), "xalpha\n");
            assert_eq!((h.questions(), h.on_disk("a.rs")), (1, "чужое\n".into()));
        });
    }
}

#[test]
fn tab_being_written_closes_after_the_write_without_a_question() {
    both(FILES, |h| {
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

/// Получатель, стоящий после просившего выход, делает своё до закрытия окна.
#[test]
fn exit_lets_the_rest_of_the_receivers_finish() {
    both(FILES, |h| {
        h.open("a.rs", false);
        let trace = h.path("след.txt");
        h.exec.send(WitnessMsg::Write(trace.clone()));
        h.key("x");
        h.key("Ctrl+Q");
        h.key("Enter");
        let write = h.start();
        h.finish(write);
        assert!(!h.exec.closed(), "запись получателя не кончилась");
        h.key("y");
        assert_eq!(h.text("a.rs"), "xalpha\n", "ввод не берётся");
        h.settle();
        assert!(h.exec.closed());
        assert_eq!(std::fs::read_to_string(trace).unwrap(), "след");
        assert_eq!(h.see::<Note>(&()).unwrap().written, 1);
    });
}
