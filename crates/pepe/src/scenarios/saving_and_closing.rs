//! Сценарии записи, закрытия вкладок и окна, изменений на диске, подсказок и паник: так редактор
//! должен вести себя для пользователя.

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

/// Файл без правок удалили и создали заново, как делает смена ветки: текст перечитан, вопрос снят.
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

/// Файл перезаписан тем же содержимым: история правок сохраняется.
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

/// Закрыта последняя вкладка левой панели: остаётся одна панель, и фокус в ней.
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

/// Окно закрывают сразу после "Взять с диска", и к ответу текст уже перечитан, правок нет:
/// "Сохранить" всё равно закрывает окно.
#[test]
fn save_answer_about_the_text_taken_from_disk_closes_the_window() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let finished_reads = h.run_works();
        h.quit();
        h.finish(finished_reads);
        h.settle();
        assert!(h.popup(AreaId::Modal) && !h.dirty("a.rs"));
        h.key("Enter");
        h.settle();
        assert!(h.exec.should_close(), "\"Сохранить\" ничего не сделало");
    });
}

/// Во время записи по Ctrl+W и "Сохранить" нажата другая вкладка: записанная всё равно закрывается.
#[test]
fn saved_tab_closes_whatever_is_pressed_meanwhile() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("x");
        h.key("Ctrl+W");
        h.key("Enter");
        let finished_writes = h.run_works();
        h.click(&h.text_area("b.rs"), 0, 0);
        h.finish(finished_writes);
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.text("a.rs"), "<закрыт>");
    });
}

/// "Взять с диска" нажато дважды, а между итогами набран текст: второй итог набранного не затирает.
#[test]
fn taken_twice_keeps_the_typed() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let first_reads = h.run_works();
        h.key("Enter");
        let second_reads = h.run_works();
        h.finish(first_reads);
        h.key("y");
        let typed_text = h.text("a.rs");
        assert!(typed_text.contains('y'));
        h.finish(second_reads);
        assert_eq!(h.text("a.rs"), typed_text, "набранное пропало");
    });
}

/// Пока файл читался по ответу "Взять с диска", пользователь выбрал "Записать мой".
#[test]
fn changed_mind_writes_mine() {
    for is_write_first in [true, false] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.key("x");
            h.change_on_disk("a.rs", "с диска\n");
            h.key("Enter");
            let finished_reads = h.run_works();
            h.key("Left");
            h.key("Enter");
            if is_write_first {
                let finished_writes = h.run_works();
                h.finish(finished_writes);
                h.finish(finished_reads);
            } else {
                h.finish(finished_reads);
            }
            h.settle();
            let text_before_check = h.text("a.rs");
            h.watched(&["a.rs"]);
            h.settle();
            assert_eq!(h.on_disk("a.rs"), "xalpha\n");
            assert_eq!(
                (text_before_check, h.text("a.rs")),
                ("xalpha\n".into(), "xalpha\n".into()),
                "{is_write_first}"
            );
            h.key("Ctrl+Z");
            assert_eq!(h.text("a.rs"), "alpha\n", "история цела");
        });
    }
}

/// Набор и прокрутка убирают показанную подсказку, и новый ответ сервера её не возвращает.
#[test]
fn fresh_answer_does_not_return_the_hint_over_the_typing() {
    for action in ["z", "PageDown"] {
        in_both_orders(&[("a.rs", &"alpha beta\n".repeat(60))], |h| {
            h.open("a.rs", false);
            h.point("a.rs", 0, 0);
            h.settle();
            h.point("a.rs", 0, 5);
            h.set_reply_mark("!");
            h.point("a.rs", 0, 1);
            h.work();
            assert!(h.hint().is_some());
            if action == "z" {
                h.key(action);
            } else {
                let point = h.at(&h.text_area("a.rs"), 0, 1);
                h.wheel(point, 1.0);
                h.wait(1000);
            }
            assert_eq!(h.hint(), None, "{action}");
            h.settle();
            assert_eq!(h.hint(), None, "{action}: подсказка вернулась сама");
        });
    }
}

/// Сервер, проработавший дольше минуты, завершился: он запускается снова, и подсказка есть без
/// правки текста.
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

/// `Texts` запаниковал, получив итог записи: вопроса о файле нет.
#[test]
fn texts_panic_on_the_written() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let finished_writes = h.run_works();
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.finish(finished_writes);
        h.assert_panicked();
        h.settle();
        assert_eq!((h.questions(), h.on_disk("a.rs")), (0, "xalpha\n".into()));
        h.key("y");
        assert_eq!(h.text("a.rs"), "xyalpha\n", "текст правится");
    });
}

/// `Disk` запаниковал во время записи: следующий Ctrl+S записывает текст.
#[test]
fn save_again_after_disk_panicked_while_writing() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let finished_writes = h.run_works();
        h.panic_at(ComponentId::Disk, ComponentCall::OnEvent, 0);
        h.key("y");
        h.assert_panicked();
        h.finish(finished_writes);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.questions(), h.on_disk("a.rs")), (0, "xyalpha\n".into()));
    });
}

/// Открытый файл открывают в другой панели: его вкладка переносится туда.
#[test]
fn open_aside_moves_the_open_tab() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.open("b.rs", true);
        let shown_files = h.see::<ShownFiles>(&()).unwrap();
        assert_eq!(
            shown_files.paths().collect::<Vec<_>>(),
            [&h.path("a.rs"), &h.path("b.rs")]
        );
    });
}

/// Файл изменили снаружи во время записи: текст без новых правок берёт это изменение.
#[test]
fn foreign_change_while_writing_is_not_lost() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let finished_writes = h.run_works();
        h.rewrite("a.rs", "чужое поверх\n");
        h.watched(&["a.rs"]);
        while h.exec.receive_background() {}
        h.finish(finished_writes);
        h.settle();
        assert_eq!(
            (h.text("a.rs"), h.questions()),
            ("чужое поверх\n".into(), 0)
        );
    });
}

/// Окно закрывают с тремя изменёнными файлами, и одна запись не удалась: окно остаётся.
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

/// Файл с правками удалён снаружи, выбрано "Сохранить снова": файл записан, вопроса нет.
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

/// `Texts` запаниковал, получив прочитанное по ответу "взять с диска": либо текст взят с диска,
/// либо вопрос остаётся.
#[test]
fn texts_panic_on_the_taken() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let finished_reads = h.run_works();
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.finish(finished_reads);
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

/// Набор до ответа сервера на вопрос о слове: подсказка не показывается.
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

/// Три паники подряд закрывают окно, но несохранённые правки остаются в аварийной копии.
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

/// Файл показанной вкладки переименован: вкладка остаётся на месте и показана.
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

/// `Search` запаниковал, когда предпросмотр показывал файл, которого не было во вкладках: текст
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
