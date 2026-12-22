//! Диск и закрытие: кодировки, запись настроек, стенограммы, копии проверок, смена проекта.

use std::fs;

use pepe_core::FileEncoding;
use pepe_lib::{config::settings, files::disk::save::is_temporary};

use super::{
    harness::{Harness, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg},
    rules::cp1251,
};
use crate::{
    disk::msg::{DiskMsg, Overwrite, SettingsWrite},
    exec::{Reply, view::AreaId, work::WorkQueue},
    status::view::STATUS_AREA,
    texts::view::Text,
};

const RUSSIAN: &str = "Привет, мир: это проверка кодировки текста\n";

fn windows() -> FileEncoding {
    FileEncoding::named("windows-1251").unwrap()
}

fn encoding(h: &Harness, name: &str) -> FileEncoding {
    h.see::<Text>(&h.path(name)).unwrap().snapshot.encoding()
}

/// Меню кодировки, его пункт `item` (0 - перечитать, 1 - сохранить), строка `to` от отмеченной
/// `from`.
fn choose(h: &mut Harness, item: usize, (from, to): (FileEncoding, FileEncoding)) {
    h.click_label(&STATUS_AREA, &from.name());
    h.settle();
    for _ in 0..item {
        h.key("Down");
    }
    h.key("Enter");
    h.settle();
    let list: Vec<FileEncoding> = match item {
        0 => FileEncoding::readable().collect(),
        _ => FileEncoding::writable().collect(),
    };
    let now = match item {
        0 => from.without_bom(),
        _ => from,
    };
    let at = |wanted| list.iter().position(|it| *it == wanted).unwrap();
    let (from, to) = (at(now), at(to));
    for _ in from..to {
        h.key("Down");
    }
    for _ in to..from {
        h.key("Up");
    }
    h.key("Enter");
    h.settle();
}

/// Символа нет в кодировке файла: файл не тронут, окошко; "Сохранить в UTF-8" - записан в ней.
#[test]
fn sign_outside_the_encoding_asks_and_utf8_saves_it() {
    in_both_orders(&[], |h| {
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        h.open("a.rs", false);
        assert_eq!(encoding(h, "a.rs"), windows());
        h.key("✓");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(fs::read(h.path("a.rs")).unwrap(), cp1251(RUSSIAN));
        assert!(h.dirty("a.rs"));
        let title = h.title();
        assert_eq!(title.as_deref(), Some("Знака \"✓\" нет в windows-1251"));
        let said = h
            .notice()
            .map(|(text, _)| text.to_owned())
            .unwrap_or_default();
        assert!(said.contains("✓"), "{said}");
        h.key("Enter");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), format!("✓{RUSSIAN}"));
        assert_eq!(
            (h.dirty("a.rs"), encoding(h, "a.rs")),
            (false, FileEncoding::UTF8)
        );
    });
}

/// Отмена в окошке о символе: файл и правка те же, Ctrl+S спрашивает снова.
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
        assert_eq!((h.dirty("a.rs"), encoding(h, "a.rs")), (true, windows()));
        h.key("Ctrl+S");
        h.settle();
        assert!(h.popup(AreaId::Modal));
    });
}

/// Закрытие окна, "Сохранить", символа нет в кодировке: окно остаётся, правки целы.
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
        assert!(h.dirty("a.rs"));
        assert_eq!(fs::read(h.path("a.rs")).unwrap(), cp1251(RUSSIAN));
    });
}

/// Файл переписан в windows-1251, у текста правки: "перечитать в" спрашивает о правках, ответ -
/// текст файла в выбранной; байты не в UTF-8 - отказ в строке статуса, текст тот же.
#[test]
fn reread_asks_about_edits_and_takes_the_file_in_the_selected_encoding() {
    in_both_orders(&[("a.rs", "x")], |h| {
        h.open("a.rs", false);
        h.key("y");
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        choose(h, 0, (FileEncoding::UTF8, windows()));
        assert_eq!(h.title().as_deref(), Some("Перечитать в windows-1251?"));
        h.key("Enter");
        h.settle();
        let shown = |h: &Harness| (h.text("a.rs"), encoding(h, "a.rs"), h.dirty("a.rs"));
        assert_eq!(shown(h), (RUSSIAN.into(), windows(), false));
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), RUSSIAN, "история правок - с перечитанного");
        choose(h, 0, (windows(), FileEncoding::UTF8));
        let said = h
            .notice()
            .map(|(text, _)| text.to_owned())
            .unwrap_or_default();
        assert!(said.ends_with("не читается в UTF-8"), "{said}");
        assert_eq!(shown(h), (RUSSIAN.into(), windows(), false));
    });
}

/// Отмена вопроса о перечитывании: правки целы, файл не читается.
#[test]
fn reread_cancelled_keeps_the_edits() {
    in_both_orders(&[("a.rs", "x")], |h| {
        h.open("a.rs", false);
        h.key("y");
        fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
        let reads = h.reads();
        choose(h, 0, (FileEncoding::UTF8, windows()));
        h.key("Esc");
        h.settle();
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("yx".into(), true));
        assert_eq!(h.reads(), reads);
    });
}

/// Правка, пока файл читается в выбранной кодировке: прочитанное не затирает набранное.
#[test]
fn edit_during_the_reread_is_preserved() {
    for typed_first in [true, false] {
        in_both_orders(&[("a.rs", "x")], |h| {
            h.open("a.rs", false);
            fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
            h.click_label(&STATUS_AREA, "UTF-8");
            h.settle();
            h.key("Enter");
            h.settle();
            let list: Vec<FileEncoding> = FileEncoding::readable().collect();
            let to = list.iter().position(|it| *it == windows()).unwrap();
            let from = list
                .iter()
                .position(|it| *it == FileEncoding::UTF8)
                .unwrap();
            for _ in from..to {
                h.key("Down");
            }
            for _ in to..from {
                h.key("Up");
            }
            h.key("Enter");
            let read = h.run_works();
            if typed_first {
                h.key("z");
                h.finish(read);
            } else {
                h.finish(read);
                h.key("z");
            }
            h.settle();
            let text = h.text("a.rs");
            assert!(text.starts_with('z'), "{text}");
            if typed_first {
                assert_eq!(text, "zx");
            }
        });
    }
}

/// "Сохранить в кодировке": файл записан в выбранной, правок нет.
#[test]
fn save_in_writes_the_selected_encoding() {
    in_both_orders(&[("a.rs", RUSSIAN)], |h| {
        h.open("a.rs", false);
        choose(h, 1, (FileEncoding::UTF8, windows()));
        assert_eq!(fs::read(h.path("a.rs")).unwrap(), cp1251(RUSSIAN));
        assert_eq!((h.dirty("a.rs"), encoding(h, "a.rs")), (false, windows()));
        assert_eq!(h.text("a.rs"), RUSSIAN);
    });
}

/// Значения настроек пишутся очередью записи текстов: ответ - новый текст, значок работы показан.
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
        let lanes: Vec<WorkQueue> = works.iter().map(|it| it.queue()).collect();
        assert_eq!(lanes, [WorkQueue::Writes]);
        assert!(
            h.indicator().contains("SavingSettings"),
            "{}",
            h.indicator()
        );
        let done: Vec<_> = works.into_iter().map(|it| it.run(&*h.system)).collect();
        h.finish(done);
        h.settle();
        let written = h.on_disk("settings.conf");
        assert!(written.starts_with('#'), "запись вкладки цела: {written}");
        assert_eq!(settings::parse(&written).0.theme_name, "forest");
        let stored = h.see::<ObserverLog>(&()).unwrap().stored.clone();
        assert_eq!(stored, [Reply::Answered(Ok(written))]);
    });
}

/// Отказ записи настроек - ответом спросившему.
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
        let stored = h.see::<ObserverLog>(&()).unwrap().stored.clone();
        assert!(
            matches!(stored[..], [Reply::Answered(Err(_))]),
            "{stored:?}"
        );
    });
}

/// Стенограмму идущего чата на диске не проверяют; чат кончился - проверяют.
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
        h.focus_window(false);
        h.focus_window(true);
        h.settle();
        assert_eq!((h.text("chat.md"), h.questions()), ("раз\n".into(), 0));
        h.exec.send(DiskMsg::ChatTranscript { path, live: false });
        h.change_on_disk("chat.md", "три\n");
        assert_eq!(h.text("chat.md"), "три\n");
    });
}

/// Копии проверок и временные файлы записи - не изменения снаружи: о них не говорят.
#[test]
fn copies_of_the_checks_are_not_changes() {
    in_both_orders(&[("a.rs", "")], |h| {
        h.open("a.rs", false);
        let changes = |h: &Harness| h.see::<ObserverLog>(&()).map_or(0, |it| it.changes);
        let copy = format!("{}a.rs", pepe_lib::diag::COPY_PREFIX);
        fs::write(h.path(&copy), "копия").unwrap();
        assert!(!is_temporary(copy.as_ref()));
        h.watched(&[copy.as_str(), ".a.rs.1.2.pepe-save"]);
        h.settle();
        assert_eq!(changes(h), 0);
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(changes(h), 1);
    });
}

fn left(h: &Harness) -> Vec<Reply<bool>> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |it| it.project_switch_answers.clone())
}

/// Смена проекта без правок - сразу.
#[test]
fn project_changes_at_once_without_edits() {
    in_both_orders(&[("a.rs", "")], |h| {
        h.open("a.rs", false);
        h.exec.send(ObserverProbeMsg::AskCanSwitchProject);
        h.settle();
        assert_eq!(
            (left(h), h.popup(AreaId::Modal)),
            (vec![Reply::Answered(true)], false)
        );
    });
}

/// С правками - вопрос: "Сохранить" - после записи, отмена - отказ, "не сохранять" - сразу.
#[test]
fn project_change_with_edits_asks() {
    for (keys, saved, go) in [
        (&["Enter"][..], true, true),
        (&["Esc"][..], false, false),
        (&["Left", "Left", "Enter"][..], false, true),
    ] {
        in_both_orders(&[("a.rs", "")], |h| {
            h.open("a.rs", false);
            h.key("x");
            h.exec.send(ObserverProbeMsg::AskCanSwitchProject);
            h.settle();
            assert!(h.popup(AreaId::Modal) && left(h).is_empty());
            for key in keys {
                h.key(key);
            }
            h.settle();
            assert_eq!(left(h), [Reply::Answered(go)], "{keys:?}");
            assert_eq!(
                (h.dirty("a.rs"), h.on_disk("a.rs")),
                (!saved, if saved { "x" } else { "" }.into())
            );
        });
    }
}

/// "Сохранить", запись отказала: проект не меняется, правки целы.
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
            (left(h), h.dirty("a.rs")),
            (vec![Reply::Answered(false)], true)
        );
    });
}

/// Правки записаны, пока вопрос открыт: вопрос отменён, проект меняется.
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
            (left(h), h.popup(AreaId::Modal)),
            (vec![Reply::Answered(true)], false)
        );
    });
}

/// Набрано "x" в `a.rs`.
fn typed(h: &mut Harness) {
    h.open("a.rs", false);
    h.key("x");
}

/// То же в файле windows-1251.
fn typed_in_windows(h: &mut Harness) {
    fs::write(h.path("a.rs"), cp1251(RUSSIAN)).unwrap();
    typed(h);
}

fn keys(h: &mut Harness, keys: &[&str]) {
    for key in keys {
        h.key(key);
        h.settle();
    }
}

fn save(h: &mut Harness) {
    keys(h, &["Ctrl+S"]);
}

fn save_twice(h: &mut Harness) {
    keys(h, &["Ctrl+S", "y", "Ctrl+S"]);
}

fn quit_saving(h: &mut Harness) {
    h.quit();
    keys(h, &["Enter"]);
}

fn close_saving(h: &mut Harness) {
    keys(h, &["Ctrl+W", "Enter"]);
}

fn changed(h: &mut Harness) {
    h.change_on_disk("a.rs", "с диска\n");
}

fn take(h: &mut Harness) {
    changed(h);
    keys(h, &["Enter"]);
}

fn mine(h: &mut Harness) {
    changed(h);
    keys(h, &["Left", "Enter"]);
}

fn deleted_saved_again(h: &mut Harness) {
    fs::remove_file(h.path("a.rs")).unwrap();
    h.watched(&["a.rs"]);
    h.settle();
    keys(h, &["Left", "Enter"]);
}

fn lost(h: &mut Harness) {
    fs::write(h.path("a.rs"), "тихо\n").unwrap();
    h.watch_lost();
    h.settle();
}

fn utf8(h: &mut Harness) {
    keys(h, &["Ctrl+S", "Enter"]);
}

fn leave_saving(h: &mut Harness) {
    h.exec.send(ObserverProbeMsg::AskCanSwitchProject);
    h.settle();
    keys(h, &["Enter"]);
}

/// Пути закрытия и записи набранного и бросает ли путь набранное по просьбе пользователя.
const WAYS: &[(&str, super::panics::PanicCase, bool)] = &[
    ("запись", (typed, save), false),
    ("запись дважды", (typed, save_twice), false),
    ("выход с записью", (typed, quit_saving), false),
    ("закрытие вкладки с записью", (typed, close_saving), false),
    ("перемена на диске", (typed, changed), false),
    ("взять с диска", (typed, take), true),
    ("записать мой", (typed, mine), false),
    (
        "удалён, сохранить снова",
        (typed, deleted_saved_again),
        false,
    ),
    ("потеря событий", (typed, lost), false),
    ("знака нет в кодировке", (typed_in_windows, utf8), false),
    ("смена проекта с записью", (typed, leave_saving), false),
];

/// Набранное не пропало: оно на диске или в правленом тексте; окно закрыто - только на диске.
fn assert_typing_saved(h: &mut Harness, name: &str, drops: bool) {
    h.settle();
    h.wait(20_000);
    let on_disk = fs::read(h.path("a.rs")).unwrap_or_default().contains(&b'x');
    let in_text = h.text("a.rs").contains('x') && h.dirty("a.rs");
    if h.exec.should_close() {
        assert!(on_disk, "{name}: окно закрыто, набранного на диске нет");
        return;
    }
    assert!(drops || on_disk || in_text, "{name}: набранное пропало");
    if !h.path("a.rs").exists() {
        fs::write(h.path("a.rs"), "alpha\n").unwrap();
        h.watched(&["a.rs"]);
        h.settle();
    }
    super::panics::check_editor_works(h, name);
}

/// Паника `component` в каждой точке вызовов `at` на каждом пути закрытия и записи.
fn typing(component: crate::exec::ComponentId) {
    use crate::exec::ComponentCall;
    for (way, path, drops) in WAYS {
        for at in [
            ComponentCall::Handle,
            ComponentCall::OnEvent,
            ComponentCall::Changed,
            ComponentCall::Input,
        ] {
            let after = |h: &mut Harness, name: &str| {
                assert_typing_saved(h, &format!("{way}: {name}"), *drops)
            };
            let fell = super::panics::panic_at_every_point(component, at, *path, after);
            println!("{way} {component:?}.{at:?}: {fell}");
        }
    }
}

#[test]
fn typing_survives_a_panic_of_the_disk() {
    typing(crate::exec::ComponentId::Disk);
}

#[test]
fn typing_survives_a_panic_of_the_texts() {
    typing(crate::exec::ComponentId::Texts);
}

#[test]
fn typing_survives_a_panic_of_unsaved_changes() {
    typing(crate::exec::ComponentId::UnsavedChanges);
}

/// Поток записи настроек запаниковал: спросившему - отказ.
#[test]
fn settings_write_panicked_is_a_refusal() {
    in_both_orders(&[], |h| {
        let (file, values) = (h.path("упадёт.conf"), vec![("theme".into(), None)]);
        h.exec.send(ObserverProbeMsg::StoreSettings(SettingsWrite {
            file,
            values,
        }));
        h.settle();
        let stored = h.see::<ObserverLog>(&()).unwrap().stored.clone();
        assert!(
            matches!(stored[..], [Reply::Answered(Err(_))]),
            "{stored:?}"
        );
    });
}

/// Перечитать в той же кодировке, а на диске то же: история правок цела.
#[test]
fn reread_of_the_same_keeps_the_undo() {
    in_both_orders(&[("a.rs", "alpha\n")], |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        choose(h, 0, (FileEncoding::UTF8, FileEncoding::UTF8));
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), "alpha\n");
    });
}

/// Сброс `Disk` стенограммы идущих чатов помнит.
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
        let other = h.path("другой.md");
        h.exec.send(DiskMsg::ChatTranscript {
            path: other,
            live: true,
        });
        h.assert_panicked();
        h.wait(1000);
        h.change_on_disk("chat.md", "два\n");
        assert_eq!(h.text("chat.md"), "раз\n");
    });
}
