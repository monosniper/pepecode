//! Правила устройства, каждое - сценарием, который краснеет без него.

use std::{fs, os::unix::fs::PermissionsExt};

use super::{
    harness::{CLOSE, Harness, in_both_orders},
    panics::panic_at_every_point,
    probes::{LINE_AREA, ObserverLog, ObserverProbeMsg, SCREEN, TREE},
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    disk::{
        msg::Overwrite,
        view::{OWN_CHANGE_PERIOD, PendingWrite},
    },
    exec::{
        ComponentCall, ComponentId, MAX_STEPS, Reply,
        input::{Action, Button, HitSpot, KeyAction},
        panic_injection::{self, InjectedPanic},
        view::{AreaId, FileQuestion, OpenCause, Point},
    },
    hints::view::Hover,
    panes::view::{ShownFiles, text_area},
    popup::{
        msg::{Anchor, PopupAnswer, PopupMsg},
        view::Dialog,
    },
    search::view::{INPUT_LINE, Prompt},
    servers::{msg::QuestionKind, view::Problems},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Caret, Text, Viewport},
    },
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")];

fn edited(h: &mut Harness) {
    h.open("a.rs", false);
    h.key("x");
}

/// `component` паникует на нажатии, которое текста не меняет.
fn panic_on_key(h: &mut Harness, component: ComponentId) {
    h.panic_at(component, ComponentCall::OnEvent, 0);
    h.key("Esc");
    h.assert_panicked();
}

fn drop_text(h: &mut Harness, name: &str) {
    let paths = vec![h.path(name)];
    h.exec.send(TextsMsg::CloseDiscarding { paths });
}

fn note(h: &Harness) -> super::probes::ObserverLogView {
    h.see::<ObserverLog>(&()).cloned().unwrap_or_default()
}

fn caret(h: &Harness, name: &str) -> (usize, usize) {
    let position = h.see::<Caret>(&h.path(name)).unwrap().position;

    (position.line, position.column)
}

/// Записано нынешнее, спросить не о чем.
fn written(h: &Harness, text: &str) {
    assert_eq!(
        (h.on_disk("a.rs"), h.questions(), h.dirty("a.rs")),
        (text.into(), 0, false)
    );
}

// Диск и запись.

/// Ответ на окошко тестового компонента.
fn yes() -> Reply<PopupAnswer> {
    Reply::Answered(PopupAnswer::Button {
        option: 0,
        checks: Vec::new(),
    })
}

#[test]
fn answer_given_before_the_lost_batch_is_not_shown() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.settle();
        assert!(h.hint().is_some());
        h.point("a.rs", 5, 0);
        h.rewrite("c.rs", "gamma gamma\n");
        h.panic_at(ComponentId::Disk, ComponentCall::Handle, 0);
        h.watched(&["c.rs"]);
        h.settle();
        h.assert_panicked();
        h.wait(0);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None, "о перемене серверу не сказано");
    });
}

#[test]
fn own_write_is_own_after_the_reset_of_disk() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        h.settle();
        panic_on_key(h, ComponentId::Disk);
        h.wait(0);
        h.settle();
        let before = note(h).changes;
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!((h.questions(), note(h).changes), (0, before));
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(note(h).changes, before + 1, "со временем - чужая");
    });
}

#[test]
fn own_write_of_the_closed_file_is_own() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+W");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "<закрыт>");
        let before = note(h).changes;
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(note(h).changes, before);
    });
}

/// Отложенное закрытие вкладки не переживает ни того, кто пишет, ни того, кто просит записать.
#[test]
fn tab_stays_when_its_write_was_lost() {
    for component in [ComponentId::Disk, ComponentId::Texts] {
        in_both_orders(FILES, |h| {
            edited(h);
            h.key("Ctrl+W");
            if component == ComponentId::Texts {
                h.panic_at(component, ComponentCall::Handle, 0);
                h.key("Enter");
                h.assert_panicked();
            } else {
                h.key("Enter");
                panic_on_key(h, component);
            }
            h.key("Ctrl+S");
            h.settle();
            written(h, "xalpha\n");
            assert_eq!(h.text("a.rs"), "xalpha\n", "вкладка на месте");
        });
    }
}

#[test]
fn window_stays_when_its_write_was_lost() {
    for component in [ComponentId::Disk, ComponentId::Texts] {
        in_both_orders(FILES, |h| {
            edited(h);
            h.quit();
            h.panic_at(component, ComponentCall::Handle, 0);
            h.key("Enter");
            h.assert_panicked();
            h.settle();
            h.exec.send(TextsMsg::Save {
                paths: vec![h.path("a.rs")],
                overwrite: Overwrite::default(),
            });
            h.settle();
            written(h, "xalpha\n");
            assert!(!h.exec.should_close());
        });
    }
}

/// Отметка прежняя - вопроса нет, были ли в тексте правки.
#[test]
fn file_moved_away_and_back_leaves_no_question() {
    for dirty in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            if dirty {
                h.key("x");
            }
            fs::rename(h.path("a.rs"), h.path("away")).unwrap();
            h.watched(&["a.rs"]);
            h.settle();
            assert_eq!(h.questions(), 1);
            fs::rename(h.path("away"), h.path("a.rs")).unwrap();
            h.watched(&["a.rs"]);
            h.settle();
            assert_eq!((h.questions(), h.dirty("a.rs")), (0, dirty));
        });
    }
}

#[test]
fn question_about_the_deleted_file_without_edits_has_one_choice() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        fs::remove_file(h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        let dialog = AreaId::FileQuestion((ComponentId::Disk, h.path("a.rs")));
        assert_eq!(h.see::<Dialog>(&dialog).unwrap().buttons.len(), 1);
        h.key("Right");
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "<закрыт>");
    });
}

/// Запись идёт, просили "Записать мой", затем Ctrl+S: вторая - поверх того, что легло после первой.
#[test]
fn save_asked_again_remembers_over() {
    in_both_orders(FILES, |h| {
        edited(h);
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        h.change_on_disk("a.rs", "чужое\n");
        assert_eq!(h.questions(), 1);
        // Отметка снова та, что знает текст: первая запись пройдёт.
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.key("Ctrl+S");
        h.key("Left");
        h.key("Enter");
        h.key("y");
        h.key("Ctrl+S");
        let first = h.run_works();
        h.rewrite("a.rs", "чужое после первой\n");
        h.finish(first);
        h.settle();
        written(h, "xyalpha\n");
    });
}

/// Решено "Записать мой", а итог проверки файлов, начатой до этого, пришёл посреди записи.
#[test]
fn check_overtaken_by_the_answer_does_not_ask_again() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.change_on_disk("a.rs", "чужое\n");
        h.rewrite("a.rs", "чужое другое\n");
        h.watched(&["a.rs"]);
        while h.exec.receive_background() {}
        let check = h.run_works();
        h.key("Left");
        h.key("Enter");
        h.finish(check);
        assert_eq!(h.questions(), 0);
        h.settle();
        written(h, "xalpha\n");
    });
}

/// Отказ отменяет просьбу записать ещё раз, даже поверх.
#[test]
fn refused_write_takes_the_second_request_off() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.change_on_disk("a.rs", "чужое\n");
        h.key("Ctrl+S");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.on_disk("a.rs"), h.questions()), ("чужое\n".into(), 1));
    });
}

/// Итог записи потерян: о своём файле не спрашивает ни проверка файлов, ни следующая запись.
#[test]
fn write_whose_end_was_lost_is_recognized_by_its_content() {
    for checked in [true, false] {
        in_both_orders(FILES, |h| {
            edited(h);
            h.key("Ctrl+S");
            let written_first = h.run_works();
            h.panic_at(ComponentId::Disk, ComponentCall::Handle, 0);
            h.finish(written_first);
            h.assert_panicked();
            h.key("y");
            if checked {
                h.wait(0);
                h.settle();
                assert_eq!((h.questions(), h.dirty("a.rs")), (0, true));
            }
            h.key("Ctrl+S");
            h.settle();
            written(h, "xyalpha\n");
        });
    }
}

/// Запись, которая ещё стоит в очереди, сброс владельца не отменяет.
#[test]
fn write_not_yet_begun_outlives_the_reset_of_disk() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        panic_on_key(h, ComponentId::Disk);
        h.settle();
        written(h, "xalpha\n");
    });
}

#[test]
fn save_asked_again_outlives_the_reset_of_disk() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        let first = h.run_works();
        h.key("y");
        h.key("Ctrl+S");
        panic_on_key(h, ComponentId::Disk);
        h.finish(first);
        h.settle();
        written(h, "xyalpha\n");
    });
}

/// `Texts` запаниковал на вести о конце записи.
#[test]
fn save_asked_again_outlives_the_reset_of_texts() {
    fn twice(h: &mut Harness) {
        edited(h);
        h.key("Ctrl+S");
        h.key("y");
        h.key("Ctrl+S");
    }
    let fell = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::Changed,
        (twice, Harness::settle),
        |h, name| {
            h.settle();
            h.wait(0);
            h.settle();
            assert_eq!(h.on_disk("a.rs"), "xyalpha\n", "{name}");
            assert_eq!(h.questions(), 0, "{name}");
        },
    );
    assert!(fell > 2, "{fell}");
}

/// Просьба исполнена второй записью: набранное за её время само не пишется.
#[test]
fn typed_during_the_second_write_is_not_written() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        h.key("y");
        h.key("Ctrl+S");
        let first = h.run_works();
        h.finish(first);
        h.key("z");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.dirty("a.rs")),
            ("xyalpha\n".into(), true)
        );
    });
}

/// Итог записи прежней истории пришёл после перечитывания, и записанное снова на диске: текст
/// он не метит, диск читается.
#[test]
fn end_of_the_write_before_the_reload_says_nothing_of_the_text() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        let first = h.run_works();
        panic_on_key(h, ComponentId::Disk);
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        h.rewrite("a.rs", "чужое\n");
        h.wait(0);
        h.settle();
        assert_eq!(h.questions(), 1);
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("чужое\n".into(), false));
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.finish(first);
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("xalpha\n".into(), 0));
    });
}

/// На диск вернулось своё изменение, сделанное до перечитывания: следующая запись его не затирает.
#[test]
fn own_write_before_the_reload_is_not_overwritten() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        h.settle();
        h.change_on_disk("a.rs", "чужое\n");
        h.key("y");
        h.rewrite("a.rs", "xalpha\n");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.on_disk("a.rs"), h.questions()), ("xalpha\n".into(), 1));
    });
}

/// Итог прежней записи не кончает следующую.
#[test]
fn end_of_the_former_write_leaves_the_next_one() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        let first = h.run_works();
        panic_on_key(h, ComponentId::Disk);
        h.key("y");
        h.key("Ctrl+S");
        h.finish(first);
        assert!(h.see::<PendingWrite>(&h.path("a.rs")).is_some());
        h.quit();
        assert!(!h.popup(AreaId::Modal), "правки уже пишутся");
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("a.rs"), "xyalpha\n");
    });
}

#[test]
fn same_text_written_by_another_clears_the_mark_and_keeps_the_history() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.change_on_disk("a.rs", "xalpha\n");
        written(h, "xalpha\n");
        h.key("Ctrl+Z");
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("alpha\n".into(), true));
        h.key("Ctrl+S");
        h.settle();
        written(h, "alpha\n");
    });
}

/// Русский текст в cp1251.
pub(super) fn cp1251(text: &str) -> Vec<u8> {
    let byte = |sign: char| match sign {
        'А'..='я' => (sign as u32 - 'А' as u32 + 0xC0) as u8,
        _ => sign as u8,
    };

    text.chars().map(byte).collect()
}

const RUSSIAN: &str = "Привет, мир: это проверка кодировки текста\n";

#[test]
fn same_text_in_another_encoding_is_read_again() {
    in_both_orders(&[("a.rs", RUSSIAN)], |h| {
        h.open("a.rs", false);
        let encoding = |h: &Harness| h.see::<Text>(&h.path("a.rs")).unwrap().snapshot.encoding();
        let before = encoding(h);
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        assert_ne!(encoding(h), before);
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), (RUSSIAN.into(), false));
    });
}

/// Файл изменён, а по байтам кодировку текста не узнать: читается в ней же, история цела.
#[test]
fn touched_file_is_read_in_the_encoding_of_its_text() {
    in_both_orders(&[], |h| {
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        h.open("a.rs", false);
        assert_eq!(h.text("a.rs"), RUSSIAN);
        h.key("Down");
        for _ in RUSSIAN.chars() {
            h.key("Backspace");
        }
        h.key("a");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "a");
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.change_on_disk("a.rs", "a");
        h.key("Ctrl+Z");
        assert_ne!(h.text("a.rs"), "a", "история правок цела");
    });
}

/// Текст взял изменение снаружи, затем на диске снова последнее своё изменение.
#[test]
fn own_write_returned_after_a_foreign_one_is_read() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        h.settle();
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        h.change_on_disk("a.rs", "чужое\n");
        assert_eq!(h.text("a.rs"), "чужое\n");
        h.change_on_disk("a.rs", "xalpha\n");
        assert_eq!(
            (h.text("a.rs"), h.dirty("a.rs")),
            ("xalpha\n".into(), false)
        );
    });
}

/// Своё изменение прежнего открытия новому открытию ничего не говорит.
#[test]
fn own_write_of_the_former_opening_is_foreign_to_the_new_one() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        h.settle();
        h.rewrite("a.rs", "чужое\n");
        drop_text(h, "a.rs");
        h.open("a.rs", false);
        assert_eq!(h.text("a.rs"), "чужое\n");
        h.change_on_disk("a.rs", "xalpha\n");
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// "Не прочесть" - об открытом файле: закрытый и открытый заново его не помнит.
#[test]
fn unreadable_mark_is_forgotten_with_the_text() {
    use std::os::unix::fs::PermissionsExt;
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.rewrite("a.rs", "закрыт от чтения\n");
        let allow = |h: &Harness, mode| {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(h.path("a.rs"), mode).unwrap();
        };
        allow(h, 0o000);
        h.watched(&["a.rs"]);
        h.settle();
        h.close("a.rs");
        allow(h, 0o600);
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        h.rewrite("a.rs", "другой\n");
        h.open("a.rs", false);
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.text("a.rs"), "закрыт от чтения\n");
    });
}

/// `Texts` запаниковал, пока читается "взять с диска": прочитанное не нужно, вопрос ждёт ответа.
#[test]
fn taking_is_forgotten_when_texts_panic() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let taken = h.run_works();
        panic_on_key(h, ComponentId::Texts);
        h.finish(taken);
        assert_eq!((h.text("a.rs"), h.questions()), ("xalpha\n".into(), 1));
        h.wait(0);
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("с диска\n".into(), 0));
    });
}

/// Пока читалось изменение снаружи, на диск вернулось известное: вопроса нет, прочитанное не нужно.
#[test]
fn taken_after_the_question_is_closed_is_dropped() {
    in_both_orders(FILES, |h| {
        edited(h);
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        h.change_on_disk("a.rs", "чужое\n");
        h.key("Enter");
        let taken = h.run_works();
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        while h.exec.receive_background() {}
        let check = h.run_works();
        h.finish(check);
        assert_eq!(h.questions(), 0);
        h.finish(taken);
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("xalpha\n".into(), true));
    });
}

/// Вместо удалённого появился нечитаемый: спрашивать не о чем, правок нет.
#[test]
fn unreadable_file_in_place_of_the_deleted_asks_nothing() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        fs::remove_file(h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.questions(), 1);
        fs::create_dir(h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!((h.questions(), h.text("a.rs")), (0, "alpha\n".into()));
    });
}

/// Текст сменился, пока читали диск, и правок в нём снова нет: диск читается ещё раз.
#[test]
fn check_of_the_former_text_is_repeated() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.rewrite("a.rs", "с диска\n");
        h.watched(&["a.rs"]);
        while h.exec.receive_background() {}
        let check = h.run_works();
        h.key("x");
        h.key("Ctrl+Z");
        h.finish(check);
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("с диска\n".into(), 0));
    });
}

/// Чтение отказало - ожидание кончилось: второе нажатие читает и берёт.
#[test]
fn refused_take_lets_take_again() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.change_on_disk("a.rs", "с диска\n");
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        fs::create_dir(h.path("a.rs")).unwrap();
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("xalpha\n".into(), 1));
        fs::remove_dir(h.path("a.rs")).unwrap();
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("с диска\n".into(), 0));
    });
}

/// Взятый файл удалён, пока его читали, слежка молчит: вопрос говорит об удалении.
#[test]
fn file_deleted_before_it_is_taken_is_checked_again() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.change_on_disk("a.rs", "с диска\n");
        let title = |h: &Harness| {
            let question = AreaId::FileQuestion((ComponentId::Disk, h.path("a.rs")));

            h.see::<Dialog>(&question).unwrap().title.clone()
        };
        let changed = title(h);
        fs::remove_file(h.path("a.rs")).unwrap();
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("xalpha\n".into(), 1));
        assert_ne!(title(h), changed);
    });
}

/// Файл сменился ещё раз, пока его брали: в тексте последнее, в каком бы порядке ни пришли итоги.
#[test]
fn file_changed_again_while_taken_is_read_again() {
    for checked_first in [true, false] {
        in_both_orders(FILES, |h| {
            edited(h);
            h.change_on_disk("a.rs", "раз\n");
            h.key("Enter");
            let taken = h.run_works();
            h.rewrite("a.rs", "два два\n");
            h.watched(&["a.rs"]);
            while h.exec.receive_background() {}
            let check = h.run_works();
            let (first, second) = match checked_first {
                true => (check, taken),
                false => (taken, check),
            };
            h.finish(first);
            h.finish(second);
            h.settle();
            assert_eq!(
                (h.text("a.rs"), h.questions(), h.dirty("a.rs")),
                ("два два\n".into(), 0, false)
            );
        });
    }
}

/// Берётся изменение снаружи, а на диск вернулось прежнее своё изменение другой истории правок.
#[test]
fn own_write_returned_while_the_foreign_is_taken_is_read() {
    for checked_first in [true, false] {
        in_both_orders(FILES, |h| {
            edited(h);
            h.key("Ctrl+S");
            h.settle();
            h.key("y");
            h.change_on_disk("a.rs", "чужое\n");
            assert_eq!(h.questions(), 1);
            h.key("Enter");
            let taken = h.run_works();
            h.rewrite("a.rs", "xalpha\n");
            h.watched(&["a.rs"]);
            while h.exec.receive_background() {}
            let check = h.run_works();
            let (first, second) = match checked_first {
                true => (check, taken),
                false => (taken, check),
            };
            h.finish(first);
            h.finish(second);
            h.settle();
            let text = match checked_first {
                // Вопрос ушёл раньше, чем прочитано: брать нечего.
                true => "xyalpha\n",
                false => "xalpha\n",
            };
            let dirty = checked_first;
            assert_eq!(
                (h.text("a.rs"), h.questions(), h.dirty("a.rs")),
                (text.into(), 0, dirty)
            );
        });
    }
}

/// Пока пишется, правка отменена и снова просят записать: на диске то, что в тексте.
#[test]
fn undone_while_written_is_written_again() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        let first = h.run_works();
        h.key("Ctrl+Z");
        assert!(h.dirty("a.rs"), "пишется не то, что в тексте");
        h.key("Ctrl+S");
        h.finish(first);
        h.settle();
        written(h, "alpha\n");
    });
}

/// Ctrl+S чистого текста файл не трогает, и повторная просьба о записанном - тоже.
#[test]
fn clean_text_is_not_written() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.rewrite("a.rs", "чужое\n");
        h.key("Ctrl+S");
        assert_eq!(h.see::<PendingWrite>(&h.path("a.rs")), None);
        h.settle();
        assert_eq!((h.on_disk("a.rs"), h.questions()), ("чужое\n".into(), 0));
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.text("a.rs"), "чужое\n");
        h.key("x");
        h.key("Ctrl+S");
        let first = h.run_works();
        h.key("Ctrl+S");
        h.finish(first);
        assert_eq!(h.see::<PendingWrite>(&h.path("a.rs")), None);
        h.key("y");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.dirty("a.rs")),
            ("xчужое\n".into(), true)
        );
    });
}

// Закрытие.

/// Спрошенное о закрытии вкладки записано, пока вопрос висел: вопрос отменён, вкладка на месте.
#[test]
fn question_about_saved_texts_is_taken_off() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        h.key("y");
        h.key("Ctrl+S");
        h.key("Ctrl+W");
        assert!(h.popup(AreaId::Modal));
        h.settle();
        assert!(!h.popup(AreaId::Modal));
        assert_eq!(h.text("a.rs"), "xyalpha\n");
        written(h, "xyalpha\n");
        h.key("z");
        h.key("Ctrl+W");
        assert!(h.popup(AreaId::Modal), "о новых правках спрошено");
    });
}

/// Под вопросом о закрытии окна то же записал другой: вопрос отменён, окно открыто.
#[test]
fn question_about_the_text_written_by_another_is_taken_off() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.quit();
        assert!(h.popup(AreaId::Modal));
        h.change_on_disk("a.rs", "xalpha\n");
        assert!(!h.popup(AreaId::Modal) && !h.exec.should_close());
        written(h, "xalpha\n");
    });
}

/// Файл под вопросом переименован: "Сохранить" пишет его под новым именем.
#[test]
fn renamed_text_under_the_question_is_saved() {
    for key in [CLOSE, "Ctrl+W"] {
        in_both_orders(FILES, |h| {
            edited(h);
            h.act(key);
            h.rename("a.rs", "d.rs");
            assert!(h.popup(AreaId::Modal));
            h.key("Enter");
            h.settle();
            assert_eq!(h.on_disk("d.rs"), "xalpha\n");
            assert_eq!(h.exec.should_close(), key == CLOSE);
            assert_eq!(h.text("d.rs") == "<закрыт>", key == "Ctrl+W");
        });
    }
}

/// Из двух файлов под вопросом один перечитан, второй записан: вопрос ждёт ответа о первом;
/// первый закрыт - спрашивать не о чем.
#[test]
fn question_stands_while_a_taken_text_is_under_it() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Enter");
        let taken = h.run_works();
        h.open("b.rs", false);
        h.key("y");
        h.quit();
        assert!(h.popup(AreaId::Modal));
        h.finish(taken);
        h.change_on_disk("b.rs", &h.text("b.rs"));
        assert!(!h.dirty("a.rs") && !h.dirty("b.rs"));
        assert!(h.popup(AreaId::Modal));
        drop_text(h, "a.rs");
        assert!(!h.popup(AreaId::Modal) && !h.exec.should_close());
    });
}

#[test]
fn both_saved_tabs_close_and_the_edited_one_stays() {
    in_both_orders(FILES, |h| {
        for name in ["c.rs", "b.rs", "a.rs"] {
            h.open(name, false);
            h.key("x");
        }
        h.key("Ctrl+W");
        h.key("Enter");
        let first = h.run_works();
        h.key("Ctrl+Tab");
        h.key("Ctrl+W");
        h.key("Enter");
        let second = h.run_works();
        h.key("y");
        h.finish(first);
        h.finish(second);
        h.settle();
        let texts = ["a.rs", "b.rs", "c.rs"].map(|name| h.text(name));
        assert_eq!(texts.iter().filter(|text| *text == "<закрыт>").count(), 1);
        assert_eq!(h.text("a.rs"), "<закрыт>");
        assert!(h.text("c.rs").starts_with("xy"), "правлен после ответа");
    });
}

/// Вкладка правлена после начала записи: закрытие спрашивает.
/// Правлена после ответа "Сохранить": вкладка остаётся и после следующей записи.
#[test]
fn tab_edited_since_the_answer_stays() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+W");
        h.key("Enter");
        let first = h.run_works();
        h.key("y");
        h.finish(first);
        h.settle();
        h.key("Ctrl+S");
        h.settle();
        written(h, &h.text("a.rs"));
        assert!(h.text("a.rs").contains('y'));
    });
}

#[test]
fn tab_edited_since_the_write_is_asked_about() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        h.key("y");
        h.key("Ctrl+W");
        assert!(h.popup(AreaId::Modal));
        h.key("Esc");
    });
}

// Окошки.

#[test]
fn window_of_another_asker_waits_for_its_turn() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.exec.close_requested();
        assert_eq!(h.title().as_deref(), Some("проба"));
        h.key("Enter");
        assert_eq!(note(h).chosen, [yes()]);
        assert!(h.title().is_some_and(|title| title != "проба"));
        h.key("Esc");
        assert!(!h.popup(AreaId::Modal) && !h.exec.should_close());
    });
}

/// Окошко того же спросившего заменяет прежнее - открытое и ждущее; прежнему сказано об отмене.
#[test]
fn window_of_the_same_asker_replaces_the_former() {
    for waiting in [false, true] {
        in_both_orders(FILES, |h| {
            edited(h);
            if waiting {
                h.quit();
            }
            h.exec.send(ObserverProbeMsg::AskQuestion);
            h.exec.send(ObserverProbeMsg::AskOtherQuestion);
            assert_eq!(note(h).chosen, [Reply::Withdrawn]);
            if waiting {
                h.key("Esc");
            }
            assert_eq!(h.title().as_deref(), Some("другая проба"));
            h.key("Enter");
            assert_eq!(h.title(), None);
            assert_eq!(note(h).chosen, [Reply::Withdrawn, yes()]);
        });
    }
}

#[test]
fn waiting_window_taken_off_is_never_shown() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.quit();
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.exec.send(ObserverProbeMsg::CancelQuestion);
        h.key("Esc");
        assert_eq!(h.title(), None);
        assert_eq!(note(h).chosen, []);
    });
}

/// Закрытое нажатием мимо меню сдвинуло область: нажатие - тому, что под точкой после него.
#[test]
fn press_past_the_menu_goes_to_what_is_there_after_it() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(ObserverProbeMsg::Drawer);
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.click_at(Point { x: 550.0, y: 110.0 }, Button::Left);
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(caret(h, "a.rs"), (1, 0));
    });
}

#[test]
fn second_line_of_input_closes_the_first_whoever_owns_it() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("Ctrl+F");
        h.key("q");
        h.exec.send(ObserverProbeMsg::Line);
        assert!(h.see::<Prompt>(&()).is_none());
        assert_eq!(h.focus(), LINE_AREA);
        h.key("z");
        assert_eq!(h.text("a.rs"), "alpha\n");
        h.key("Esc");
        assert_eq!(h.focus(), h.text_area("a.rs"));
        h.exec.send(ObserverProbeMsg::Line);
        h.key("Ctrl+F");
        assert!(!h.visible(&LINE_AREA));
        assert_eq!(h.focus(), INPUT_LINE);
        h.peek("b.rs");
        h.settle();
        assert_eq!(
            h.prompt().unwrap().kind,
            crate::search::view::SearchKind::Grep,
            "окошко поиска - тоже строка"
        );
        h.exec.send(ObserverProbeMsg::Line);
        assert!(h.prompt().is_none());
        assert_eq!(h.text("b.rs"), "<закрыт>");
        h.key("Esc");
        h.settle();
    });
}

#[test]
fn second_line_returns_the_keys_to_where_the_first_took_them() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(ObserverProbeMsg::Tree);
        h.click(&TREE, 0, 0);
        h.key("Ctrl+F");
        h.exec.send(ObserverProbeMsg::Line);
        h.key("Esc");
        assert_eq!(h.focus(), TREE);
    });
}

/// Экран, взявший фокус, остаётся под строкой: она вернёт фокус ему, а не прежнему владельцу.
#[test]
fn line_over_a_screen_returns_the_keys_to_the_screen() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(ObserverProbeMsg::Tree);
        h.click(&TREE, 0, 0);
        h.exec.send(ObserverProbeMsg::Screen);
        assert_eq!(h.focus(), SCREEN);
        h.exec.send(ObserverProbeMsg::Line);
        assert_eq!(h.focus(), LINE_AREA);
        h.key("Esc");
        assert_eq!(h.focus(), SCREEN);
    });
}

// Серверы языка и подсказка.

#[test]
fn question_waiting_for_the_pause_is_refused_when_the_file_is_closed() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec
            .send(ObserverProbeMsg::AskOnEdit(QuestionKind::Inlays(0..1)));
        h.key("x");
        h.settle();
        assert_eq!(note(h).answers, []);
        drop_text(h, "a.rs");
        assert_eq!(note(h).answers, [None]);
    });
}

#[test]
fn server_that_lived_long_is_raised_with_all_its_texts() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.problems("a.rs", &[0]);
        h.settle();
        h.wait(60_000);
        h.take_notices();
        h.servers_die();
        h.work();
        assert!(h.see::<Problems>(&h.path("a.rs")).is_none());
        let mut notes = h.take_notices();
        notes.sort();
        assert_eq!(
            (h.server_start_count(), notes),
            (2, vec!["open a.rs".into(), "open b.rs".into()])
        );
    });
}

/// Упавший при запуске сервер сам не поднимается, что бы ни делалось с файлами.
#[test]
fn server_that_panicked_at_the_start_is_not_raised() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.wait(59_000);
        h.servers_die();
        h.settle();
        let down = |h: &Harness| assert_eq!((h.server_start_count(), h.servers().len()), (1, 0));
        down(h);
        h.key("x");
        h.settle();
        h.wait(1_000);
        down(h);
        h.key("Ctrl+S");
        h.settle();
        down(h);
        h.open("c.rs", false);
        down(h);
        h.point("c.rs", 0, 0);
        h.settle();
        assert_eq!(h.hint(), None);
        down(h);
        panic_on_key(h, ComponentId::Servers);
        h.settle();
        down(h);
    });
}

/// Выключенный и включённый язык упавший при запуске сервер не поднимает.
#[test]
fn server_that_panicked_at_the_start_is_not_raised_with_its_language() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.servers_die();
        h.settle();
        for _ in 0..2 {
            h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        }
        h.settle();
        assert_eq!((h.server_start_count(), h.servers().len()), (1, 0));
    });
}

/// Клавиша, которая ни текста, ни видимого не меняет, убирает подсказку и отменяет вопрос.
#[test]
fn any_key_takes_the_hint_and_the_question_off() {
    for answered in [true, false] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.point("a.rs", 0, 0);
            h.work();
            if answered {
                h.settle();
                assert!(h.hint().is_some());
            }
            h.key("Right");
            h.settle();
            assert_eq!(h.hint(), None);
        });
    }
}

/// Подсказка и вопрос - о том, что под указателем сейчас; одно колесо без клавиш их отменяет.
#[test]
fn wheel_takes_the_question_off() {
    in_both_orders(&[("a.rs", &"alpha beta\n".repeat(60))], |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.work();
        let at = h.at(&h.text_area("a.rs"), 0, 1);
        h.wheel(at, 1.0);
        h.settle();
        assert_eq!(h.see::<Hover>(&()), None);
    });
}

// Переименование.

fn shown(h: &Harness) -> (Vec<String>, bool) {
    let view = h.see::<ShownFiles>(&()).unwrap();
    let name = |path: &Option<std::path::PathBuf>| {
        let name = path.as_ref().and_then(|path| path.file_name());

        name.map_or(String::new(), |name| name.to_string_lossy().into())
    };

    (view.shown.iter().map(name).collect(), view.right_active)
}

/// Вкладки активной панели по порядку, с показанной.
fn row(h: &mut Harness) -> Vec<String> {
    let mut row = Vec::new();
    loop {
        let (names, right) = shown(h);
        let name = names[usize::from(right)].clone();
        if row.contains(&name) {
            return row;
        }
        row.push(name);
        h.key("Ctrl+Tab");
    }
}

#[test]
fn renamed_file_is_the_same_text_in_the_same_tab() {
    let lines: String = (0..200).map(|at| format!("{at}\n")).collect();
    in_both_orders(&[("a.rs", &lines), ("b.rs", "b"), ("c.rs", "c")], |h| {
        for name in ["b.rs", "a.rs", "c.rs"] {
            h.open(name, false);
        }
        h.open("a.rs", false);
        h.key("x");
        let at = h.at(&h.text_area("a.rs"), 3, 3);
        h.wheel(at, 13.0);
        h.wait(30);
        let known = |h: &Harness, name: &str| {
            let path = h.path(name);
            let text = h.see::<Text>(&path).unwrap();
            let view = h.see::<Viewport>(&path).unwrap();

            (
                text.revision(),
                text.disk,
                text.dirty,
                view.top,
                view.vertical_animation,
            )
        };
        let before = known(h, "a.rs");
        assert!(before.4.is_some(), "едет");
        h.rename("a.rs", "d.py");
        assert_eq!(known(h, "d.py"), before);
        assert_eq!(h.text("a.rs"), "<закрыт>");
        assert_ne!(
            h.see::<Text>(&h.path("d.py")).unwrap().language,
            h.see::<Text>(&h.path("b.rs")).unwrap().language,
            "язык - по новому имени"
        );
        assert_eq!(h.focus(), h.text_area("d.py"));
        h.settle();
        assert_eq!(row(h), ["d.py", "c.rs", "b.rs"]);
        h.key("Ctrl+S");
        h.settle();
        assert!(
            h.on_disk("d.py").starts_with("x0"),
            "пишется под новым именем"
        );
        assert!(!h.path("a.rs").exists());
        h.key("Ctrl+Z");
        assert!(h.text("d.py").starts_with("0\n"));
    });
}

#[test]
fn renamed_folder_takes_its_files_in_both_panels() {
    in_both_orders(FILES, |h| {
        fs::create_dir(h.path("old")).unwrap();
        for (name, text) in [("old/e.rs", "e"), ("old/f.rs", "f"), ("older.rs", "g")] {
            h.rewrite(name, text);
        }
        h.open("a.rs", false);
        h.open("older.rs", false);
        h.open("old/e.rs", false);
        h.open("old/f.rs", true);
        h.key("x");
        let before = shown(h);
        assert_eq!(before, (vec!["e.rs".into(), "f.rs".into()], true));
        h.rename("old", "new");
        h.settle();
        assert_eq!(shown(h), before);
        assert_eq!(
            (h.text("new/e.rs"), h.text("new/f.rs")),
            ("e".into(), "xf".into())
        );
        assert_eq!((h.text("older.rs"), h.questions()), ("g".into(), 0));
        assert!(h.dirty("new/f.rs") && !h.dirty("new/e.rs"));
    });
}

/// Переименован поверх открытого без правок: остаётся переименованный, на своём месте.
#[test]
fn file_renamed_over_an_open_one_takes_its_name() {
    in_both_orders(FILES, |h| {
        for name in ["b.rs", "c.rs", "a.rs"] {
            h.open(name, false);
        }
        h.key("x");
        h.rename("a.rs", "b.rs");
        h.settle();
        assert_eq!(
            (h.text("b.rs"), h.text("a.rs")),
            ("xalpha\n".into(), "<закрыт>".into())
        );
        assert_eq!(row(h), ["b.rs", "c.rs"]);
    });
}

#[test]
fn renamed_tab_still_closes_after_its_write() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+W");
        h.key("Enter");
        let first = h.run_works();
        // Итог записи придёт о прежнем имени; нынешнее сверяет слежка.
        h.rename("a.rs", "d.rs");
        h.finish(first);
        assert_eq!(h.text("d.rs"), "xalpha\n");
        h.watched(&["a.rs", "d.rs"]);
        h.settle();
        assert_eq!(
            (h.text("d.rs"), h.on_disk("d.rs")),
            ("<закрыт>".into(), "xalpha\n".into())
        );
    });
}

/// Переезд закончился, пока окно ждало записи: правки записаны не туда или не записаны вовсе.
#[test]
fn window_waits_for_the_renamed_text() {
    for written_first in [false, true] {
        in_both_orders(FILES, |h| {
            edited(h);
            h.quit();
            h.key("Enter");
            let first = if written_first {
                h.run_works()
            } else {
                Vec::new()
            };
            h.rename("a.rs", "d.rs");
            assert!(!h.exec.should_close(), "правки ещё не на диске");
            h.finish(first);
            h.watched(&["a.rs", "d.rs"]);
            h.settle();
            assert_eq!(h.exec.should_close(), written_first);
            assert_eq!(h.on_disk("d.rs") == "xalpha\n", written_first);
        });
    }
}

#[test]
fn rename_is_survived_wherever_panes_or_texts_panic() {
    let rename: fn(&mut Harness) = |h| h.rename("a.rs", "d.rs");
    fn ready(h: &mut Harness) {
        h.open("b.rs", false);
        h.open("a.rs", false);
        h.key("x");
        h.open("c.rs", true);
    }
    let fell = panic_at_every_point(
        ComponentId::Panes,
        ComponentCall::Changed,
        (ready, rename),
        |h, name| {
            h.check();
            assert_eq!(h.text("d.rs"), "xalpha\n", "{name}");
            assert_eq!(
                shown(h),
                (vec!["d.rs".into(), "c.rs".into()], true),
                "{name}"
            );
            h.key("Ctrl+1");
            assert_eq!(row(h), ["d.rs", "b.rs"], "{name}");
        },
    );
    assert!(fell > 6, "{fell}");
    let fell = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::OnEvent,
        (ready, rename),
        |h, name| {
            h.settle();
            h.wait(0);
            h.settle();
            h.check();
            let moved = h.text("d.rs") == "xalpha\n";
            assert_eq!(h.text("a.rs") == "xalpha\n", !moved, "{name}");
            assert_eq!(
                h.questions(),
                usize::from(!moved),
                "{name}: файла нет - спрошено"
            );
            // Пишется туда, как текст зовётся.
            let path = h.path(if moved { "d.rs" } else { "a.rs" });
            assert_eq!(
                h.see::<Text>(&path).unwrap().snapshot.path(),
                path,
                "{name}"
            );
        },
    );
    assert!(fell > 2, "{fell}");
}

// Предпросмотр.

fn peek(h: &mut Harness, name: &str) {
    h.peek(name);
}

#[test]
fn text_opened_for_the_preview_goes_with_it() {
    let leave: [fn(&mut Harness); 4] = [
        |h| h.key("Esc"),
        |h| h.key("Ctrl+F"),
        |h| peek(h, "c.rs"),
        |h| {
            h.panic_at(ComponentId::Search, ComponentCall::Paint, 0);
            h.resize(700.0, 300.0);
            h.assert_panicked();
        },
    ];
    for read_first in [true, false] {
        for (case, leave) in leave.into_iter().enumerate() {
            in_both_orders(FILES, |h| {
                h.open("a.rs", false);
                peek(h, "b.rs");
                let read = h.run_works();
                if read_first {
                    h.finish(read);
                    assert_eq!(h.text("b.rs"), "beta\n");
                    leave(h);
                } else {
                    leave(h);
                    h.finish(read);
                    h.work();
                    let opened = h.take_notices().contains(&"open b.rs".into());
                    assert!(!opened, "{case}: чтение не отменено");
                }
                h.settle();
                let left = (h.text("a.rs"), h.text("b.rs"));
                assert_eq!(
                    left,
                    ("alpha\n".into(), "<закрыт>".into()),
                    "{case} {read_first}"
                );
                h.key("Esc");
                assert_eq!(h.text("c.rs"), "<закрыт>");
            });
        }
    }
}

#[test]
fn text_of_the_preview_stays_when_edited_or_selected() {
    let keep: [fn(&mut Harness); 3] = [
        |h| {
            h.click(&h.text_area("b.rs"), 0, 0);
            h.key("y");
            h.key("Ctrl+Z");
            h.key("Esc");
        },
        |h| h.key("Enter"),
        // Открыт ещё и как обычный, предпросмотр закрыт после.
        |h| {
            h.ask_open("b.rs", false);
            peek(h, "c.rs");
            h.settle();
            h.key("Esc");
        },
    ];
    for (case, keep) in keep.into_iter().enumerate() {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            peek(h, "b.rs");
            h.settle();
            let reads = h.reads();
            keep(h);
            h.settle();
            assert!(!h.visible(&INPUT_LINE), "{case}");
            assert_eq!(h.text("b.rs"), "beta\n", "{case}");
            if case == 1 {
                assert_eq!(h.reads(), reads, "открытый не перечитан");
                assert_eq!(h.focus(), h.text_area("b.rs"));
            }
        });
    }
}

/// Чтение для предпросмотра и обычное открытие - одно: остаётся обычное, в любом порядке.
#[test]
fn file_read_for_the_preview_and_asked_for_stays() {
    for peek_first in [true, false] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            if peek_first {
                peek(h, "b.rs");
                h.ask_open("b.rs", false);
            } else {
                h.ask_open("b.rs", false);
                peek(h, "b.rs");
            }
            let read = h.run_works();
            h.key("Esc");
            h.finish(read);
            h.settle();
            assert_eq!(h.text("b.rs"), "beta\n");
            assert_eq!(
                h.see::<ShownFiles>(&()).unwrap().active(),
                Some(&h.path("b.rs"))
            );
        });
    }
}

#[test]
fn preview_of_an_open_file_leaves_its_tab() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        h.open("a.rs", false);
        peek(h, "b.rs");
        h.settle();
        assert_eq!(h.reads(), 2);
        h.key("Esc");
        h.settle();
        assert_eq!(h.text("b.rs"), "beta\n");
        assert_eq!(h.focus(), h.text_area("a.rs"));
    });
}

/// Окно сжато до точки: предпросмотр не закрыт, его текст цел.
#[test]
fn preview_squeezed_to_nothing_keeps_its_text() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        peek(h, "b.rs");
        h.settle();
        h.resize(0.0, 0.0);
        h.settle();
        h.resize(800.0, 400.0);
        assert_eq!(h.text("b.rs"), "beta\n");
        h.key("Esc");
        h.settle();
    });
}

#[test]
fn selected_file_opens_with_the_caret_at_its_place() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        for name in ["b.rs", "b.rs", "a.rs"] {
            let (path, at) = (h.path(name), Some((0, 2).into()));
            let how = OpenParams {
                show: true,
                ..OpenParams::default()
            };
            h.exec.send(TextsMsg::Open { path, at, how });
            h.settle();
            assert_eq!((caret(h, name), h.focus()), ((0, 2), h.text_area(name)));
            h.key("Left");
        }
    });
}

// Несколько паник подряд и бесконечный цикл.

#[test]
fn edits_are_rescued_after_every_panic() {
    for panics in [1, 3] {
        in_both_orders(FILES, |h| {
            for name in ["c.rs", "b.rs", "a.rs"] {
                h.open(name, false);
            }
            h.key("x");
            h.key("Ctrl+Tab");
            h.key("y");
            for _ in 0..panics {
                panic_on_key(h, ComponentId::Hints);
            }
            assert_eq!(h.exec.should_close(), panics == 3);
            let rescued = ["a.rs", "b.rs", "c.rs"].map(|name| h.rescued(name));
            assert_eq!(
                rescued,
                ["a.rs", "b.rs", "c.rs"].map(|name| { h.dirty(name).then(|| h.text(name)) })
            );
            assert_eq!(rescued.iter().flatten().count(), 2);
        });
    }
}

/// Правка сделана той же доставкой, что прервана паникой: в аварийной копии то, что
/// осталось в тексте.
#[test]
fn edit_of_the_panicked_delivery_is_rescued() {
    let letter: fn(&mut Harness) = |h| h.key("y");
    let fell = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::Input,
        (edited, letter),
        |h, name| {
            assert_eq!(h.rescued("a.rs"), Some(h.text("a.rs")), "{name}");
        },
    );
    assert!(fell > 4, "{fell}");
}

/// Запаниковал и сброшенный вид: в аварийной копии последнее опубликованное, окно закрыто.
#[test]
fn view_that_always_panics_is_the_exit_with_the_rescue() {
    in_both_orders(FILES, |h| {
        edited(h);
        panic_injection::inject(Some(InjectedPanic {
            component: ComponentId::Texts,
            method: ComponentCall::ComputeView,
            call_number: 0,
            checkpoint: 0,
            times: 20,
        }));
        h.key("y");
        panic_injection::inject(None);
        assert!(h.exec.should_close());
        assert_eq!(h.rescued("a.rs").as_deref(), Some("xalpha\n"));
    });
}

#[test]
fn rescued_is_forgotten_after_the_write() {
    in_both_orders(FILES, |h| {
        edited(h);
        panic_on_key(h, ComponentId::Hints);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued("a.rs"), None);
    });
}

/// Смену проекта спросили, правленый текст ещё открыт: аварийная копия - под своим проектом.
#[test]
fn text_of_the_project_being_left_is_rescued() {
    in_both_orders(FILES, |h| {
        edited(h);
        fs::create_dir(h.path("другой")).unwrap();
        h.exec
            .send(crate::session::msg::SessionMsg::Open(h.path("другой")));
        h.settle();
        panic_on_key(h, ComponentId::Hints);
        assert_eq!(h.rescued("a.rs").as_deref(), Some("xalpha\n"));
    });
}

#[test]
fn circle_of_messages_is_cut_and_the_third_is_the_exit() {
    in_both_orders(FILES, |h| {
        edited(h);
        for _ in 0..2 {
            h.exec.send(ObserverProbeMsg::SendForever);
            assert!(!h.exec.should_close());
            h.key("y");
        }
        assert_eq!(h.text("a.rs"), "xyyalpha\n");
        assert!(h.rescued("a.rs").is_some());
        h.check();
        h.exec.send(ObserverProbeMsg::SendForever);
        assert!(h.exec.should_close());
        assert_eq!(h.rescued("a.rs").as_deref(), Some("xyyalpha\n"));
    });
}

#[test]
fn circle_on_the_end_of_the_write_leaves_no_write_behind() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.rewrite("a.rs", "чужое\n");
        h.exec.send(ObserverProbeMsg::SendForeverOnWritten);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.see::<PendingWrite>(&h.path("a.rs")), None);
    });
}

/// Бесконечный цикл прерван на любом шаге закрытия текста, в том числе на `changed`:
/// о закрытом знают все.
#[test]
fn circle_cut_on_the_closing_tells_everyone() {
    let mut closed = 0;
    for left in MAX_STEPS - 3..MAX_STEPS {
        let mut h = Harness::new(FILES, false);
        h.open("a.rs", false);
        let path = h.path("a.rs");
        h.exec.send(ObserverProbeMsg::CloseAfter { left, path });
        h.settle();
        let open = h.see::<Text>(&h.path("a.rs")).is_some();
        assert_eq!(h.exec.tabs().len(), usize::from(open), "{left}");
        closed += usize::from(!open);
        h.check();
    }
    assert_eq!(closed, 2, "на последнем закрыть не успели");
}

/// Запись шла дольше, чем помнится своё: событие слежки о ней - не изменение снаружи.
#[test]
fn slow_write_is_not_a_foreign_change() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.key("Esc");
        h.key("Ctrl+S");
        let written = h.run_works();
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        h.finish(written);
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.see::<ObserverLog>(&()).map(|note| note.changes), Some(0));
    });
}

fn standing(h: &Harness, name: &str) -> Option<String> {
    h.see::<FileQuestion>(&(ComponentId::Disk, h.path(name)))
        .map(|it| it.title.clone())
}

/// Не узнать, есть ли файл: вопрос о нём прежний, запись - отказ, правки целы.
#[test]
fn unreachable_file_changes_nothing() {
    in_both_orders(FILES, |h| {
        let dir = h.path("d");
        let mode = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
        fs::create_dir(&dir).unwrap();
        h.rewrite("d/e.rs", "delta\n");
        h.open("d/e.rs", false);
        h.key("x");
        mode(0o000);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.questions(), h.dirty("d/e.rs")), (0, true));
        mode(0o755);
        h.change_on_disk("d/e.rs", "чужое\n");
        let asked = standing(h, "d/e.rs");
        assert!(asked.is_some());
        mode(0o000);
        h.watched(&["d/e.rs"]);
        h.settle();
        assert_eq!(standing(h, "d/e.rs"), asked);
        mode(0o755);
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.on_disk("d/e.rs"), h.questions()), ("xdelta\n".into(), 0));
    });
}

/// Файл исчез между отметкой и чтением: он удалён, а не нечитаем.
#[test]
fn file_deleted_before_the_reading_is_closed() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.delete_on_next_read();
        h.change_on_disk("a.rs", "чужое\n");
        assert_eq!(h.questions(), 1);
        h.open("b.rs", false);
        h.key("y");
        h.rewrite("b.rs", "чужое\n");
        h.delete_on_next_read();
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.on_disk("b.rs"), h.questions()), ("ybeta\n".into(), 1));
    });
}

/// Слежка потеряла события: все открытые проверены на диске, об изменениях сказано всем.
#[test]
fn lost_watch_events_are_a_full_check() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        edited(h);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.key("Esc");
        h.rewrite("a.rs", "чужое\n");
        h.rewrite("b.rs", "чужое\n");
        h.watch_lost();
        h.settle();
        assert_eq!((h.text("b.rs"), h.questions()), ("чужое\n".into(), 1));
        assert_eq!(h.see::<ObserverLog>(&()).map(|note| note.changes), Some(1));
    });
}

/// Ждущее окошко встаёт на место отменённого: открытое меню закрыто, а не остаётся над ним.
#[test]
fn waiting_window_closes_the_open_menu() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.close("a.rs");
        // Фон окна под окошком не нажимается: меню действий - сообщением текста.
        h.exec.send(PopupMsg::Menu {
            cause: OpenCause {
                action: Action::Menu,
                spot: HitSpot::Keyboard,
            },
            area: text_area(h.path("a.rs")),
            anchor: Anchor::Point(Point { x: 100.0, y: 60.0 }),
            acts: vec![KeyAction::EditUndo],
            enabled: Vec::new(),
        });
        assert!(h.popup(AreaId::Menu), "меню открыто и над окошком");
        h.exec.send(ObserverProbeMsg::CancelQuestion);
        assert!(h.title().is_some(), "вопрос о правках показан");
        assert!(!h.popup(AreaId::Menu));
    });
}

/// Закрытое нажатием мимо меню сдвинуло область: фокус - у того, что под точкой после него.
#[test]
fn keys_go_to_what_is_under_the_press_after_the_menu_closes() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("Alt+1");
        assert_ne!(h.focus(), h.text_area("a.rs"));
        h.exec.send(ObserverProbeMsg::Drawer);
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.click_at(Point { x: 550.0, y: 110.0 }, Button::Left);
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(h.focus(), h.text_area("a.rs"));
    });
}
