//! Безымянные вкладки и "Сохранить как": запись в файл из системного окна, вопросы о несохранённом,
//! возврат после сбоя.

use std::path::PathBuf;

use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, Wording},
};

use super::harness::{Harness, in_both_orders, window};
use crate::{
    config::view::Language,
    exec::{
        ComponentId,
        view::{AreaId, AreaKey, Project},
    },
    popup::view::Dialog,
    session::view::SAVE_INTERVAL,
    status::view::STATUS_AREA,
    status::view::StandingNotice,
    texts::view::{Caret, Text},
    unsaved_changes::msg::UnsavedChangesMsg,
};

const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n")];
const FIRST: &str = "/.pepe-untitled/1";
const SECOND: &str = "/.pepe-untitled/2";

/// Окно с безымянной вкладкой, в которой набран `text`.
fn type_untitled(h: &mut Harness, text: &str) {
    h.key("Ctrl+N");
    h.type_in(text);
}

fn dialog_words(h: &Harness) -> (String, String, Vec<String>) {
    let dialog = h.see::<Dialog>(&AreaId::Modal).expect("вопрос открыт");
    let labels = dialog.buttons.iter().map(|(label, _)| label.clone());

    (dialog.title.clone(), dialog.text.clone(), labels.collect())
}

fn status_words(h: &Harness) -> Vec<String> {
    let rows = h.rows(&STATUS_AREA);

    rows.into_iter().map(|(_, text)| text).collect()
}

/// Окно того же проекта после внезапного конца прежнего.
fn restart(h: &mut Harness, is_order_reversed: bool) -> Harness {
    let root = h.see::<Project>(&()).unwrap().clone();
    h.end_suddenly();
    let mut next = Harness::with_project(root, window(800.0, 400.0), is_order_reversed);
    next.begin();

    next
}

#[test]
fn new_tab_has_a_number_and_no_file() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("Ctrl+N");
        h.key("Ctrl+N");
        assert_eq!(h.tabs(), "!a.rs 1 *2|");
        assert!(!h.is_dirty(SECOND), "пустая");
        h.type_in("текст");
        assert!(h.is_dirty(SECOND));
        let words = status_words(h);
        assert!(words.contains(&"Без имени 2".into()), "{words:?}");
        assert!(words.iter().any(|it| it.contains("Текст")), "{words:?}");
        h.key("Ctrl+Z");
        assert!(!h.is_dirty(SECOND), "снова пустая");
        h.close(FIRST);
        h.settle();
        h.key("Ctrl+N");
        assert_eq!(h.tabs(), "!a.rs 2 *1|", "номер закрытой свободен");
        assert_eq!(h.reads(), 1, "с диска прочитан только файл");
    });
}

/// "Новый файл" из меню "+" панели файлов открывает безымянную вкладку, как Ctrl+N, а окно
/// сохранения открывается в директории, выбранной в дереве. У Ctrl+N это директория проекта.
#[test]
fn new_file_from_the_tree_is_saved_from_the_chosen_folder() {
    let files = &[("a.rs", "alpha\n"), ("src/b.rs", "beta\n")];
    in_both_orders(files, |h| {
        h.choose("src");
        h.add_from_files_panel(UiText::NewFile);
        assert_eq!(h.tabs(), "!*1|");
        assert_eq!(h.focus(), h.text_area(FIRST));
        h.type_in("первый");
        h.answer_save_dialog(Ok(None));
        h.key("Ctrl+S");
        h.settle();
        type_untitled(h, "второй");
        h.answer_save_dialog(Ok(None));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(
            h.save_dialogs(),
            [
                (Some(h.path("src")), "первый.txt".into()),
                (Some(h.path("")), "второй.txt".into())
            ]
        );
    });
}

/// Ctrl+S спрашивает место у системы: директория проекта, имя - из первой строки. Вкладка становится
/// файлом, а курсор и история правок остаются.
#[test]
fn untitled_becomes_the_chosen_file() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "# Отзыв сессий");
        h.key("Enter");
        h.type_in("fn");
        h.answer_save_dialog(Ok(Some(h.path("notes.rs"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(
            h.save_dialogs(),
            [(Some(h.path("")), "Отзыв сессий.txt".into())]
        );
        assert_eq!(h.on_disk("notes.rs"), "# Отзыв сессий\nfn");
        assert_eq!(h.tabs(), "!*notes.rs|");
        assert!(!h.is_dirty("notes.rs"));
        assert_eq!(h.notice(), Some(("Сохранено · notes.rs", Tone::Done)));
        let path = h.path("notes.rs");
        assert_eq!(
            h.see::<Text>(&path).unwrap().language(),
            Some(Language::Rust)
        );
        assert!(h.servers().contains(&Language::Rust), "сервер языка");
        assert_eq!(h.see::<Caret>(&path).unwrap().position.line, 1);
        assert!(h.tree().iter().any(|row| row.contains("notes.rs")));
        h.key("Ctrl+Z");
        assert_eq!(h.text("notes.rs"), "# Отзыв сессий\n");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("notes.rs"), "# Отзыв сессий\n");
        assert_eq!(h.save_dialogs().len(), 1, "у файла место уже есть");
    });
}

#[test]
fn refused_dialog_changes_nothing() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "текст");
        h.answer_save_dialog(Ok(None));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.text(FIRST), h.is_dirty(FIRST)), ("текст".into(), true));
        assert_eq!(h.notice(), None);
    });
}

#[test]
fn reason_of_the_system_is_told_and_the_text_stays() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "текст");
        h.answer_save_dialog(Err("нужна служба окон: нет ответа"));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.text(FIRST), h.is_dirty(FIRST)), ("текст".into(), true));
        let (message, tone) = h.notice().expect("сообщение");
        let reason = Wording::from(UiText::NoSaveDialog)
            .because(Phrase::NeedsService("служба окон".into()))
            .to_string();
        assert_eq!(message, reason);
        assert_eq!(tone, Tone::Error);
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("c.txt"), "текст", "второй раз удалось");
    });
}

/// Копия под новым именем: прежний файл остаётся каким был на диске, вкладка переходит на новый.
#[test]
fn file_saved_as_another_leaves_the_former_on_disk() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.type_in("x");
        h.answer_save_dialog(Ok(Some(h.path("копия.rs"))));
        h.key("Ctrl+Shift+S");
        h.settle();
        assert_eq!(h.save_dialogs(), [(Some(h.path("")), "a.rs".into())]);
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
        assert_eq!(h.on_disk("копия.rs"), "xalpha\n");
        assert_eq!(h.tabs(), "!*копия.rs|");
        assert!(!h.is_dirty("копия.rs"));
        h.type_in("y");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("копия.rs"), "xyalpha\n");
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
    });
}

/// Выбрали файл, открытый в другой вкладке: без правок она уступает место, а с правками запись
/// отказывает.
#[test]
fn open_file_is_replaced_only_without_edits() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        type_untitled(h, "новый");
        h.answer_save_dialog(Ok(Some(h.path("a.rs"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.tabs(), "!*a.rs|");
        assert_eq!(
            (h.text("a.rs"), h.on_disk("a.rs")),
            ("новый".into(), "новый".into())
        );
        assert_eq!(h.questions(), 0);
        h.type_in("!");
        type_untitled(h, "другой");
        h.answer_save_dialog(Ok(Some(h.path("a.rs"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "новый");
        assert_eq!(
            (h.text("a.rs"), h.text(FIRST)),
            ("новый!".into(), "другой".into())
        );
        let (message, _) = h.notice().expect("сообщение");
        assert!(message.contains("несохранёнными правками"), "{message}");
    });
}

/// Файл не записался: текст остаётся безымянным.
#[test]
fn failed_write_keeps_the_text_untitled() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "текст");
        h.no_writes(true);
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!((h.text(FIRST), h.is_dirty(FIRST)), ("текст".into(), true));
        assert!(h.notice().is_some_and(|(_, tone)| tone == Tone::Error));
        h.no_writes(false);
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("c.txt"), "текст");
    });
}

/// Одну вкладку просили сохранить, другую закрыть без записи: отказ сохранить первую оставляет обе.
#[test]
fn refused_dialog_keeps_the_tabs_closed_without_saving() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.type_in("x");
        type_untitled(h, "текст");
        let close = |h: &mut Harness| {
            let paths = vec![h.path("a.rs"), FIRST.into()];
            h.exec.send(UnsavedChangesMsg::Close(paths));
            h.settle();
            // Флажок файла - первый.
            h.key("Shift+Tab");
            h.key("Shift+Tab");
            h.key("Shift+Tab");
            h.key("Space");
            let dialog = h.see::<Dialog>(&AreaId::Modal).unwrap();
            let checks: Vec<bool> = dialog.checks.iter().map(|it| it.2).collect();
            assert_eq!(checks, [false, true]);
            h.click_label(&MODAL, &dialog.buttons[2].0.clone());
            h.settle();
        };
        h.answer_save_dialog(Ok(None));
        close(h);
        assert_eq!(
            (h.text("a.rs"), h.text(FIRST)),
            ("xalpha\n".into(), "текст".into())
        );
        assert!(h.is_dirty("a.rs"));
        // Когда записано всё, о чём просили, закрываются обе.
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        close(h);
        assert_eq!(h.on_disk("c.txt"), "текст");
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
        assert_eq!(
            (h.text("a.rs"), h.text("c.txt")),
            ("<закрыт>".into(), "<закрыт>".into())
        );
    });
}

/// Номер закрытого безымянного текста достаётся новому, а его перенос строк - нет.
#[test]
fn wrapping_of_a_closed_untitled_text_is_not_inherited() {
    in_both_orders(FILES, |h| {
        h.key("Ctrl+N");
        let wraps = |h: &Harness| h.see::<Text>(&PathBuf::from(FIRST)).unwrap().wraps;
        assert_eq!(wraps(h), None);
        h.key("Alt+Z");
        assert!(wraps(h).is_some());
        h.key("Ctrl+W");
        h.settle();
        h.key("Ctrl+N");
        h.settle();
        assert_eq!(wraps(h), None);
    });
}

/// Запись под новым именем не удалась, и вкладка осталась: следующая запись её не закрывает.
#[test]
fn failed_write_forgets_the_closing() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "текст");
        h.no_writes(true);
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        h.key("Ctrl+W");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text(FIRST), "текст");
        h.no_writes(false);
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(
            (h.on_disk("c.txt"), h.text("c.txt")),
            ("текст".into(), "текст".into())
        );
    });
}

/// Набранное, пока файл пишется, остаётся несохранённой правкой нового файла.
#[test]
fn typing_during_the_write_stays_unsaved() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "раз");
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        h.key("Ctrl+S");
        let dialog_works = h.run_works();
        h.finish(dialog_works);
        let write_works = h.run_works();
        h.type_in("два");
        h.finish(write_works);
        h.settle();
        assert_eq!(h.on_disk("c.txt"), "раз");
        assert_eq!(
            (h.text("c.txt"), h.is_dirty("c.txt")),
            ("раздва".into(), true)
        );
        h.key("Ctrl+Z");
        assert!(!h.is_dirty("c.txt"));
    });
}

#[test]
fn empty_tab_closes_without_a_question() {
    in_both_orders(FILES, |h| {
        h.key("Ctrl+N");
        h.key("Ctrl+W");
        h.settle();
        assert!(!h.popup(AreaId::Modal));
        assert_eq!(h.text(FIRST), "<закрыт>");
    });
}

#[test]
fn closing_an_untitled_text_asks_where_to_save_it() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "раз");
        h.key("Enter");
        h.type_in("два");
        h.key("Ctrl+W");
        let (title, text, labels) = dialog_words(h);
        assert_eq!(title, "Сохранить \"Без имени 1\"?");
        assert_eq!(
            text,
            "Во вкладке 2 строки, файла на диске нет: без записи текст пропадёт"
        );
        assert_eq!(labels, ["Не сохранять", "Отмена", "Сохранить как…"]);
        h.key("Esc");
        assert_eq!(h.text(FIRST), "раз\nдва");
        // Отказ в окне системы оставляет вкладку.
        h.key("Ctrl+W");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text(FIRST), "раз\nдва");
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        h.key("Ctrl+W");
        h.key("Enter");
        h.settle();
        assert_eq!(h.on_disk("c.txt"), "раз\nдва");
        assert_eq!(
            (h.text(FIRST), h.text("c.txt")),
            ("<закрыт>".into(), "<закрыт>".into())
        );
    });
}

#[test]
fn unsaved_untitled_text_is_dropped_on_request() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "раз");
        h.key("Ctrl+W");
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text(FIRST), "<закрыт>");
        assert_eq!((h.save_dialogs(), h.rescue_copy_count()), (vec![], 0));
    });
}

/// Выход: файлы пишутся сразу, безымянные по очереди спрашивают место, выход - после последнего.
#[test]
fn exit_saves_files_and_asks_a_place_for_each_untitled() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.type_in("x");
        type_untitled(h, "первый");
        type_untitled(h, "второй");
        h.quit();
        let dialog = h.see::<Dialog>(&AreaId::Modal).unwrap();
        assert_eq!(dialog.title, "Сохранить изменения перед выходом?");
        let asides: Vec<&str> = dialog.check_asides.iter().map(|it| &*it.0).collect();
        assert_eq!(asides, ["1 правка", "1 строка", "1 строка"]);
        assert_eq!(dialog.checks[1].1, "нет файла · место спросит окно системы");
        assert_eq!(dialog.buttons[2].0, "Сохранить как… и выйти");
        h.answer_save_dialog(Ok(Some(h.path("1.txt"))));
        h.answer_save_dialog(Ok(Some(h.path("2.txt"))));
        h.key("Enter");
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(
            (h.on_disk("1.txt"), h.on_disk("2.txt")),
            ("первый".into(), "второй".into())
        );
    });
}

/// Выход с двумя безымянными: окно сохранения открыто одно, следующее открывается после записи
/// первого, даже если первое открыли ещё до выхода.
#[test]
fn exit_asks_a_place_for_one_untitled_at_a_time() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "первый");
        type_untitled(h, "второй");
        h.answer_save_dialog(Ok(Some(h.path("2.txt"))));
        h.answer_save_dialog(Ok(Some(h.path("1.txt"))));
        h.key("Ctrl+S");
        let open_dialog = h.run_works();
        assert_eq!(h.save_dialogs().len(), 1);
        h.quit();
        h.key("Enter");
        let exit_works = h.run_works();
        assert_eq!(
            h.save_dialogs().len(),
            1,
            "пока открыто одно окно, другого нет"
        );
        h.finish(open_dialog);
        h.finish(exit_works);
        let write_works = h.run_works();
        assert_eq!(h.on_disk("2.txt"), "второй");
        assert_eq!(h.save_dialogs().len(), 1, "следующее окно ждёт записи");
        h.finish(write_works);
        h.settle();
        let names: Vec<String> = h.save_dialogs().into_iter().map(|(_, name)| name).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("1.txt"), "первый");
    });
}

/// Отказ в окне сохранения отменяет выход: окно не ждёт записи и не говорит, что закроется.
#[test]
fn refused_dialog_drops_the_waiting_exit() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.type_in("x");
        type_untitled(h, "первый");
        h.quit();
        h.answer_save_dialog(Ok(None));
        h.key("Enter");
        h.settle();
        assert!(
            h.see::<StandingNotice>(&ComponentId::UnsavedChanges)
                .is_none()
        );
        assert_eq!(h.notice(), None);
        assert!(!h.exec.should_close());
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.text(FIRST), "первый");
    });
}

#[test]
fn refused_dialog_cancels_the_exit() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "первый");
        type_untitled(h, "второй");
        h.quit();
        h.answer_save_dialog(Ok(Some(h.path("1.txt"))));
        h.answer_save_dialog(Ok(None));
        h.key("Enter");
        h.settle();
        assert!(!h.exec.should_close());
        assert_eq!(h.on_disk("1.txt"), "первый");
        assert_eq!(h.text(SECOND), "второй");
        // Без галочки у безымянного место не спрашивают.
        h.open("a.rs", false);
        h.type_in("x");
        h.quit();
        h.key("Tab");
        h.key("Down");
        h.key("Space");
        let label = h.see::<Dialog>(&AreaId::Modal).unwrap().buttons[2]
            .0
            .clone();
        assert_eq!(label, "Сохранить 1 и выйти");
        h.key("Shift+Tab");
        h.key("Enter");
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(
            (h.on_disk("a.rs"), h.save_dialogs().len()),
            ("xalpha\n".into(), 2)
        );
    });
}

/// После внезапного конца вкладка стоит на прежнем месте, с тем же текстом, курсором и историей.
#[test]
fn untitled_text_survives_a_crash() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::new(FILES, is_order_reversed);
        h.open("a.rs", false);
        type_untitled(&mut h, "раз");
        h.key("Enter");
        h.type_in("два");
        h.key("Up");
        h.open("b.rs", true);
        h.key("Ctrl+1");
        h.advance_and_wake(SAVE_INTERVAL);
        h.settle();
        let tabs = h.tabs();
        let mut h = restart(&mut h, is_order_reversed);
        assert!(!h.popup(AreaId::Modal), "без вопроса");
        assert_eq!(h.tabs(), tabs);
        assert_eq!(
            (h.text(FIRST), h.is_dirty(FIRST)),
            ("раз\nдва".into(), true)
        );
        let caret = h.see::<Caret>(&PathBuf::from(FIRST)).unwrap().position;
        assert_eq!((caret.line, caret.column), (0, 3));
        h.key("Ctrl+Z");
        h.key("Ctrl+Z");
        h.key("Ctrl+Z");
        assert_eq!(h.text(FIRST), "");
        h.key("Ctrl+Shift+Z");
        assert_eq!(h.text(FIRST), "раз");
        h.advance_and_wake(SAVE_INTERVAL);
        h.settle();
        assert_eq!(h.rescue_copy_count(), 1, "прежняя копия заменена своей");
        h.check();
    }
}

/// Пустая вкладка возвращается пустой, а текст, который не стали сохранять, пропадает с вкладкой.
#[test]
fn exit_remembers_only_empty_untitled_tabs() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::new(FILES, is_order_reversed);
        h.key("Ctrl+N");
        type_untitled(&mut h, "черновик");
        h.quit();
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert!(h.exec.should_close());
        let mut h = restart(&mut h, is_order_reversed);
        assert_eq!(
            (h.text(FIRST), h.text(SECOND)),
            ("".into(), "<закрыт>".into())
        );
        h.check();
    }
}

/// Номер занят другим текстом: спасённый встаёт в новую вкладку.
#[test]
fn rescued_text_does_not_replace_another_one() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::new(FILES, is_order_reversed);
        type_untitled(&mut h, "прежний");
        h.advance_and_wake(SAVE_INTERVAL);
        h.settle();
        let root = h.see::<Project>(&()).unwrap().clone();
        h.end_suddenly();
        let mut next = Harness::with_project(root, window(800.0, 400.0), is_order_reversed);
        next.exec.start();
        next.key("Ctrl+N");
        next.type_in("новый");
        next.send_settings();
        next.settle();
        let mut texts = [next.text(FIRST), next.text(SECOND)];
        texts.sort();
        assert_eq!(texts, ["новый", "прежний"]);
        next.check();
    }
}

#[test]
fn closed_untitled_tab_is_not_a_place_to_go_back_to() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("Ctrl+N");
        h.open("b.rs", false);
        h.close(FIRST);
        h.settle();
        h.key("Alt+Left");
        h.settle();
        assert_eq!(h.tabs(), "!*a.rs b.rs|");
    });
}

/// Паника `Disk`, пока открыто окно системы: место можно спросить снова.
#[test]
fn place_is_asked_again_after_a_panic() {
    in_both_orders(FILES, |h| {
        type_untitled(h, "текст");
        h.key("Ctrl+S");
        h.exec.panic_component(ComponentId::Disk);
        h.settle();
        h.answer_save_dialog(Ok(Some(h.path("c.txt"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("c.txt"), "текст");
    });
}
