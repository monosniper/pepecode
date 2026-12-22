//! Приёмочные сценарии с ожидаемым поведением редактора.

use std::{fs, os::unix::fs::PermissionsExt};

use super::{
    harness::{Harness, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    exec::{ComponentCall, ComponentId, PANIC_WINDOW, view::AreaId},
    servers::{
        msg::QuestionKind,
        view::{Problems, TYPING_DELAY},
    },
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")];

fn edited(h: &mut Harness) {
    h.open("a.rs", false);
    h.key("x");
}

fn remove(h: &Harness, name: &str) {
    fs::remove_file(h.path(name)).unwrap();
}

fn on_disk(h: &Harness, name: &str) -> Option<String> {
    fs::read_to_string(h.path(name)).ok()
}

/// `save` отказывает, только если файл есть и отметка другая; нет файла - пишет.
#[test]
fn ctrl_s_writes_the_deleted_file() {
    for watched in [false, true] {
        in_both_orders(FILES, |h| {
            edited(h);
            remove(h, "a.rs");
            if watched {
                h.watched(&["a.rs"]);
                h.settle();
                assert_eq!(h.questions(), 1);
            }
            h.key("Ctrl+S");
            h.settle();
            assert_eq!(
                (on_disk(h, "a.rs"), h.questions(), h.dirty("a.rs")),
                (Some("xalpha\n".into()), 0, false),
                "слежка сказала: {watched}"
            );
        });
    }
}

/// Файл удалён, Ctrl+Q, "Сохранить": файл пишется, окно закрывается.
#[test]
fn save_on_quit_writes_the_deleted_file() {
    in_both_orders(FILES, |h| {
        edited(h);
        remove(h, "a.rs");
        h.watched(&["a.rs"]);
        h.settle();
        h.quit();
        assert!(h.popup(AreaId::Modal));
        h.key("Enter");
        h.settle();
        assert_eq!(
            (on_disk(h, "a.rs"), h.exec.should_close()),
            (Some("xalpha\n".into()), true)
        );
    });
}

/// Каталог на время закрыт: файл есть, но отметки не взять: файл "не изменился".
#[test]
fn unreachable_file_is_not_deleted() {
    in_both_orders(FILES, |h| {
        let dir = h.path("d");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("e.rs"), "delta\n").unwrap();
        h.open("d/e.rs", false);
        let mode = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
        mode(0o000);
        h.watched(&["d/e.rs"]);
        h.settle();
        let asked = h.questions();
        mode(0o755);
        h.watched(&["d/e.rs"]);
        h.settle();
        assert_eq!(asked, 0, "\"удалён с диска\" о живом файле");
    });
}

/// Ctrl+S, ещё правка, Ctrl+Q: после записи спрошено об остатке, правка не теряется.
#[test]
fn edit_since_the_save_is_asked_about_on_quit() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        let first = h.run_works();
        h.key("y");
        h.quit();
        h.finish(first);
        h.settle();
        assert!(!h.exec.should_close() && h.popup(AreaId::Modal));
        h.key("Enter");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.exec.should_close()),
            ("xyalpha\n".into(), true)
        );
    });
}

/// Две правленые; одну сменили снаружи; Ctrl+Q, "Сохранить": записана только вторая, окно и
/// вопрос о файле остаются; ответ "Записать мой" окна не закрывает.
#[test]
fn refusal_of_one_of_two_keeps_the_window() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        h.key("y");
        edited(h);
        h.rewrite("a.rs", "чужое\n");
        h.quit();
        h.key("Enter");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.on_disk("b.rs")),
            ("чужое\n".into(), "ybeta\n".into())
        );
        assert_eq!((h.questions(), h.exec.should_close()), (1, false));
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.on_disk("a.rs"), h.questions()), ("xalpha\n".into(), 0));
        assert!(!h.exec.should_close(), "закрытие отменено отказом");
    });
}

/// То же без щелчков: другая программа записала ровно наш текст - окно не закрывается само.
#[test]
fn window_does_not_close_long_after_the_refusal() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.rewrite("a.rs", "чужое\n");
        h.quit();
        h.key("Enter");
        h.settle();
        h.change_on_disk("a.rs", "xalpha\n");
        assert_eq!(
            (h.questions(), h.dirty("a.rs"), h.exec.should_close()),
            (0, false, false)
        );
        h.key("z");
        assert_eq!(h.text("a.rs"), "xzalpha\n");
    });
}

/// Вкладка с отказом записи не закрывается позже, когда текст сойдётся с диском.
#[test]
fn tab_does_not_close_long_after_the_refusal() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.rewrite("a.rs", "чужое\n");
        h.key("Ctrl+W");
        h.key("Enter");
        h.settle();
        h.change_on_disk("a.rs", "xalpha\n");
        assert_eq!(
            (h.text("a.rs"), h.dirty("a.rs")),
            ("xalpha\n".into(), false)
        );
    });
}

/// Файл под вопросом переехал: вопроса нет, правится, изменение снаружи молча не затирается.
#[test]
fn renamed_under_the_question_does_not_overwrite() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.change_on_disk("a.rs", "чужое\n");
        assert_eq!(h.questions(), 1);
        h.rename("a.rs", "d.rs");
        h.key("y");
        assert_eq!(h.text("d.rs"), "xyalpha\n");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.on_disk("d.rs"), h.questions()), ("чужое\n".into(), 1));
    });
}

/// Две записи двух файлов; у первого просили ещё раз, второму отказано.
#[test]
fn refusal_of_one_file_leaves_the_request_of_another() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        h.key("y");
        h.rewrite("b.rs", "чужое\n");
        h.key("Ctrl+S");
        h.ask_open("a.rs", false);
        let refused = h.run_works();
        h.finish(refused.into_iter().collect());
        h.settle();
        assert_eq!(h.questions(), 1);
        h.key("x");
        h.key("Ctrl+S");
        h.key("z");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xzalpha\n");
    });
}

/// Сервер умер в паузе набора: ждавшему ответа о структуре файла - отказ.
#[test]
fn server_dead_inside_the_pause_refuses_the_waiting() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec
            .send(ObserverProbeMsg::AskOnEdit(QuestionKind::Inlays(0..1)));
        h.key("x");
        h.servers_die();
        h.settle();
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        let answers = h.see::<ObserverLog>(&()).map(|it| it.answers.clone());
        assert_eq!(answers.unwrap_or_default().last(), Some(&None));
    });
}

/// Паника раз в `PANIC_WINDOW` - не несколько паник подряд.
#[test]
fn rare_panics_are_not_a_series() {
    in_both_orders(FILES, |h| {
        edited(h);
        for _ in 0..5 {
            h.advance_and_wake(PANIC_WINDOW);
            h.settle();
            h.panic_at(ComponentId::Hints, ComponentCall::OnEvent, 0);
            h.key("Esc");
            h.assert_panicked();
            h.settle();
        }
        h.key("y");
        assert_eq!(
            (h.text("a.rs"), h.exec.should_close()),
            ("xyalpha\n".into(), false)
        );
    });
}

/// Клавиша "правая панель", когда панель одна: набор остаётся в тексте.
#[test]
fn right_panel_that_is_not_there() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("Ctrl+2");
        h.key("x");
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Замечания упавшего при запуске сервера забыты.
#[test]
fn problems_go_with_the_server_that_panicked_at_the_start() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.problems("a.rs", &[0]);
        h.settle();
        assert!(h.see::<Problems>(&h.path("a.rs")).is_some());
        h.servers_die();
        h.settle();
        assert!(h.see::<Problems>(&h.path("a.rs")).is_none());
    });
}

/// 2.10: сохранённый ответ на вопрос, который отменили прежним шагом той же доставки.
#[test]
fn saved_answer_is_not_delivered_to_the_cancelled() {
    let count = |h: &Harness| h.see::<ObserverLog>(&()).map_or(0, |it| it.recalled);
    let mut h = Harness::new(FILES, false);
    h.exec.send(ObserverProbeMsg::SubscribeToProcess);
    h.exec.send(ObserverProbeMsg::AskCached { cancel: false });
    h.settle();
    assert_eq!(count(&h), 1, "первый ответ - свежий");
    h.exec.send(ObserverProbeMsg::AskCached { cancel: false });
    assert_eq!(count(&h), 2, "второй - сохранённый, сразу");
    h.exec.send(ObserverProbeMsg::AskCached { cancel: true });
    assert_eq!(count(&h), 2, "отменённому ничего");
}

/// "Закрыть вкладку" удалённого файла с правками закрывает её без второго вопроса.
#[test]
fn close_tab_of_the_deleted_asks_nothing_more() {
    in_both_orders(FILES, |h| {
        edited(h);
        remove(h, "a.rs");
        h.watched(&["a.rs"]);
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(
            (h.text("a.rs"), h.popup(AreaId::Modal)),
            ("<закрыт>".into(), false)
        );
    });
}

/// Работа записи запаниковала: отказ, а не вечная запись.
#[test]
fn panicked_write_is_a_refusal() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("§");
        h.key("Ctrl+S");
        h.settle();
        h.quit();
        assert!(
            h.popup(AreaId::Modal) && h.dirty("a.rs"),
            "запись не кончилась"
        );
        h.key("Esc");
    });
}

/// Пишутся оба: отказ по `b.rs` приходит, пока у `a.rs` просят записать ещё раз.
#[test]
fn refusal_of_one_file_while_another_is_asked_again() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.key("y");
        h.rewrite("b.rs", "чужое\n");
        h.key("Ctrl+S");
        h.key("Ctrl+Tab");
        h.key("x");
        h.key("Ctrl+S");
        h.key("z");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.dirty("a.rs")),
            ("xzalpha\n".into(), false)
        );
    });
}

/// Ctrl+S, ещё правка, Ctrl+W, "Сохранить" - пока пишется первая: записано последнее.
#[test]
fn save_on_close_during_the_write_writes_the_latest() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        let first = h.run_works();
        h.key("y");
        h.key("Ctrl+W");
        h.key("Enter");
        h.finish(first);
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.text("a.rs")),
            ("xyalpha\n".into(), "<закрыт>".into())
        );
    });
}

/// Открытое окошко закрыл сам спросивший: показано ждавшее окошко другого владельца.
#[test]
fn waiting_window_follows_the_one_taken_off() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.close("a.rs");
        assert_eq!(h.title().as_deref(), Some("проба"));
        h.exec.send(ObserverProbeMsg::CancelQuestion);
        assert!(h.title().is_some(), "вопрос о правках не показан");
        h.key("Esc");
    });
}

/// Подсказку прячут клавиша и прокрутка, щелчок её не трогает.
#[test]
fn click_keeps_the_hint() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 1);
        h.settle();
        assert!(h.hint().is_some());
        h.click(&h.text_area("a.rs"), 0, 1);
        h.settle();
        assert!(h.hint().is_some());
    });
}
