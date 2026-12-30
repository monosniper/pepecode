//! Сценарии прерванного обновления ветки: часть файлов уже новая, а ветка на прежнем коммите.

use std::{
    os::unix::process::CommandExt,
    process::Command,
    time::{Duration, Instant},
};

use pepe_lib::{infra::util::write_program, platform::kill_group};
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, Wording, shown, t},
};

use super::{
    git_remote::{Colleague, dialog, in_both_orders_with_server},
    harness::Harness,
    vcs::{git, git_command, git_output, press, refresh, write},
};
use crate::{
    exec::{
        ComponentId,
        view::{AreaId, AreaKey},
    },
    popup::view::DialogView,
};

const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

/// Файлы нового коммита; на `STOPPED_AT` запись обрывается.
const NEW: [(&str, &str); 4] = [
    ("a.txt", "новая а\n"),
    ("b.txt", "новая б\n"),
    ("c.txt", "новая ц\n"),
    ("d.txt", "новая д\n"),
];
const STOPPED_AT: &str = "c.txt";

/// Коллега отправляет коммит с файлами `NEW`, где `c.txt` и `d.txt` - новые.
fn push_new_files(colleague: &Colleague) {
    for (name, text) in NEW {
        colleague.write(name, text);
    }
    colleague.git(&["add", "-A"]);
    colleague.git(&["commit", "-q", "-m", "обновление"]);
    colleague.git(&["push", "-q", "origin", "trunk"]);
}

/// Забирает новый коммит и убивает git, когда он дошёл до файла `STOPPED_AT`.
fn interrupt_the_update(h: &mut Harness) {
    git(h, &["fetch", "-q"]);
    let (script, mark) = (h.path(".git/slow-smudge"), h.path(".git/stopped"));
    write_program(
        &script,
        &format!(
            "if [ \"$1\" = {STOPPED_AT} ]; then touch '{}'; sleep 60; fi\ncat",
            mark.display()
        ),
    );
    write(h, ".git/info/attributes", "* filter=slow\n");
    let filter = format!("filter.slow.smudge='{}' %f", script.display());
    let merge = ["-c", &filter, "merge", "--ff-only", "-q", "origin/trunk"];
    let mut command: Command = git_command(&h.path(""), &merge);
    let mut merge = command.process_group(0).spawn().unwrap();
    let started_at = Instant::now();
    while !mark.exists() {
        assert!(
            started_at.elapsed() < Duration::from_secs(20),
            "git не дошёл до файла"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    kill_group(merge.id()).unwrap();
    merge.wait().unwrap();
    std::fs::remove_file(h.path(".git/info/attributes")).unwrap();
    assert!(
        h.path(".git/index.lock").exists(),
        "убитый git оставил замок"
    );
    refresh(h);
}

fn labels(view: &DialogView) -> Vec<&str> {
    view.buttons.iter().map(|(label, _)| &**label).collect()
}

fn subject(h: &Harness) -> String {
    git_output(h, &["log", "-1", "--format=%s"])
}

#[test]
fn killed_update_is_finished_on_request() {
    in_both_orders_with_server(|h, colleague| {
        push_new_files(colleague);
        interrupt_the_update(h);
        assert_eq!(
            (&*subject(h), &*h.on_disk("a.txt")),
            ("начало", "новая а\n")
        );
        write(h, "своё.txt", "своё\n");
        press(h, "Ctrl+Alt+U");
        let view = dialog(h).expect("окошко о прерванном обновлении");
        assert_eq!(view.title, t(UiText::UnfinishedUpdateTitle));
        let start = Phrase::UnfinishedUpdate {
            branch: "trunk".into(),
            written: 2,
            total: 4,
        };
        let end = Phrase::UpdateCanBeFinished { untouched: 1 };
        assert_eq!(view.text, format!("{start} {end}"));
        assert_eq!(labels(view), [t(UiText::Dismiss), t(UiText::FinishUpdate)]);
        press(h, "Esc");
        assert_eq!(subject(h), "начало", "без согласия ничего не меняется");

        press(h, "Ctrl+Alt+U");
        press(h, "Enter");
        let branch = &"trunk";
        let done = Phrase::Updated {
            branch: shown(branch),
            count: 1,
        }
        .to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        assert_eq!(subject(h), "обновление");
        for (name, text) in NEW {
            assert_eq!(h.on_disk(name), text);
        }
        assert_eq!(
            git_output(h, &["status", "--porcelain", "-z"])
                .matches('\0')
                .count(),
            1
        );
        assert_eq!(h.on_disk("своё.txt"), "своё\n");
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.notice(), Some((t(UiText::NothingToUpdate), Tone::Plain)));
    });
}

/// Недописанный файл узнаётся по началу нового, а цель - и после того, как на сервере появилось
/// ещё одно обновление.
#[test]
fn half_written_file_and_a_former_target_are_recognised() {
    in_both_orders_with_server(|h, colleague| {
        push_new_files(colleague);
        interrupt_the_update(h);
        write(h, STOPPED_AT, "новая");
        colleague.push("a.txt", "ещё новее\n");
        git(h, &["fetch", "-q"]);
        refresh(h);
        press(h, "Ctrl+Alt+U");
        press(h, "Enter");
        assert_eq!(
            (&*subject(h), &*h.on_disk(STOPPED_AT)),
            ("обновление", "новая ц\n")
        );
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.on_disk("a.txt"), "ещё новее\n");
    });
}

/// В одном из файлов обновления своя правка: он назван, и ничего не меняется.
#[test]
fn file_of_neither_version_is_named_and_nothing_is_touched() {
    in_both_orders_with_server(|h, colleague| {
        push_new_files(colleague);
        interrupt_the_update(h);
        write(h, "b.txt", "своя правка\n");
        let state = |h: &Harness| git_output(h, &["status", "--porcelain"]);
        let initial_state = state(h);
        press(h, "Ctrl+Alt+U");
        let view = dialog(h).expect("окошко о правках");
        let names: Vec<_> = view.files.iter().map(|row| &*row.name).collect();
        assert_eq!(names, ["b.txt"]);
        assert!(
            view.text.ends_with(&Phrase::UpdateHasEdits(1).to_string()),
            "{}",
            view.text
        );
        assert_eq!(labels(view), [t(UiText::CloseItem)]);
        press(h, "Enter");
        assert_eq!(dialog(h), None);
        assert_eq!((&*subject(h), state(h)), ("начало", initial_state));
        assert_eq!(h.on_disk("b.txt"), "своя правка\n");
    });
}

/// Правка появилась, пока окошко было открыто: обновление не продолжается.
#[test]
fn edit_made_under_the_question_is_not_lost() {
    in_both_orders_with_server(|h, colleague| {
        push_new_files(colleague);
        interrupt_the_update(h);
        press(h, "Ctrl+Alt+U");
        write(h, "a.txt", "своя правка\n");
        press(h, "Enter");
        let refusal = Wording::from(UiText::BranchUpdateFailed).because(UiText::FilesChangedSince);
        assert_eq!(h.notice(), Some((&*refusal.to_string(), Tone::Error)));
        assert_eq!(
            (&*subject(h), &*h.on_disk("a.txt")),
            ("начало", "своя правка\n")
        );
    });
}

/// Другому действию с веткой прерванное обновление не запрет: его делают и так.
#[test]
fn other_action_can_go_on_without_the_update() {
    in_both_orders_with_server(|h, colleague| {
        git(h, &["branch", "другая"]);
        push_new_files(colleague);
        interrupt_the_update(h);
        std::fs::remove_file(h.path(".git/index.lock")).unwrap();
        press(h, "Ctrl+Shift+B");
        h.type_in("другая");
        press(h, "Enter");
        let view = dialog(h).expect("окошко о прерванном обновлении");
        assert_eq!(
            labels(view),
            [
                t(UiText::Dismiss),
                t(UiText::ContinueAsIs),
                t(UiText::FinishUpdate)
            ]
        );
        h.click_label(&MODAL, t(UiText::ContinueAsIs));
        h.settle();
        let view = dialog(h).expect("вопрос о правках при переходе");
        assert_eq!(view.title, Phrase::SwitchTitle("другая".into()).to_string());
    });
}

/// Свои правки без единого нового файла прерванным обновлением не считаются.
#[test]
fn own_edits_are_not_taken_for_an_update() {
    in_both_orders_with_server(|h, colleague| {
        push_new_files(colleague);
        git(h, &["fetch", "-q"]);
        git(h, &["update-ref", "ORIG_HEAD", "HEAD"]);
        write(h, "a.txt", "своя правка\n");
        std::fs::remove_file(h.path("b.txt")).unwrap();
        refresh(h);
        press(h, "Ctrl+Alt+U");
        assert_eq!(dialog(h), None);
        assert_eq!(h.on_disk("a.txt"), "своя правка\n");
        assert_eq!(subject(h), "начало");
    });
}
