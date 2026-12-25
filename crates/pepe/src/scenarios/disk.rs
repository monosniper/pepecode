//! Диск и закрытие: файлы в других кодировках, запись настроек, стенограммы чатов, копии файлов для
//! проверок, вопросы о правках при смене проекта и сохранность набранного при панике.

use std::fs;

use pepe_core::FileEncoding;
use pepe_lib::{config::settings, files::disk::save::is_temporary};

use super::{
    harness::{Harness, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg},
    rules::cp1251,
};
use crate::{
    disk::msg::{DiskMsg, DiskReply, Overwrite, SettingsWrite},
    exec::{Reply, view::AreaId, work::WorkQueue},
    status::view::STATUS_AREA,
    texts::view::Text,
};

const RUSSIAN: &str = "Привет, мир: это проверка кодировки текста\n";

fn windows_1251() -> FileEncoding {
    FileEncoding::named("windows-1251").unwrap()
}

fn encoding(h: &Harness, name: &str) -> FileEncoding {
    h.see::<Text>(&h.path(name)).unwrap().snapshot.encoding()
}

/// Открывает меню кодировки, выбирает в нём пункт `item` (0 - перечитать, 1 - сохранить) и
/// переходит в списке от отмеченной кодировки к нужной.
fn choose_encoding(
    h: &mut Harness,
    item: usize,
    (marked_encoding, target_encoding): (FileEncoding, FileEncoding),
) {
    h.click_label(&STATUS_AREA, &marked_encoding.name());
    h.settle();
    for _ in 0..item {
        h.key("Down");
    }
    h.key("Enter");
    h.settle();
    let encodings: Vec<FileEncoding> = match item {
        0 => FileEncoding::readable().collect(),
        _ => FileEncoding::writable().collect(),
    };
    let marked_item = match item {
        0 => marked_encoding.without_bom(),
        _ => marked_encoding,
    };
    let position_of = |encoding| encodings.iter().position(|it| *it == encoding).unwrap();
    let (marked_row, target_row) = (position_of(marked_item), position_of(target_encoding));
    for _ in marked_row..target_row {
        h.key("Down");
    }
    for _ in target_row..marked_row {
        h.key("Up");
    }
    h.key("Enter");
    h.settle();
}

/// Набран символ, которого нет в кодировке файла: запись не трогает файл и открывает окошко, а
/// кнопка "Сохранить в UTF-8" записывает его в UTF-8.
#[test]
fn sign_outside_the_encoding_asks_and_utf8_saves_it() {
    in_both_orders(&[], |h| {
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        h.open("a.rs", false);
        assert_eq!(encoding(h, "a.rs"), windows_1251());
        h.key("✓");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(fs::read(h.path("a.rs")).unwrap(), cp1251(RUSSIAN));
        assert!(h.is_dirty("a.rs"));
        let title = h.title();
        assert_eq!(title.as_deref(), Some("Знака \"✓\" нет в windows-1251"));
        let notice_text = h
            .notice()
            .map(|(text, _)| text.to_owned())
            .unwrap_or_default();
        assert!(notice_text.contains("✓"), "{notice_text}");
        h.key("Enter");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), format!("✓{RUSSIAN}"));
        assert_eq!(
            (h.is_dirty("a.rs"), encoding(h, "a.rs")),
            (false, FileEncoding::UTF8)
        );
    });
}

/// После отмены в окошке о символе файл и правка остаются прежними, а Ctrl+S спрашивает снова.
#[test]
fn sign_outside_the_encoding_cancelled_keeps_the_edit() {
    in_both_orders(&[], |h| {
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        h.open("a.rs", false);
        h.key("✓");
        h.key("Ctrl+S");
        h.settle();
        h.key("Esc");
        h.settle();
        assert!(!h.popup(AreaId::Modal));
        assert_eq!(fs::read(h.path("a.rs")).unwrap(), cp1251(RUSSIAN));
        assert_eq!(
            (h.is_dirty("a.rs"), encoding(h, "a.rs")),
            (true, windows_1251())
        );
        h.key("Ctrl+S");
        h.settle();
        assert!(h.popup(AreaId::Modal));
    });
}

/// При закрытии окна выбрано "Сохранить", но символа нет в кодировке: окно остаётся, правки целы.
#[test]
fn sign_outside_the_encoding_keeps_the_window() {
    in_both_orders(&[], |h| {
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        h.open("a.rs", false);
        h.key("✓");
        h.quit();
        h.key("Enter");
        h.settle();
        assert!(!h.exec.should_close());
        assert!(h.is_dirty("a.rs"));
        assert_eq!(fs::read(h.path("a.rs")).unwrap(), cp1251(RUSSIAN));
    });
}

/// Файл переписан в windows-1251, а в тексте есть правки. "Перечитать в" спрашивает о правках и
/// после согласия показывает файл в выбранной кодировке. Если байты не читаются как UTF-8, отказ
/// виден в строке статуса, а текст остаётся прежним.
#[test]
fn reread_asks_about_edits_and_takes_the_file_in_the_selected_encoding() {
    in_both_orders(&[("a.rs", "x")], |h| {
        h.open("a.rs", false);
        h.key("y");
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        choose_encoding(h, 0, (FileEncoding::UTF8, windows_1251()));
        assert_eq!(h.title().as_deref(), Some("Перечитать в windows-1251?"));
        h.key("Enter");
        h.settle();
        let text_state = |h: &Harness| (h.text("a.rs"), encoding(h, "a.rs"), h.is_dirty("a.rs"));
        assert_eq!(text_state(h), (RUSSIAN.into(), windows_1251(), false));
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), RUSSIAN, "история правок - с перечитанного");
        choose_encoding(h, 0, (windows_1251(), FileEncoding::UTF8));
        let notice_text = h
            .notice()
            .map(|(text, _)| text.to_owned())
            .unwrap_or_default();
        assert!(
            notice_text.ends_with("не читается в UTF-8"),
            "{notice_text}"
        );
        assert_eq!(text_state(h), (RUSSIAN.into(), windows_1251(), false));
    });
}

/// Отмена вопроса о перечитывании: правки остаются, и файл не читается.
#[test]
fn reread_cancelled_keeps_the_edits() {
    in_both_orders(&[("a.rs", "x")], |h| {
        h.open("a.rs", false);
        h.key("y");
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        let read_count = h.reads();
        choose_encoding(h, 0, (FileEncoding::UTF8, windows_1251()));
        h.key("Esc");
        h.settle();
        assert_eq!((h.text("a.rs"), h.is_dirty("a.rs")), ("yx".into(), true));
        assert_eq!(h.reads(), read_count);
    });
}

/// Набранное, пока файл читается в выбранной кодировке, прочитанным не затирается.
#[test]
fn edit_during_the_reread_is_preserved() {
    for is_typed_first in [true, false] {
        in_both_orders(&[("a.rs", "x")], |h| {
            h.open("a.rs", false);
            fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
            h.click_label(&STATUS_AREA, "UTF-8");
            h.settle();
            h.key("Enter");
            h.settle();
            let encodings: Vec<FileEncoding> = FileEncoding::readable().collect();
            let target_row = encodings
                .iter()
                .position(|it| *it == windows_1251())
                .unwrap();
            let utf8_row = encodings
                .iter()
                .position(|it| *it == FileEncoding::UTF8)
                .unwrap();
            for _ in utf8_row..target_row {
                h.key("Down");
            }
            for _ in target_row..utf8_row {
                h.key("Up");
            }
            h.key("Enter");
            let finished_works = h.run_works();
            if is_typed_first {
                h.key("z");
                h.finish(finished_works);
            } else {
                h.finish(finished_works);
                h.key("z");
            }
            h.settle();
            let text = h.text("a.rs");
            assert!(text.starts_with('z'), "{text}");
            if is_typed_first {
                assert_eq!(text, "zx");
            }
        });
    }
}

/// "Сохранить в кодировке" записывает файл в выбранной, и правок не остаётся.
#[test]
fn save_in_writes_the_selected_encoding() {
    in_both_orders(&[("a.rs", RUSSIAN)], |h| {
        h.open("a.rs", false);
        choose_encoding(h, 1, (FileEncoding::UTF8, windows_1251()));
        assert_eq!(fs::read(h.path("a.rs")).unwrap(), cp1251(RUSSIAN));
        assert_eq!(
            (h.is_dirty("a.rs"), encoding(h, "a.rs")),
            (false, windows_1251())
        );
        assert_eq!(h.text("a.rs"), RUSSIAN);
    });
}

/// Значения настроек пишет та же очередь, что и тексты; пока она пишет, показан значок работы, а в
/// ответе приходит новый текст файла.
#[test]
fn settings_are_written_by_the_queue_of_the_texts() {
    in_both_orders(&[("settings.conf", "")], |h| {
        h.open("settings.conf", false);
        h.key("#");
        h.key("Ctrl+S");
        h.settle();
        let file = h.path("settings.conf");
        let values = vec![("theme".to_owned(), Some("forest".to_owned()))];
        h.exec.send(ObserverProbeMsg::StoreSettings(SettingsWrite {
            file,
            values,
        }));
        let works = h.exec.take_works();
        let queues: Vec<WorkQueue> = works.iter().map(|it| it.queue()).collect();
        assert_eq!(queues, [WorkQueue::Writes]);
        assert!(
            h.indicator().contains("SavingSettings"),
            "{}",
            h.indicator()
        );
        let finished_works: Vec<_> = works.into_iter().map(|it| it.run(&*h.system)).collect();
        h.finish(finished_works);
        h.settle();
        let settings_text = h.on_disk("settings.conf");
        assert!(
            settings_text.starts_with('#'),
            "запись вкладки цела: {settings_text}"
        );
        assert_eq!(settings::parse(&settings_text).0.theme_name, "forest");
        let replies = h.see::<ObserverLog>(&()).unwrap().write_answers.clone();
        assert_eq!(
            replies,
            [Reply::Answered(DiskReply::Settings(Ok(settings_text)))]
        );
    });
}

/// Об отказе записи настроек узнаёт тот, кто её просил.
#[test]
fn settings_refused_are_reported() {
    in_both_orders(&[], |h| {
        h.no_writes(true);
        let (file, values) = (h.path("settings.conf"), vec![("theme".into(), None)]);
        h.exec.send(ObserverProbeMsg::StoreSettings(SettingsWrite {
            file,
            values,
        }));
        h.settle();
        let replies = h.see::<ObserverLog>(&()).unwrap().write_answers.clone();
        assert!(
            matches!(replies[..], [Reply::Answered(DiskReply::Settings(Err(_)))]),
            "{replies:?}"
        );
    });
}

/// Пока чат идёт, изменения его стенограммы на диске не замечаются; когда он кончился - замечаются.
#[test]
fn transcript_of_a_live_chat_is_not_checked() {
    in_both_orders(&[("chat.md", "раз\n")], |h| {
        h.open("chat.md", false);
        let path = h.path("chat.md");
        h.exec.send(DiskMsg::ChatTranscript {
            path: path.clone(),
            live: true,
        });
        h.change_on_disk("chat.md", "два\n");
        h.return_to_window();
        h.settle();
        assert_eq!((h.text("chat.md"), h.questions()), ("раз\n".into(), 0));
        h.exec.send(DiskMsg::ChatTranscript { path, live: false });
        h.change_on_disk("chat.md", "три\n");
        assert_eq!(h.text("chat.md"), "три\n");
    });
}

/// Копии файлов для проверок и временные файлы записи не считаются изменениями снаружи, и о них не
/// сообщается.
#[test]
fn copies_of_the_checks_are_not_changes() {
    in_both_orders(&[("a.rs", "")], |h| {
        h.open("a.rs", false);
        let change_count = |h: &Harness| h.see::<ObserverLog>(&()).map_or(0, |it| it.changes);
        let copy_name = format!("{}a.rs", pepe_lib::diag::COPY_PREFIX);
        fs::write(h.path(&copy_name), "копия").unwrap();
        assert!(!is_temporary(copy_name.as_ref()));
        h.watched(&[copy_name.as_str(), ".a.rs.1.2.pepe-save"]);
        h.settle();
        assert_eq!(change_count(h), 0);
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(change_count(h), 1);
    });
}

fn switch_answers(h: &Harness) -> Vec<Reply<bool>> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |it| it.project_switch_answers.clone())
}

/// Без правок проект меняется сразу.
#[test]
fn project_changes_at_once_without_edits() {
    in_both_orders(&[("a.rs", "")], |h| {
        h.open("a.rs", false);
        h.exec.send(ObserverProbeMsg::AskCanSwitchProject);
        h.settle();
        assert_eq!(
            (switch_answers(h), h.popup(AreaId::Modal)),
            (vec![Reply::Answered(true)], false)
        );
    });
}

/// При правках задаётся вопрос: "Сохранить" меняет проект после записи, отмена не меняет, "Не
/// сохранять" меняет сразу.
#[test]
fn project_change_with_edits_asks() {
    for (answer_keys, is_saved, is_project_changed) in [
        (&["Enter"][..], true, true),
        (&["Esc"][..], false, false),
        (&["Left", "Left", "Enter"][..], false, true),
    ] {
        in_both_orders(&[("a.rs", "")], |h| {
            h.open("a.rs", false);
            h.key("x");
            h.exec.send(ObserverProbeMsg::AskCanSwitchProject);
            h.settle();
            assert!(h.popup(AreaId::Modal) && switch_answers(h).is_empty());
            for key in answer_keys {
                h.key(key);
            }
            h.settle();
            assert_eq!(
                switch_answers(h),
                [Reply::Answered(is_project_changed)],
                "{answer_keys:?}"
            );
            assert_eq!(
                (h.is_dirty("a.rs"), h.on_disk("a.rs")),
                (!is_saved, if is_saved { "x" } else { "" }.into())
            );
        });
    }
}

/// Выбрано "Сохранить", но запись отказала: проект не меняется, правки целы.
#[test]
fn project_stays_when_the_write_fails() {
    in_both_orders(&[("a.rs", "")], |h| {
        h.open("a.rs", false);
        h.key("x");
        h.exec.send(ObserverProbeMsg::AskCanSwitchProject);
        h.settle();
        h.no_writes(true);
        h.key("Enter");
        h.settle();
        assert_eq!(
            (switch_answers(h), h.is_dirty("a.rs")),
            (vec![Reply::Answered(false)], true)
        );
    });
}

/// Если правки записаны, пока вопрос открыт, вопрос снимается и проект меняется.
#[test]
fn project_question_about_saved_texts_is_taken_off() {
    in_both_orders(&[("a.rs", "")], |h| {
        h.open("a.rs", false);
        h.key("x");
        h.exec.send(ObserverProbeMsg::AskCanSwitchProject);
        h.settle();
        h.exec.send(crate::texts::msg::TextsMsg::Save {
            paths: vec![h.path("a.rs")],
            overwrite: Overwrite::default(),
        });
        h.settle();
        assert_eq!(
            (switch_answers(h), h.popup(AreaId::Modal)),
            (vec![Reply::Answered(true)], false)
        );
    });
}

/// Открывает `a.rs` и набирает в нём "x".
fn type_x(h: &mut Harness) {
    h.open("a.rs", false);
    h.key("x");
}

/// Набирает "x" в файле с кодировкой windows-1251.
fn type_x_in_windows_1251(h: &mut Harness) {
    fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
    type_x(h);
}

fn press_keys(h: &mut Harness, key_names: &[&str]) {
    for key in key_names {
        h.key(key);
        h.settle();
    }
}

fn save_file(h: &mut Harness) {
    press_keys(h, &["Ctrl+S"]);
}

fn save_twice(h: &mut Harness) {
    press_keys(h, &["Ctrl+S", "y", "Ctrl+S"]);
}

fn quit_saving(h: &mut Harness) {
    h.quit();
    press_keys(h, &["Enter"]);
}

fn close_saving(h: &mut Harness) {
    press_keys(h, &["Ctrl+W", "Enter"]);
}

fn change_file(h: &mut Harness) {
    h.change_on_disk("a.rs", "с диска\n");
}

fn take_from_disk(h: &mut Harness) {
    change_file(h);
    press_keys(h, &["Enter"]);
}

fn write_own(h: &mut Harness) {
    change_file(h);
    press_keys(h, &["Left", "Enter"]);
}

fn save_deleted_again(h: &mut Harness) {
    fs::remove_file(h.path("a.rs")).unwrap();
    h.watched(&["a.rs"]);
    h.settle();
    press_keys(h, &["Left", "Enter"]);
}

fn lose_watch_events(h: &mut Harness) {
    fs::write(h.path("a.rs"), "тихо\n").unwrap();
    h.watch_lost();
    h.settle();
}

fn save_as_utf8(h: &mut Harness) {
    press_keys(h, &["Ctrl+S", "Enter"]);
}

fn switch_project_saving(h: &mut Harness) {
    h.exec.send(ObserverProbeMsg::AskCanSwitchProject);
    h.settle();
    press_keys(h, &["Enter"]);
}

/// Способы записать или закрыть набранное; последнее поле - просит ли пользователь отбросить
/// набранное.
const TYPING_PATHS: &[(&str, super::panics::PanicCase, bool)] = &[
    ("запись", (type_x, save_file), false),
    ("запись дважды", (type_x, save_twice), false),
    ("выход с записью", (type_x, quit_saving), false),
    ("закрытие вкладки с записью", (type_x, close_saving), false),
    ("перемена на диске", (type_x, change_file), false),
    ("взять с диска", (type_x, take_from_disk), true),
    ("записать мой", (type_x, write_own), false),
    (
        "удалён, сохранить снова",
        (type_x, save_deleted_again),
        false,
    ),
    ("потеря событий", (type_x, lose_watch_events), false),
    (
        "знака нет в кодировке",
        (type_x_in_windows_1251, save_as_utf8),
        false,
    ),
    (
        "смена проекта с записью",
        (type_x, switch_project_saving),
        false,
    ),
];

/// Набранное не пропало: оно есть на диске или в несохранённом тексте. Если окно закрыто, оно
/// должно быть на диске.
fn assert_typing_saved(h: &mut Harness, case_name: &str, discards_typing: bool) {
    h.settle();
    h.wait(20_000);
    let is_on_disk = fs::read(h.path("a.rs")).unwrap_or_default().contains(&b'x');
    let is_in_text = h.text("a.rs").contains('x') && h.is_dirty("a.rs");
    if h.exec.should_close() {
        assert!(
            is_on_disk,
            "{case_name}: окно закрыто, набранного на диске нет"
        );
        return;
    }
    assert!(
        discards_typing || is_on_disk || is_in_text,
        "{case_name}: набранное пропало"
    );
    if !h.path("a.rs").exists() {
        fs::write(h.path("a.rs"), "alpha\n").unwrap();
        h.watched(&["a.rs"]);
        h.settle();
    }
    super::panics::check_editor_works(h, case_name);
}

/// Проверяет, что набранное переживает панику `component` в каждой точке каждого вызова на каждом
/// из `TYPING_PATHS`.
fn check_typing_survives_panic(component: crate::exec::ComponentId) {
    use crate::exec::ComponentCall;
    for (path_name, panic_case, discards_typing) in TYPING_PATHS {
        let mut path_count = 0;
        for call in [
            ComponentCall::Handle,
            ComponentCall::OnEvent,
            ComponentCall::Changed,
            ComponentCall::Input,
        ] {
            let check = |h: &mut Harness, case_name: &str| {
                assert_typing_saved(h, &format!("{path_name}: {case_name}"), *discards_typing)
            };
            let panic_count =
                super::panics::panic_at_every_point(component, call, *panic_case, check);
            println!("{path_name} {component:?}.{call:?}: {panic_count}");
            path_count += panic_count;
        }
        assert!(path_count > 0, "{path_name}: ни одной паники {component:?}");
    }
}

#[test]
fn typing_survives_a_panic_of_the_disk() {
    check_typing_survives_panic(crate::exec::ComponentId::Disk);
}

#[test]
fn typing_survives_a_panic_of_the_texts() {
    check_typing_survives_panic(crate::exec::ComponentId::Texts);
}

#[test]
fn typing_survives_a_panic_of_unsaved_changes() {
    check_typing_survives_panic(crate::exec::ComponentId::UnsavedChanges);
}

/// Если поток записи настроек запаниковал, просивший получает отказ.
#[test]
fn settings_write_panicked_is_a_refusal() {
    in_both_orders(&[], |h| {
        let (file, values) = (h.path("упадёт.conf"), vec![("theme".into(), None)]);
        h.exec.send(ObserverProbeMsg::StoreSettings(SettingsWrite {
            file,
            values,
        }));
        h.settle();
        let replies = h.see::<ObserverLog>(&()).unwrap().write_answers.clone();
        assert!(
            matches!(replies[..], [Reply::Answered(DiskReply::Settings(Err(_)))]),
            "{replies:?}"
        );
    });
}

/// Файл перечитан в той же кодировке, а на диске то же самое: история правок цела.
#[test]
fn reread_of_the_same_keeps_the_undo() {
    in_both_orders(&[("a.rs", "alpha\n")], |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        choose_encoding(h, 0, (FileEncoding::UTF8, FileEncoding::UTF8));
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), "alpha\n");
    });
}

/// После сброса `Disk` помнит, какие стенограммы принадлежат идущим чатам.
#[test]
fn transcript_stays_live_after_the_reset_of_the_disk() {
    in_both_orders(&[("chat.md", "раз\n")], |h| {
        h.open("chat.md", false);
        let path = h.path("chat.md");
        h.exec.send(DiskMsg::ChatTranscript { path, live: true });
        h.panic_at(
            crate::exec::ComponentId::Disk,
            crate::exec::ComponentCall::Handle,
            0,
        );
        let other_path = h.path("другой.md");
        h.exec.send(DiskMsg::ChatTranscript {
            path: other_path,
            live: true,
        });
        h.assert_panicked();
        h.wait(1000);
        h.change_on_disk("chat.md", "два\n");
        assert_eq!(h.text("chat.md"), "раз\n");
    });
}

/// Форматтер меняет файл сразу после записи: остальные узнают об этом, хотя запись была только что.
/// Своя запись чужой не считается.
#[test]
fn foreign_change_right_after_our_write_is_told_to_the_rest() {
    in_both_orders(&[("a.rs", "alpha\n")], |h| {
        h.open("a.rs", false);
        let changes = |h: &Harness| h.see::<ObserverLog>(&()).map_or(0, |log| log.changes);
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        h.watched(&["a.rs"]);
        h.settle();
        let after_own_write = changes(h);
        h.change_on_disk("a.rs", "отформатировано\n");
        assert_eq!(h.text("a.rs"), "отформатировано\n");
        assert_eq!((after_own_write, changes(h)), (0, 1));
    });
}

/// Стенограмму изменили, пока чат шёл: когда он кончился, вкладка сверяется с диском.
#[test]
fn transcript_is_checked_when_the_chat_ends() {
    in_both_orders(&[("chat.md", "раз\n")], |h| {
        h.open("chat.md", false);
        let transcript = |h: &Harness, live| DiskMsg::ChatTranscript {
            path: h.path("chat.md"),
            live,
        };
        h.exec.send(transcript(h, true));
        h.change_on_disk("chat.md", "раз\nдва\n");
        assert_eq!(h.text("chat.md"), "раз\n");
        h.exec.send(transcript(h, false));
        h.settle();
        assert_eq!(h.text("chat.md"), "раз\nдва\n");
    });
}
