//! Сценарии правил, по которым работают запись, закрытие, окошки, серверы, переименование,
//! предпросмотр и восстановление после паник: каждый не проходит, если его правило нарушить.

use std::fs;

use pepe_lib::platform;
use pepe_ui::text::{UiText, t};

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
        msg::{Anchor, PopupAnswer, PopupMsg, PopupQuestion, PopupRequest, QuestionOption},
        view::Dialog,
    },
    search::view::{INPUT_LINE, Prompt},
    servers::{msg::QuestionKind, view::Problems},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Text, Viewport},
    },
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")];

fn open_edited(h: &mut Harness) {
    h.open("a.rs", false);
    h.key("x");
}

/// Вызывает панику `component` нажатием, которое текста не меняет.
fn panic_on_key(h: &mut Harness, component: ComponentId) {
    h.panic_at(component, ComponentCall::OnEvent, 0);
    h.key("F9");
    h.assert_panicked();
}

fn close_discarding(h: &mut Harness, name: &str) {
    let paths = vec![h.path(name)];
    h.exec.send(TextsMsg::CloseDiscarding { paths });
}

fn observer_log(h: &Harness) -> super::probes::ObserverLogView {
    h.see::<ObserverLog>(&()).cloned().unwrap_or_default()
}

/// Проверяет, что на диске записан текст `text`, правок нет и спрашивать не о чем.
fn assert_saved(h: &Harness, text: &str) {
    assert_eq!(
        (h.on_disk("a.rs"), h.questions(), h.is_dirty("a.rs")),
        (text.into(), 0, false)
    );
}

// Диск и запись.

/// Ответ на окошко тестового компонента: нажата первая кнопка.
fn accepted_answer() -> Reply<PopupAnswer> {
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
        open_edited(h);
        h.key("Ctrl+S");
        h.settle();
        panic_on_key(h, ComponentId::Disk);
        h.wait(0);
        h.settle();
        let initial_changes = observer_log(h).changes;
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(
            (h.questions(), observer_log(h).changes),
            (0, initial_changes)
        );
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(
            observer_log(h).changes,
            initial_changes + 1,
            "со временем - чужая"
        );
    });
}

#[test]
fn own_write_of_the_closed_file_is_own() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+W");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "<закрыт>");
        let initial_changes = observer_log(h).changes;
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(observer_log(h).changes, initial_changes);
    });
}

/// Вкладка должна закрыться после записи. Паника `Disk`, который пишет, и `Texts`, который просит
/// записать, закрытие отменяет.
#[test]
fn tab_stays_when_its_write_was_lost() {
    for component in [ComponentId::Disk, ComponentId::Texts] {
        in_both_orders(FILES, |h| {
            open_edited(h);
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
            assert_saved(h, "xalpha\n");
            assert_eq!(h.text("a.rs"), "xalpha\n", "вкладка на месте");
        });
    }
}

#[test]
fn window_stays_when_its_write_was_lost() {
    for component in [ComponentId::Disk, ComponentId::Texts] {
        in_both_orders(FILES, |h| {
            open_edited(h);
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
            assert_saved(h, "xalpha\n");
            assert!(!h.exec.should_close());
        });
    }
}

/// Файл вернулся на место с прежней отметкой: вопроса нет, были в тексте правки или нет.
#[test]
fn file_moved_away_and_back_leaves_no_question() {
    for is_dirty in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            if is_dirty {
                h.key("x");
            }
            fs::rename(h.path("a.rs"), h.path("away")).unwrap();
            h.watched(&["a.rs"]);
            h.settle();
            assert_eq!(h.questions(), 1);
            fs::rename(h.path("away"), h.path("a.rs")).unwrap();
            h.watched(&["a.rs"]);
            h.settle();
            assert_eq!((h.questions(), h.is_dirty("a.rs")), (0, is_dirty));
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
        let question_area = AreaId::FileQuestion((ComponentId::Disk, h.path("a.rs")));
        assert_eq!(h.see::<Dialog>(&question_area).unwrap().buttons.len(), 1);
        h.key("Right");
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "<закрыт>");
    });
}

/// Во время записи с ответом "Записать мой" снова нажат Ctrl+S, а после неё файл сменился ещё раз:
/// об этой перемене пользователь не знал, и вторая запись о ней спрашивает.
#[test]
fn save_asked_again_does_not_overwrite_an_unseen_change() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        h.change_on_disk("a.rs", "чужое\n");
        assert_eq!(h.questions(), 1);
        // Отметка файла снова та, что известна тексту, поэтому первая запись пройдёт.
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.key("Ctrl+S");
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.key("y");
        h.key("Ctrl+S");
        let first_writes = h.run_works();
        h.rewrite("a.rs", "чужое после первой\n");
        h.finish(first_writes);
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs").as_str(), h.questions()),
            ("чужое после первой\n", 1)
        );
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_saved(h, "xyalpha\n");
    });
}

/// Пользователь ответил "Записать мой", а итог проверки файлов, начатой до ответа, пришёл посреди
/// записи: вопроса он не открывает. Второе чужое изменение, о котором в вопросе речи не было,
/// запись не затирает, а спрашивает снова.
#[test]
fn change_after_the_question_is_asked_about_by_the_write() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.change_on_disk("a.rs", "чужое\n");
        h.rewrite("a.rs", "чужое другое\n");
        h.watched(&["a.rs"]);
        h.receive_all();
        let finished_checks = h.run_works();
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.finish(finished_checks);
        assert_eq!(h.questions(), 0);
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs").as_str(), h.questions()),
            ("чужое другое\n", 1)
        );
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_saved(h, "xalpha\n");
    });
}

/// Отказ в записи отменяет и вторую просьбу записать, даже поверх чужого.
#[test]
fn refused_write_takes_the_second_request_off() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.change_on_disk("a.rs", "чужое\n");
        h.key("Ctrl+S");
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.on_disk("a.rs"), h.questions()), ("чужое\n".into(), 1));
    });
}

/// Итог записи потерян из-за паники. Проверка файлов и следующая запись узнают свой файл по
/// содержимому и ни о чём не спрашивают.
#[test]
fn write_whose_end_was_lost_is_recognized_by_its_content() {
    for is_checked in [true, false] {
        in_both_orders(FILES, |h| {
            open_edited(h);
            h.key("Ctrl+S");
            let finished_writes = h.run_works();
            h.panic_at(ComponentId::Disk, ComponentCall::Handle, 0);
            h.finish(finished_writes);
            h.assert_panicked();
            h.key("y");
            if is_checked {
                h.wait(0);
                h.settle();
                assert_eq!((h.questions(), h.is_dirty("a.rs")), (0, true));
            }
            h.key("Ctrl+S");
            h.settle();
            assert_saved(h, "xyalpha\n");
        });
    }
}

/// Запись, которая ещё ждёт в очереди, сброс `Disk` не отменяет.
#[test]
fn write_not_yet_begun_outlives_the_reset_of_disk() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        panic_on_key(h, ComponentId::Disk);
        h.settle();
        assert_saved(h, "xalpha\n");
    });
}

#[test]
fn save_asked_again_outlives_the_reset_of_disk() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        let first_writes = h.run_works();
        h.key("y");
        h.key("Ctrl+S");
        panic_on_key(h, ComponentId::Disk);
        h.finish(first_writes);
        h.settle();
        assert_saved(h, "xyalpha\n");
    });
}

/// `Texts` запаниковал, получив сообщение о конце записи.
#[test]
fn save_asked_again_outlives_the_reset_of_texts() {
    fn save_twice(h: &mut Harness) {
        open_edited(h);
        h.key("Ctrl+S");
        h.key("y");
        h.key("Ctrl+S");
    }
    let panic_count = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::Changed,
        (save_twice, Harness::settle),
        |h, panic_name| {
            h.settle();
            h.wait(0);
            h.settle();
            assert_eq!(h.on_disk("a.rs"), "xyalpha\n", "{panic_name}");
            assert_eq!(h.questions(), 0, "{panic_name}");
        },
    );
    assert!(panic_count > 1, "{panic_count}");
}

/// Вторая запись исполнила просьбу сохранить: набранное во время неё само не пишется.
#[test]
fn typed_during_the_second_write_is_not_written() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        h.key("y");
        h.key("Ctrl+S");
        let first_writes = h.run_works();
        h.finish(first_writes);
        h.key("z");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.is_dirty("a.rs")),
            ("xyalpha\n".into(), true)
        );
    });
}

/// Итог старой записи пришёл после перечитывания, а записанное ею снова лежит на диске: текст
/// перечитан с диска, а не помечен записанным.
#[test]
fn end_of_the_write_before_the_reload_says_nothing_of_the_text() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        let first_writes = h.run_works();
        panic_on_key(h, ComponentId::Disk);
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        h.rewrite("a.rs", "чужое\n");
        h.wait(0);
        h.settle();
        assert_eq!(h.questions(), 1);
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(
            (h.text("a.rs"), h.is_dirty("a.rs")),
            ("чужое\n".into(), false)
        );
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.finish(first_writes);
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("xalpha\n".into(), 0));
    });
}

/// На диск вернулась своя запись, сделанная до перечитывания: следующая запись её не затирает, а
/// спрашивает.
#[test]
fn own_write_before_the_reload_is_not_overwritten() {
    in_both_orders(FILES, |h| {
        open_edited(h);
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

/// Итог прежней записи не считается концом следующей.
#[test]
fn end_of_the_former_write_leaves_the_next_one() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        let first_writes = h.run_works();
        panic_on_key(h, ComponentId::Disk);
        h.key("y");
        h.key("Ctrl+S");
        h.finish(first_writes);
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
        open_edited(h);
        h.change_on_disk("a.rs", "xalpha\n");
        assert_saved(h, "xalpha\n");
        h.key("Ctrl+Z");
        assert_eq!(
            (h.text("a.rs"), h.is_dirty("a.rs")),
            ("alpha\n".into(), true)
        );
        h.key("Ctrl+S");
        h.settle();
        assert_saved(h, "alpha\n");
    });
}

/// Байты русского текста в кодировке cp1251.
pub(super) fn cp1251(text: &str) -> Vec<u8> {
    let encode_char = |char: char| match char {
        'А'..='я' => (char as u32 - 'А' as u32 + 0xC0) as u8,
        _ => char as u8,
    };

    text.chars().map(encode_char).collect()
}

const RUSSIAN: &str = "Привет, мир: это проверка кодировки текста\n";

#[test]
fn same_text_in_another_encoding_is_read_again() {
    in_both_orders(&[("a.rs", RUSSIAN)], |h| {
        h.open("a.rs", false);
        let text_encoding =
            |h: &Harness| h.see::<Text>(&h.path("a.rs")).unwrap().snapshot.encoding();
        let initial_encoding = text_encoding(h);
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        assert_ne!(text_encoding(h), initial_encoding);
        assert_eq!(
            (h.text("a.rs"), h.is_dirty("a.rs")),
            (RUSSIAN.into(), false)
        );
    });
}

/// По новым байтам файла кодировку не узнать: файл читается в прежней кодировке текста, и история
/// правок цела.
#[test]
fn touched_file_is_read_in_the_encoding_of_its_text() {
    in_both_orders(&[], |h| {
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        h.open("a.rs", false);
        assert_eq!(h.text("a.rs"), RUSSIAN);
        let encoding = |h: &Harness| h.see::<Text>(&h.path("a.rs")).unwrap().snapshot.encoding();
        let initial_encoding = encoding(h);
        h.key("Down");
        for _ in RUSSIAN.chars() {
            h.key("Backspace");
        }
        let emptied = h.text("a.rs");
        h.key("a");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "a");
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        h.save_from_outside("a.rs");
        assert_eq!(encoding(h), initial_encoding);
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), emptied, "история правок цела");
        for _ in RUSSIAN.chars() {
            h.key("Ctrl+Z");
        }
        assert_eq!(h.text("a.rs"), RUSSIAN);
    });
}

/// Текст взял изменение снаружи, после чего на диск вернулась своя последняя запись: она прочитана.
#[test]
fn own_write_returned_after_a_foreign_one_is_read() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        h.settle();
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        h.change_on_disk("a.rs", "чужое\n");
        assert_eq!(h.text("a.rs"), "чужое\n");
        h.change_on_disk("a.rs", "xalpha\n");
        assert_eq!(
            (h.text("a.rs"), h.is_dirty("a.rs")),
            ("xalpha\n".into(), false)
        );
    });
}

/// Запись, сделанная при прежнем открытии файла, для нового открытия - обычное изменение снаружи.
#[test]
fn own_write_of_the_former_opening_is_foreign_to_the_new_one() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        h.settle();
        h.rewrite("a.rs", "чужое\n");
        close_discarding(h, "a.rs");
        h.open("a.rs", false);
        assert_eq!(h.text("a.rs"), "чужое\n");
        h.change_on_disk("a.rs", "xalpha\n");
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Отметка "не прочесть" относится к открытому тексту и забывается, когда его закрывают.
#[test]
fn unreadable_mark_is_forgotten_with_the_text() {
    // Пользователь root читает и закрытый файл: отметке неоткуда взяться.
    if !pepe_lib::platform::permissions_are_enforced() {
        return;
    }
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.rewrite("a.rs", "закрыт от чтения\n");
        platform::set_mode(&h.path("a.rs"), 0o000).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        h.close("a.rs");
        platform::set_mode(&h.path("a.rs"), 0o600).unwrap();
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        h.rewrite("a.rs", "другой\n");
        h.open("a.rs", false);
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.text("a.rs"), "закрыт от чтения\n");
    });
}

/// `Texts` запаниковал, пока файл читался по ответу "взять с диска": прочитанное отброшено, вопрос
/// снова ждёт ответа.
#[test]
fn taking_is_forgotten_when_texts_panic() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Left");
        h.key("Enter");
        let finished_reads = h.run_works();
        panic_on_key(h, ComponentId::Texts);
        h.finish(finished_reads);
        assert_eq!((h.text("a.rs"), h.questions()), ("xalpha\n".into(), 1));
        h.wait(0);
        h.settle();
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("с диска\n".into(), 0));
    });
}

/// Пока читалось изменение снаружи, на диск вернулось то, что текст уже знает: вопрос закрыт,
/// прочитанное отброшено.
#[test]
fn taken_after_the_question_is_closed_is_dropped() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        h.change_on_disk("a.rs", "чужое\n");
        h.key("Enter");
        let finished_reads = h.run_works();
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.watched(&["a.rs"]);
        h.receive_all();
        let finished_checks = h.run_works();
        h.finish(finished_checks);
        assert_eq!(h.questions(), 0);
        h.finish(finished_reads);
        assert_eq!(
            (h.text("a.rs"), h.is_dirty("a.rs")),
            ("xalpha\n".into(), true)
        );
    });
}

/// На месте удалённого файла появился каталог, который не прочесть. Правок нет, поэтому спрашивать
/// не о чем.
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

/// Во время чтения диска текст правили и правку отменили: диск читается ещё раз.
#[test]
fn check_of_the_former_text_is_repeated() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.rewrite("a.rs", "с диска\n");
        h.watched(&["a.rs"]);
        h.receive_all();
        let finished_checks = h.run_works();
        h.key("x");
        h.key("Ctrl+Z");
        h.finish(finished_checks);
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("с диска\n".into(), 0));
    });
}

/// Чтение не удалось, и ожидание кончилось: следующее нажатие читает снова и берёт прочитанное.
#[test]
fn refused_take_lets_take_again() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.change_on_disk("a.rs", "с диска\n");
        fs::rename(h.path("a.rs"), h.path("away")).unwrap();
        fs::create_dir(h.path("a.rs")).unwrap();
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("xalpha\n".into(), 1));
        fs::remove_dir(h.path("a.rs")).unwrap();
        fs::rename(h.path("away"), h.path("a.rs")).unwrap();
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("с диска\n".into(), 0));
    });
}

/// Файл удалён, пока его читали, а события слежки нет: вопрос говорит уже об удалении.
#[test]
fn file_deleted_before_it_is_taken_is_checked_again() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.change_on_disk("a.rs", "с диска\n");
        let dialog_title = |h: &Harness| {
            let question_area = AreaId::FileQuestion((ComponentId::Disk, h.path("a.rs")));

            h.see::<Dialog>(&question_area).unwrap().title.clone()
        };
        assert_eq!(dialog_title(h), t(UiText::FileChangedOnDisk));
        fs::remove_file(h.path("a.rs")).unwrap();
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.text("a.rs"), h.questions()), ("xalpha\n".into(), 1));
        assert_eq!(dialog_title(h), t(UiText::FileDeletedFromDisk));
    });
}

/// Файл изменился ещё раз, пока его читали: в тексте последнее содержимое, в каком бы порядке ни
/// пришли итоги.
#[test]
fn file_changed_again_while_taken_is_read_again() {
    for is_check_first in [true, false] {
        in_both_orders(FILES, |h| {
            open_edited(h);
            h.change_on_disk("a.rs", "раз\n");
            h.key("Left");
            h.key("Enter");
            let finished_reads = h.run_works();
            h.rewrite("a.rs", "два два\n");
            h.watched(&["a.rs"]);
            h.receive_all();
            let finished_checks = h.run_works();
            let (first_works, second_works) = match is_check_first {
                true => (finished_checks, finished_reads),
                false => (finished_reads, finished_checks),
            };
            h.finish(first_works);
            h.finish(second_works);
            h.settle();
            assert_eq!(
                (h.text("a.rs"), h.questions(), h.is_dirty("a.rs")),
                ("два два\n".into(), 0, false)
            );
        });
    }
}

/// Пока читалось изменение снаружи, на диск вернулась своя запись, сделанная до новых правок.
#[test]
fn own_write_returned_while_the_foreign_is_taken_is_read() {
    for is_check_first in [true, false] {
        in_both_orders(FILES, |h| {
            open_edited(h);
            h.key("Ctrl+S");
            h.settle();
            h.key("y");
            h.change_on_disk("a.rs", "чужое\n");
            assert_eq!(h.questions(), 1);
            h.key("Left");
            h.key("Enter");
            let finished_reads = h.run_works();
            h.rewrite("a.rs", "xalpha\n");
            h.watched(&["a.rs"]);
            h.receive_all();
            let finished_checks = h.run_works();
            let (first_works, second_works) = match is_check_first {
                true => (finished_checks, finished_reads),
                false => (finished_reads, finished_checks),
            };
            h.finish(first_works);
            h.finish(second_works);
            h.settle();
            let expected_text = match is_check_first {
                // Проверка закрыла вопрос раньше, чем кончилось чтение: прочитанное отброшено.
                true => "xyalpha\n",
                false => "xalpha\n",
            };
            let is_dirty = is_check_first;
            assert_eq!(
                (h.text("a.rs"), h.questions(), h.is_dirty("a.rs")),
                (expected_text.into(), 0, is_dirty)
            );
        });
    }
}

/// Во время записи правку отменили и снова нажали Ctrl+S: на диске то, что в тексте.
#[test]
fn undone_while_written_is_written_again() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        let first_writes = h.run_works();
        h.key("Ctrl+Z");
        assert!(h.is_dirty("a.rs"), "пишется не то, что в тексте");
        h.key("Ctrl+S");
        h.finish(first_writes);
        h.settle();
        assert_saved(h, "alpha\n");
    });
}

/// Ctrl+S в тексте без правок файл не трогает. Повторный Ctrl+S во время записи тоже ничего не
/// добавляет.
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
        let first_writes = h.run_works();
        h.key("Ctrl+S");
        h.finish(first_writes);
        assert_eq!(h.see::<PendingWrite>(&h.path("a.rs")), None);
        h.key("y");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.is_dirty("a.rs")),
            ("xчужое\n".into(), true)
        );
    });
}

// Закрытие.

/// Пока вопрос о закрытии вкладки был на экране, её текст записался: вопрос снят, вкладка остаётся.
#[test]
fn question_about_saved_texts_is_taken_off() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        h.key("y");
        h.key("Ctrl+S");
        h.key("Ctrl+W");
        assert!(h.popup(AreaId::Modal));
        h.settle();
        assert!(!h.popup(AreaId::Modal));
        assert_eq!(h.text("a.rs"), "xyalpha\n");
        assert_saved(h, "xyalpha\n");
        h.key("z");
        h.key("Ctrl+W");
        assert!(h.popup(AreaId::Modal), "о новых правках спрошено");
    });
}

/// Пока на экране вопрос о закрытии окна, тот же текст записала другая программа: вопрос снят, окно
/// остаётся.
#[test]
fn question_about_the_text_written_by_another_is_taken_off() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.quit();
        assert!(h.popup(AreaId::Modal));
        h.change_on_disk("a.rs", "xalpha\n");
        assert!(!h.popup(AreaId::Modal) && !h.exec.should_close());
        assert_saved(h, "xalpha\n");
    });
}

/// Файл переименован, пока о нём спрашивают: "Сохранить" пишет его под новым именем.
#[test]
fn renamed_text_under_the_question_is_saved() {
    for close_action in [CLOSE, "Ctrl+W"] {
        in_both_orders(FILES, |h| {
            open_edited(h);
            h.act(close_action);
            h.rename("a.rs", "d.rs");
            assert!(h.popup(AreaId::Modal));
            h.key("Enter");
            h.settle();
            assert_eq!(h.on_disk("d.rs"), "xalpha\n");
            assert_eq!(h.exec.should_close(), close_action == CLOSE);
            assert_eq!(h.text("d.rs") == "<закрыт>", close_action == "Ctrl+W");
        });
    }
}

/// Вопрос о двух файлах ждёт ответа и после того, как один перечитан, а другой записан. Когда
/// первый закрыт, спрашивать больше не о чем.
#[test]
fn question_stands_while_a_taken_text_is_under_it() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.change_on_disk("a.rs", "с диска\n");
        h.key("Left");
        h.key("Enter");
        let finished_reads = h.run_works();
        h.open("b.rs", false);
        h.key("y");
        h.quit();
        assert!(h.popup(AreaId::Modal));
        h.finish(finished_reads);
        h.change_on_disk("b.rs", &h.text("b.rs"));
        assert!(!h.is_dirty("a.rs") && !h.is_dirty("b.rs"));
        assert!(h.popup(AreaId::Modal));
        close_discarding(h, "a.rs");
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
        let first_writes = h.run_works();
        h.key("Ctrl+Tab");
        h.key("Ctrl+W");
        h.key("Enter");
        let second_writes = h.run_works();
        h.key("y");
        h.finish(first_writes);
        h.finish(second_writes);
        h.settle();
        let texts = ["a.rs", "b.rs", "c.rs"].map(|name| h.text(name));
        assert_eq!(texts.iter().filter(|text| *text == "<закрыт>").count(), 1);
        assert_eq!(h.text("a.rs"), "<закрыт>");
        assert!(h.text("c.rs").starts_with("xy"), "правлен после ответа");
    });
}

/// Вкладка, которую правили после ответа "Сохранить", не закрывается и после следующей записи.
#[test]
fn tab_edited_since_the_answer_stays() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+W");
        h.key("Enter");
        let first_writes = h.run_works();
        h.key("y");
        h.finish(first_writes);
        h.settle();
        h.key("Ctrl+S");
        h.settle();
        assert_saved(h, &h.text("a.rs"));
        assert!(h.text("a.rs").contains('y'));
    });
}

#[test]
fn tab_edited_since_the_write_is_asked_about() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+S");
        h.key("y");
        h.key("Ctrl+W");
        assert!(h.popup(AreaId::Modal));
        h.key("Esc");
    });
}

// Окошки.

/// Окошко другого компонента ждёт, пока открытое не закроют, и не меняет в нём выбранной кнопки.
/// Новое окошко того, чьё открыто, заменяет его, а не встаёт в очередь.
#[test]
fn window_of_another_asker_waits_for_its_turn() {
    in_both_orders(FILES, |h| {
        let focus = |h: &Harness| h.see::<Dialog>(&AreaId::Modal).unwrap().focus;
        open_edited(h);
        let question = PopupQuestion {
            title: "проба".into(),
            options: ["да", "нет"].map(QuestionOption::new).into(),
            cancel: Some(0),
            ..PopupQuestion::default()
        };
        let question = PopupRequest::Question(question);
        h.exec.send(ObserverProbeMsg::AskPopup(Box::new(question)));
        let initial_focus = focus(h);
        h.key("Right");
        let chosen_focus = focus(h);
        assert_ne!(chosen_focus, initial_focus);
        h.exec.close_requested();
        assert_eq!(h.title().as_deref(), Some("проба"));
        assert_eq!(focus(h), chosen_focus);
        h.exec.send(ObserverProbeMsg::AskOtherQuestion);
        assert_eq!(h.title().as_deref(), Some("другая проба"));
        h.key("Enter");
        assert_eq!(
            observer_log(h).popup_answers,
            [Reply::Withdrawn, accepted_answer()]
        );
        assert_eq!(h.title().as_deref(), Some(t(UiText::SaveBeforeQuit)));
        h.key("Esc");
        assert!(!h.popup(AreaId::Modal) && !h.exec.should_close());
    });
}

/// Новое окошко того же компонента заменяет его прежнее, открытое или ждущее, а прежний вопрос
/// получает ответ об отмене.
#[test]
fn window_of_the_same_asker_replaces_the_former() {
    for is_waiting in [false, true] {
        in_both_orders(FILES, |h| {
            open_edited(h);
            if is_waiting {
                h.quit();
            }
            h.exec.send(ObserverProbeMsg::AskQuestion);
            h.exec.send(ObserverProbeMsg::AskOtherQuestion);
            assert_eq!(observer_log(h).popup_answers, [Reply::Withdrawn]);
            if is_waiting {
                h.key("Esc");
            }
            assert_eq!(h.title().as_deref(), Some("другая проба"));
            h.key("Enter");
            assert_eq!(h.title(), None);
            assert_eq!(
                observer_log(h).popup_answers,
                [Reply::Withdrawn, accepted_answer()]
            );
        });
    }
}

#[test]
fn waiting_window_taken_off_is_never_shown() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.quit();
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.exec.send(ObserverProbeMsg::CancelQuestion);
        h.key("Esc");
        assert_eq!(h.title(), None);
        assert_eq!(observer_log(h).popup_answers, []);
    });
}

/// Нажатие мимо меню закрыло его и сдвинуло область: нажатие достаётся тому, что оказалось под
/// точкой после этого.
#[test]
fn press_past_the_menu_goes_to_what_is_there_after_it() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(ObserverProbeMsg::Drawer);
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.click_at(Point { x: 550.0, y: 110.0 }, Button::Left);
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(h.caret_line_column("a.rs"), (1, 0));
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
        assert!(!h.is_visible(&LINE_AREA));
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

/// Строка, открытая над экраном, возвращает фокус ему, а не тому, у кого он был раньше.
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
        assert_eq!(observer_log(h).answers, []);
        close_discarding(h, "a.rs");
        assert_eq!(observer_log(h).answers, [None]);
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
        let mut notices = h.take_notices();
        notices.sort();
        assert_eq!(
            (h.server_start_count(), notices),
            (2, vec!["open a.rs".into(), "open b.rs".into()])
        );
    });
}

/// Сервер, упавший вскоре после запуска, не запускается снова ни от набора, ни от сохранения, ни от
/// открытия файлов.
#[test]
fn server_that_panicked_at_the_start_is_not_raised() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.wait(59_000);
        h.servers_die();
        h.settle();
        let assert_stopped =
            |h: &Harness| assert_eq!((h.server_start_count(), h.servers().len()), (1, 0));
        assert_stopped(h);
        h.key("x");
        h.settle();
        h.wait(1_000);
        assert_stopped(h);
        h.key("Ctrl+S");
        h.settle();
        assert_stopped(h);
        h.open("c.rs", false);
        assert_stopped(h);
        h.point("c.rs", 0, 0);
        h.settle();
        assert_eq!(h.hint(), None);
        assert_stopped(h);
        panic_on_key(h, ComponentId::Servers);
        h.settle();
        assert_stopped(h);
    });
}

/// Выключение и включение языка тоже не запускает сервер, упавший вскоре после запуска.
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

/// Клавиша, которая не меняет ни текста, ни прокрутки, всё равно убирает подсказку и отменяет
/// вопрос о ней.
#[test]
fn any_key_takes_the_hint_and_the_question_off() {
    for is_answered in [true, false] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.point("a.rs", 0, 0);
            h.work();
            if is_answered {
                h.settle();
                assert!(h.hint().is_some());
            }
            h.key("Right");
            h.settle();
            assert_eq!(h.hint(), None);
        });
    }
}

/// Подсказка и вопрос о ней относятся к тому, что под указателем сейчас: прокрутка колесом их
/// отменяет.
#[test]
fn wheel_takes_the_question_off() {
    in_both_orders(&[("a.rs", &"alpha beta\n".repeat(60))], |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.work();
        let point = h.at(&h.text_area("a.rs"), 0, 1);
        h.wheel(point, 1.0);
        h.settle();
        assert_eq!(h.see::<Hover>(&()), None);
    });
}

// Переименование.

fn shown_name(h: &Harness) -> String {
    let shown_files = h.see::<ShownFiles>(&()).unwrap();
    let name = shown_files.active().and_then(|path| path.file_name());

    name.map_or(String::new(), |name| name.to_string_lossy().into())
}

/// Имена вкладок активной панели, начиная с показанной, в порядке, в каком их перебирает Ctrl+Tab.
fn tab_names(h: &mut Harness) -> Vec<String> {
    let mut tab_names = Vec::new();
    loop {
        let name = shown_name(h);
        if tab_names.contains(&name) {
            return tab_names;
        }
        tab_names.push(name);
        h.key("Ctrl+Tab");
    }
}

#[test]
fn renamed_file_is_the_same_text_in_the_same_tab() {
    let numbered_lines: String = (0..200).map(|number| format!("{number}\n")).collect();
    in_both_orders(
        &[("a.rs", &numbered_lines), ("b.rs", "b"), ("c.rs", "c")],
        |h| {
            for name in ["b.rs", "a.rs", "c.rs"] {
                h.open(name, false);
            }
            h.open("a.rs", false);
            h.key("x");
            let point = h.at(&h.text_area("a.rs"), 3, 3);
            h.wheel(point, 13.0);
            h.wait(30);
            let text_state = |h: &Harness, name: &str| {
                let path = h.path(name);
                let text = h.see::<Text>(&path).unwrap();
                let viewport = h.see::<Viewport>(&path).unwrap();

                (
                    text.revision(),
                    text.disk,
                    text.is_dirty,
                    viewport.top,
                    viewport.vertical_animation,
                )
            };
            let initial_state = text_state(h, "a.rs");
            assert!(initial_state.4.is_some(), "едет");
            h.rename("a.rs", "d.py");
            assert_eq!(text_state(h, "d.py"), initial_state);
            assert_eq!(h.text("a.rs"), "<закрыт>");
            assert_ne!(
                h.see::<Text>(&h.path("d.py")).unwrap().language(),
                h.see::<Text>(&h.path("b.rs")).unwrap().language(),
                "язык - по новому имени"
            );
            assert_eq!(h.focus(), h.text_area("d.py"));
            h.settle();
            assert_eq!(tab_names(h), ["d.py", "c.rs", "b.rs"]);
            h.key("Ctrl+S");
            h.settle();
            assert!(
                h.on_disk("d.py").starts_with("x0"),
                "пишется под новым именем"
            );
            assert!(!h.path("a.rs").exists());
            h.key("Ctrl+Z");
            assert!(h.text("d.py").starts_with("0\n"));
        },
    );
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
        let initial_tabs = h.tabs();
        assert!(initial_tabs.ends_with("*e.rs|!*f.rs"), "{initial_tabs}");
        h.rename("old", "new");
        h.settle();
        assert_eq!(h.tabs(), initial_tabs);
        assert_eq!(
            (h.text("new/e.rs"), h.text("new/f.rs")),
            ("e".into(), "xf".into())
        );
        assert_eq!((h.text("older.rs"), h.questions()), ("g".into(), 0));
        assert!(h.is_dirty("new/f.rs") && !h.is_dirty("new/e.rs"));
    });
}

/// Файл переименован поверх открытого без правок: остаётся переименованный текст в своей вкладке.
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
        assert_eq!(tab_names(h), ["b.rs", "c.rs"]);
    });
}

#[test]
fn renamed_tab_still_closes_after_its_write() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.key("Ctrl+W");
        h.key("Enter");
        let finished_writes = h.run_works();
        // Итог записи придёт под прежним именем, а новое имя сверит слежка.
        h.rename("a.rs", "d.rs");
        h.finish(finished_writes);
        assert_eq!(h.text("d.rs"), "xalpha\n");
        h.watched(&["a.rs", "d.rs"]);
        h.settle();
        assert_eq!(
            (h.text("d.rs"), h.on_disk("d.rs")),
            ("<закрыт>".into(), "xalpha\n".into())
        );
    });
}

/// Файл переименован, пока окно ждало записи: оно не закрывается, если записать правки под новым
/// именем не успели.
#[test]
fn window_waits_for_the_renamed_text() {
    for is_written in [false, true] {
        in_both_orders(FILES, |h| {
            open_edited(h);
            h.quit();
            h.key("Enter");
            let finished_writes = if is_written {
                h.run_works()
            } else {
                Vec::new()
            };
            h.rename("a.rs", "d.rs");
            assert!(!h.exec.should_close(), "правки ещё не на диске");
            h.finish(finished_writes);
            h.watched(&["a.rs", "d.rs"]);
            h.settle();
            assert_eq!(h.exec.should_close(), is_written);
            assert_eq!(h.on_disk("d.rs") == "xalpha\n", is_written);
        });
    }
}

#[test]
fn rename_is_survived_wherever_panes_or_texts_panic() {
    let rename: fn(&mut Harness) = |h| h.rename("a.rs", "d.rs");
    fn open_files(h: &mut Harness) {
        h.open("b.rs", false);
        h.open("a.rs", false);
        h.key("x");
        h.open("c.rs", true);
    }
    let panic_count = panic_at_every_point(
        ComponentId::Panes,
        ComponentCall::Changed,
        (open_files, rename),
        |h, panic_name| {
            h.check();
            assert_eq!(h.text("d.rs"), "xalpha\n", "{panic_name}");
            assert_eq!(h.tabs(), "b.rs *d.rs|!*c.rs", "{panic_name}");
            h.key("Ctrl+1");
            assert_eq!(tab_names(h), ["d.rs", "b.rs"], "{panic_name}");
        },
    );
    assert!(panic_count > 3, "{panic_count}");
    let panic_count = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::OnEvent,
        (open_files, rename),
        |h, panic_name| {
            h.settle();
            h.wait(0);
            h.settle();
            h.check();
            let is_renamed = h.text("d.rs") == "xalpha\n";
            assert_eq!(h.text("a.rs") == "xalpha\n", !is_renamed, "{panic_name}");
            assert_eq!(
                h.questions(),
                usize::from(!is_renamed),
                "{panic_name}: файла нет - спрошено"
            );
            // Текст пишется по тому пути, под которым открыт.
            let path = h.path(if is_renamed { "d.rs" } else { "a.rs" });
            assert_eq!(
                h.see::<Text>(&path).unwrap().snapshot.path(),
                path,
                "{panic_name}"
            );
        },
    );
    assert!(panic_count > 1, "{panic_count}");
}

// Предпросмотр.

fn peek(h: &mut Harness, name: &str) {
    h.peek(name);
}

#[test]
fn text_opened_for_the_preview_goes_with_it() {
    let leave_actions: [fn(&mut Harness); 4] = [
        |h| h.key("Esc"),
        |h| h.key("Ctrl+F"),
        |h| peek(h, "c.rs"),
        |h| {
            h.panic_at(ComponentId::Search, ComponentCall::Paint, 0);
            h.resize(700.0, 300.0);
            h.assert_panicked();
        },
    ];
    for is_read_first in [true, false] {
        for (case, leave) in leave_actions.into_iter().enumerate() {
            in_both_orders(FILES, |h| {
                h.open("a.rs", false);
                peek(h, "b.rs");
                let finished_reads = h.run_works();
                if is_read_first {
                    h.finish(finished_reads);
                    assert_eq!(h.text("b.rs"), "beta\n");
                    leave(h);
                } else {
                    leave(h);
                    h.finish(finished_reads);
                    h.work();
                    let is_opened = h.take_notices().contains(&"open b.rs".into());
                    assert!(!is_opened, "{case}: чтение не отменено");
                }
                h.settle();
                let texts = (h.text("a.rs"), h.text("b.rs"));
                assert_eq!(
                    texts,
                    ("alpha\n".into(), "<закрыт>".into()),
                    "{case} {is_read_first}"
                );
                h.key("Esc");
                assert_eq!(h.text("c.rs"), "<закрыт>");
            });
        }
    }
}

#[test]
fn text_of_the_preview_stays_when_edited_or_selected() {
    let keep_actions: [fn(&mut Harness); 3] = [
        |h| {
            h.click(&h.text_area("b.rs"), 0, 0);
            h.key("y");
            h.key("Ctrl+Z");
            h.key("Esc");
        },
        |h| h.key("Enter"),
        // Файл открыт и обычным образом, а предпросмотр закрыт после этого.
        |h| {
            h.ask_open("b.rs", false);
            peek(h, "c.rs");
            h.settle();
            h.key("Esc");
        },
    ];
    for (case, keep) in keep_actions.into_iter().enumerate() {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            peek(h, "b.rs");
            h.settle();
            let read_count = h.reads();
            keep(h);
            h.settle();
            assert!(!h.is_visible(&INPUT_LINE), "{case}");
            assert_eq!(h.text("b.rs"), "beta\n", "{case}");
            if case == 1 {
                assert_eq!(h.reads(), read_count, "открытый не перечитан");
                assert_eq!(h.focus(), h.text_area("b.rs"));
            }
        });
    }
}

/// Файл читается и для предпросмотра, и для обычного открытия: в любом порядке он остаётся
/// открытым.
#[test]
fn file_read_for_the_preview_and_asked_for_stays() {
    for is_peek_first in [true, false] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            if is_peek_first {
                peek(h, "b.rs");
                h.ask_open("b.rs", false);
            } else {
                h.ask_open("b.rs", false);
                peek(h, "b.rs");
            }
            let finished_reads = h.run_works();
            h.key("Esc");
            h.finish(finished_reads);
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

/// Окно сжалось до нуля: предпросмотр не закрыт, его текст цел.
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
            let (path, position) = (h.path(name), Some((0, 2).into()));
            let params = OpenParams {
                show: true,
                ..OpenParams::default()
            };
            h.exec.send(TextsMsg::Open {
                path,
                at: position,
                params,
            });
            h.settle();
            assert_eq!(
                (h.caret_line_column(name), h.focus()),
                ((0, 2), h.text_area(name))
            );
            h.key("Left");
        }
    });
}

// Несколько паник подряд и бесконечный цикл.

#[test]
fn edits_are_rescued_after_every_panic() {
    for panic_count in [1, 3] {
        in_both_orders(FILES, |h| {
            for name in ["c.rs", "b.rs", "a.rs"] {
                h.open(name, false);
            }
            h.key("x");
            h.key("Ctrl+Tab");
            h.key("y");
            for _ in 0..panic_count {
                panic_on_key(h, ComponentId::Hints);
            }
            assert_eq!(h.exec.should_close(), panic_count == 3);
            let rescued_texts = ["a.rs", "b.rs", "c.rs"].map(|name| h.rescued_text(name));
            assert_eq!(
                rescued_texts,
                ["a.rs", "b.rs", "c.rs"].map(|name| { h.is_dirty(name).then(|| h.text(name)) })
            );
            assert_eq!(rescued_texts.iter().flatten().count(), 2);
        });
    }
}

/// Правка сделана в том же вызове, который прервала паника: в аварийной копии то, что осталось в
/// тексте.
#[test]
fn edit_of_the_panicked_delivery_is_rescued() {
    let type_letter: fn(&mut Harness) = |h| h.key("y");
    let panic_count = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::Input,
        (open_edited, type_letter),
        |h, panic_name| {
            assert_eq!(h.rescued_text("a.rs"), Some(h.text("a.rs")), "{panic_name}");
        },
    );
    assert!(panic_count > 2, "{panic_count}");
}

/// После сброса компонент паникует снова: в аварийной копии последнее опубликованное, окно
/// закрывается.
#[test]
fn view_that_always_panics_is_the_exit_with_the_rescue() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        panic_injection::inject(Some(InjectedPanic {
            component: ComponentId::Texts,
            method: ComponentCall::ComputeView,
            call_number: 0,
            checkpoint: 0,
            times: usize::MAX,
        }));
        h.key("y");
        panic_injection::inject(None);
        assert!(h.exec.should_close());
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("xalpha\n"));
    });
}

#[test]
fn rescued_is_forgotten_after_the_write() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        panic_on_key(h, ComponentId::Hints);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued_text("a.rs"), None);
    });
}

/// Проект меняют, а текст с правками ещё открыт: аварийная копия лежит под своим проектом.
#[test]
fn text_of_the_project_being_left_is_rescued() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        fs::create_dir(h.path("другой")).unwrap();
        h.exec
            .send(crate::session::msg::SessionMsg::Open(h.path("другой")));
        h.settle();
        panic_on_key(h, ComponentId::Hints);
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("xalpha\n"));
    });
}

#[test]
fn circle_of_messages_is_cut_and_the_third_is_the_exit() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        for _ in 0..2 {
            h.exec.send(ObserverProbeMsg::SendForever);
            assert!(!h.exec.should_close());
            h.key("y");
        }
        assert_eq!(h.text("a.rs"), "xyyalpha\n");
        assert!(h.rescued_text("a.rs").is_some());
        h.check();
        h.exec.send(ObserverProbeMsg::SendForever);
        assert!(h.exec.should_close());
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("xyyalpha\n"));
    });
}

#[test]
fn circle_on_the_end_of_the_write_leaves_no_write_behind() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.rewrite("a.rs", "чужое\n");
        h.exec.send(ObserverProbeMsg::SendForeverOnWritten);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.see::<PendingWrite>(&h.path("a.rs")), None);
    });
}

/// Бесконечный цикл прерван на любом шаге закрытия текста, в том числе на `changed`: о закрытии всё
/// равно узнают все компоненты.
#[test]
fn circle_cut_on_the_closing_tells_everyone() {
    let mut closed_count = 0;
    for steps_left in MAX_STEPS - 3..MAX_STEPS {
        let mut h = Harness::new(FILES, false);
        h.open("a.rs", false);
        let path = h.path("a.rs");
        h.exec.send(ObserverProbeMsg::CloseAfter {
            left: steps_left,
            path,
        });
        h.settle();
        let is_open = h.see::<Text>(&h.path("a.rs")).is_some();
        assert_eq!(h.exec.tabs().len(), usize::from(is_open), "{steps_left}");
        closed_count += usize::from(!is_open);
        h.check();
    }
    assert_eq!(closed_count, 2, "на последнем закрыть не успели");
}

/// Запись длилась дольше, чем `Disk` помнит свои изменения: событие слежки о ней всё равно не
/// считается изменением снаружи.
#[test]
fn slow_write_is_not_a_foreign_change() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.key("Esc");
        h.key("Ctrl+S");
        let finished_writes = h.run_works();
        h.advance_and_wake(OWN_CHANGE_PERIOD);
        h.finish(finished_writes);
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.see::<ObserverLog>(&()).map(|log| log.changes), Some(0));
    });
}

fn question_title(h: &Harness, name: &str) -> Option<String> {
    h.see::<FileQuestion>(&(ComponentId::Disk, h.path(name)))
        .map(|it| it.title.clone())
}

/// Проверить файл нельзя, потому что каталог закрыт: вопрос о файле прежний, запись не удалась,
/// правки целы.
#[test]
fn unreachable_file_changes_nothing() {
    if !pepe_lib::platform::permissions_are_enforced() {
        return;
    }
    in_both_orders(FILES, |h| {
        let dir = h.path("d");
        let set_mode = |mode| pepe_lib::platform::set_mode(&dir, mode).unwrap();
        fs::create_dir(&dir).unwrap();
        h.rewrite("d/e.rs", "delta\n");
        h.open("d/e.rs", false);
        h.key("x");
        set_mode(0o000);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.questions(), h.is_dirty("d/e.rs")), (0, true));
        set_mode(0o755);
        h.change_on_disk("d/e.rs", "чужое\n");
        let initial_title = question_title(h, "d/e.rs");
        assert!(initial_title.is_some());
        set_mode(0o000);
        h.watched(&["d/e.rs"]);
        h.settle();
        assert_eq!(question_title(h, "d/e.rs"), initial_title);
        set_mode(0o755);
        // С "Позже" на выбранном месте "Записать своё" - через одну кнопку влево.
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!((h.on_disk("d/e.rs"), h.questions()), ("xdelta\n".into(), 0));
    });
}

/// Файл исчез между чтением его отметки и содержимого: он считается удалённым, а не нечитаемым.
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

/// Слежка потеряла события: все открытые файлы проверены на диске, и о каждом изменении сообщено.
#[test]
fn lost_watch_events_are_a_full_check() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        open_edited(h);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.key("Esc");
        h.rewrite("a.rs", "чужое\n");
        h.rewrite("b.rs", "чужое\n");
        h.watch_lost();
        h.settle();
        assert_eq!((h.text("b.rs"), h.questions()), ("чужое\n".into(), 1));
        // О потере узнаёт каждая подписка, и проверок бывает несколько.
        let changes = h.see::<ObserverLog>(&()).map(|log| log.changes);
        assert!(changes >= Some(1), "{changes:?}");
    });
}

/// Ждавшее окошко показано вместо отменённого, и открытое меню при этом закрывается, а не остаётся
/// поверх.
#[test]
fn waiting_window_closes_the_open_menu() {
    in_both_orders(FILES, |h| {
        open_edited(h);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.close("a.rs");
        // Окошко не пропускает нажатия к тексту под ним, поэтому меню действий открыто сообщением.
        h.exec.send(PopupMsg::Menu {
            cause: OpenCause {
                action: Action::Menu,
                spot: HitSpot::Keyboard,
            },
            area: text_area(h.path("a.rs")),
            anchor: Anchor::Point(Point { x: 100.0, y: 60.0 }),
            actions: vec![KeyAction::EditUndo],
            enabled: Vec::new(),
            labels: Vec::new(),
        });
        assert!(h.popup(AreaId::Menu), "меню открыто и над окошком");
        h.exec.send(ObserverProbeMsg::CancelQuestion);
        assert!(h.title().is_some(), "вопрос о правках показан");
        assert!(!h.popup(AreaId::Menu));
    });
}

/// Нажатие мимо меню закрыло его и сдвинуло область: фокус у того, что оказалось под точкой после
/// этого.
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
