//! Сценарии с ожидаемым поведением редактора.

use super::harness::{Harness, in_both_orders};
use crate::{
    disk::view::OWN_CHANGE_PERIOD,
    exec::{ComponentCall, ComponentId, view::AreaId},
    panes::view::ShownFiles,
    texts::view::Text,
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")];

fn undo_all(h: &mut Harness) {
    h.key("Ctrl+Z");
}

/// Файл удалён и создан заново (ветка, форматтер), правок нет: текст перечитывается, вопрос уходит.
#[test]
fn deleted_and_created_again_without_edits() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        std::fs::remove_file(h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.questions(), 1);
        h.change_on_disk("a.rs", "другая ветка\n");
        assert_eq!(
            (h.questions(), h.text("a.rs")),
            (0, "другая ветка\n".into())
        );
    });
}

/// `touch` или форматтер без перемен: история отмены сохраняется.
#[test]
fn same_content_keeps_the_undo() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.change_on_disk("a.rs", "xalpha\n");
        undo_all(h);
        assert_eq!(h.text("a.rs"), "alpha\n");
    });
}

/// Закрыли последнюю вкладку левой панели: остаётся одна панель, фокус у оставшегося.
#[test]
fn last_tab_of_the_left_side_closed() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("Ctrl+W");
        h.settle();
        assert_eq!(
            h.focus(),
            h.text_area("b.rs"),
            "{:?}",
            h.see::<ShownFiles>(&())
        );
        h.key("z");
        assert_eq!(h.text("b.rs"), "zbeta\n");
    });
}

/// "Взять с диска", сразу Ctrl+Q; текст перечитан, правок нет. "Сохранить" обязано закрыть окно.
#[test]
fn save_answer_about_the_text_taken_from_disk_closes_the_window() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let taken = h.run_works();
        h.quit();
        h.finish(taken);
        h.settle();
        assert!(h.popup(AreaId::Modal) && !h.dirty("a.rs"));
        h.key("Enter");
        h.settle();
        assert!(h.exec.should_close(), "\"Сохранить\" ничего не сделало");
    });
}

/// Ctrl+W, "Сохранить", щелчок в другую вкладку до конца записи: вкладка закрывается.
#[test]
fn saved_tab_closes_whatever_is_pressed_meanwhile() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("x");
        h.key("Ctrl+W");
        h.key("Enter");
        let written = h.run_works();
        h.click(&h.text_area("b.rs"), 0, 0);
        h.finish(written);
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.text("a.rs"), "<закрыт>");
    });
}

/// Enter дважды по "Взять с диска"; после первого итога набрано.
#[test]
fn taken_twice_keeps_the_typed() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let first = h.run_works();
        h.key("Enter");
        let second = h.run_works();
        h.finish(first);
        h.key("y");
        let typed = h.text("a.rs");
        assert!(typed.contains('y'));
        h.finish(second);
        assert_eq!(h.text("a.rs"), typed, "набранное пропало");
    });
}

/// "Взять с диска", чтение идёт, передумал: "Записать мой".
#[test]
fn changed_mind_writes_mine() {
    for write_first in [true, false] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.change_on_disk("a.rs", "с диска\n");
            h.key("Enter");
            let taken = h.run_works();
            h.key("Left");
            h.key("Enter");
            if write_first {
                let written = h.run_works();
                h.finish(written);
                h.finish(taken);
            } else {
                h.finish(taken);
            }
            h.settle();
            let now = h.text("a.rs");
            h.watched(&["a.rs"]);
            h.settle();
            assert_eq!(h.on_disk("a.rs"), "xalpha\n");
            assert_eq!(
                (now, h.text("a.rs")),
                ("xalpha\n".into(), "xalpha\n".into()),
                "{write_first}"
            );
            h.key("Ctrl+Z");
            assert_eq!(h.text("a.rs"), "alpha\n", "история цела");
        });
    }
}

/// Сохранённый ответ показан, набрана буква - подсказка ушла; свежий её не возвращает.
#[test]
fn fresh_answer_does_not_return_the_hint_over_the_typing() {
    for act in ["z", "PageDown"] {
        in_both_orders(&[("a.rs", &"alpha beta\n".repeat(60))], |h| {
            h.open("a.rs", false);
            h.point("a.rs", 0, 0);
            h.settle();
            h.point("a.rs", 0, 5);
            h.set_reply_mark("!");
            h.point("a.rs", 0, 1);
            h.work();
            assert!(h.hint().is_some());
            if act == "z" {
                h.key(act);
            } else {
                let at = h.at(&h.text_area("a.rs"), 0, 1);
                h.wheel(at, 1.0);
                h.wait(1000);
            }
            assert_eq!(h.hint(), None, "{act}");
            h.settle();
            assert_eq!(h.hint(), None, "{act}: подсказка вернулась сама");
        });
    }
}

/// Сервер кончился: запускается снова (жил дольше минуты), подсказка есть без правки текста.
#[test]
fn server_comes_back_without_an_edit() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.problems("a.rs", &[0]);
        h.settle();
        h.wait(120_000);
        h.servers_die();
        h.settle();
        h.point("a.rs", 0, 0);
        h.settle();
        assert!(h.hint().is_some(), "серверов {}", h.servers().len());
    });
}

/// Итог записи дошёл до `Texts`, а он запаниковал: вопроса о диске нет.
#[test]
fn texts_panic_on_the_written() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let written = h.run_works();
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.finish(written);
        h.assert_panicked();
        h.settle();
        assert_eq!((h.questions(), h.on_disk("a.rs")), (0, "xalpha\n".into()));
        h.key("y");
        assert_eq!(h.text("a.rs"), "xyalpha\n", "текст правится");
    });
}

/// `Disk` запаниковал во время записи, Ctrl+S ещё раз: запись проходит.
#[test]
fn save_again_after_disk_panicked_while_writing() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let written = h.run_works();
        h.panic_at(ComponentId::Disk, ComponentCall::OnEvent, 0);
        h.key("y");
        h.assert_panicked();
        h.finish(written);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.questions(), h.on_disk("a.rs")), (0, "xyalpha\n".into()));
    });
}

/// Открыть в другой панели уже открытый файл: вкладка переносится.
#[test]
fn open_aside_moves_the_open_tab() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.open("b.rs", true);
        let shown = h.see::<ShownFiles>(&()).unwrap();
        assert_eq!(shown.shown, [Some(h.path("a.rs")), Some(h.path("b.rs"))]);
    });
}

/// Изменение снаружи посреди своей записи и после неё; вкладка чистая.
#[test]
fn foreign_change_while_writing_is_not_lost() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let written = h.run_works();
        h.rewrite("a.rs", "чужое поверх\n");
        h.watched(&["a.rs"]);
        while h.exec.receive_background() {}
        h.finish(written);
        h.settle();
        assert_eq!(
            (h.text("a.rs"), h.questions()),
            ("чужое поверх\n".into(), 0)
        );
    });
}

/// Три правленых, окно закрыто с "Сохранить", одна запись отказана.
#[test]
fn one_refused_of_three_keeps_the_window() {
    in_both_orders(FILES, |h| {
        for name in ["a.rs", "b.rs", "c.rs"] {
            h.open(name, false);
            h.key("x");
        }
        h.rewrite("b.rs", "чужое в b\n");
        h.quit();
        h.key("Enter");
        h.settle();
        assert!(!h.exec.should_close());
        assert_eq!(
            (h.dirty("a.rs"), h.dirty("b.rs"), h.dirty("c.rs")),
            (false, true, false)
        );
        assert_eq!(
            (h.questions(), h.on_disk("b.rs")),
            (1, "чужое в b\n".into())
        );
    });
}

/// Удалён при правках, "Сохранить снова": файл есть, вопроса нет, правки записаны.
#[test]
fn deleted_is_saved_again() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        std::fs::remove_file(h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(
            (h.questions(), h.dirty("a.rs"), h.on_disk("a.rs")),
            (0, false, "xalpha\n".into())
        );
    });
}

/// Прочитанное "взять с диска" дошло до `Texts`, а он запаниковал: вопрос отменён, текст прежний.
#[test]
fn texts_panic_on_the_taken() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let taken = h.run_works();
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.finish(taken);
        h.assert_panicked();
        h.wait(0);
        h.settle();
        let text = h.see::<Text>(&h.path("a.rs")).unwrap().snapshot.text();
        assert!(
            text == "с диска\n" || h.questions() == 1,
            "вопроса нет, текст прежний: {text:?}"
        );
        if h.questions() == 1 {
            h.key("Enter");
            h.settle();
        }
        h.key("y");
        assert!(h.text("a.rs").contains('y'), "текст правится");
    });
}

/// Вопрос о слове без ответа, затем набор: подсказка не показывается.
#[test]
fn answer_after_a_key_is_not_shown() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.work();
        h.key("z");
        h.settle();
        assert_eq!(h.hint(), None);
    });
}

/// Три паники подряд: несохранённые правки обязаны где-то остаться.
#[test]
fn three_panics_keep_the_edits() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        for _ in 0..3 {
            h.panic_at(ComponentId::Hints, ComponentCall::OnEvent, 0);
            h.key("Left");
            h.assert_panicked();
        }
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.rescued("a.rs").as_deref(), Some("xalpha\n"));
    });
}

/// Переименован файл показанной вкладки: она на месте и показана.
#[test]
fn renamed_file_keeps_its_tab() {
    in_both_orders(FILES, |h| {
        for name in ["b.rs", "a.rs", "c.rs"] {
            h.open(name, false);
        }
        h.ask_open("a.rs", false);
        h.settle();
        h.rename("a.rs", "d.rs");
        h.settle();
        assert_eq!(
            h.see::<ShownFiles>(&()).unwrap().active(),
            Some(&h.path("d.rs"))
        );
    });
}

/// Предпросмотр открыл файл, которого не было во вкладках, и `Search` запаниковал: текст
/// закрывается.
#[test]
fn preview_of_the_panicked_search_leaves_no_tab() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.peek("b.rs");
        h.settle();
        h.panic_at(ComponentId::Search, ComponentCall::Paint, 0);
        h.resize(700.0, 300.0);
        h.assert_panicked();
        h.settle();
        assert_eq!(h.text("b.rs"), "<закрыт>");
    });
}
