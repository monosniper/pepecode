//! Окошко веток: переход на ветку, просмотр ветки в новом окне, ветки origin.

use std::{path::PathBuf, process::Command};

use pepe_ui::{
    paint::Tone,
    text::{Phrase, Text as Words, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, words},
};
use crate::{
    exec::{
        Part,
        view::{AreaId, AreaRef},
    },
    layout::view::FRAME,
    texts::view::Decor,
};

const LINE: AreaRef = AreaRef {
    part: Part::Vcs,
    area: AreaId::Prompt,
};
const FILES: &[(&str, &str)] = &[("a.txt", "один\n")];

fn open(h: &Harness) -> bool {
    !words(h, &LINE).is_empty()
}

fn calls(h: &Harness) -> Vec<String> {
    h.git(|git| git.calls.clone())
}

#[test]
fn checkout_lists_local_branches_and_switches_the_project() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        h.key("Ctrl+Shift+G");
        h.work();
        let shown = words(h, &LINE);
        for word in [t(Words::Recent), "dev", "trunk", t(Words::Current)] {
            assert!(shown.iter().any(|it| it == word), "{word}: {shown:?}");
        }
        h.type_in("нет-такой");
        h.key("Enter");
        h.work();
        assert!(!open(h), "Enter закрывает окошко");
        assert!(
            !calls(h).iter().any(|it| it.starts_with("checkout")),
            "ветки нет"
        );
        h.key("Ctrl+Shift+G");
        h.work();
        h.type_in("dev");
        h.key("Enter");
        h.work();
        assert!(calls(h).contains(&"checkout dev false".into()));
        assert!(words(h, &FRAME).contains(&"dev".into()));
        let done = Phrase::BranchIs(&"dev").to_string();
        assert_eq!(h.notice(), Some((done.as_str(), Tone::Done)));
    });
}

#[test]
fn checkout_with_edits_is_refused() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+Shift+G");
        h.work();
        h.type_in("dev");
        h.key("Enter");
        h.work();
        assert!(!calls(h).iter().any(|it| it.starts_with("checkout")));
        assert_eq!(h.notice().map(|it| it.0), Some(t(Words::SaveBeforeBranch)));
    });
}

#[test]
fn open_texts_follow_the_switched_branch() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "dev"]);
        std::fs::write(h.path("a.txt"), "два\n").unwrap();
        git(h, &["commit", "-q", "-am", "два"]);
        git(h, &["checkout", "-q", "trunk"]);
        h.open("a.txt", false);
        h.work();
        h.key("Ctrl+Shift+G");
        h.work();
        h.click_label(&LINE, "dev");
        while h.text("a.txt") != "два\n" {
            let done = h.start();
            if done.is_empty() {
                break;
            }
            h.finish(done);
        }
        let note = h.see::<Decor>(&(Part::Vcs, h.path("a.txt")));
        let note = note.and_then(|it| it.note.clone());
        assert!(
            note.as_ref()
                .is_none_or(|(_, it)| !it.ends_with("· начало")),
            "авторы прежней ветки из памяти: {note:?}"
        );
        h.work();
        h.settle();
        assert_eq!(h.text("a.txt"), "два\n");
    });
}

#[test]
fn the_branch_button_opens_and_closes_the_branches() {
    both_repo(FILES, |h| {
        h.click_label(&FRAME, "trunk");
        h.work();
        assert!(open(h), "кнопка открывает");
        h.click_label(&FRAME, "trunk");
        assert!(!open(h), "повторное нажатие закрывает");
        h.click_label(&FRAME, "trunk");
        h.work();
        h.key("Esc");
        assert!(!open(h));
    });
}

#[test]
fn a_branch_is_viewed_in_a_new_window() {
    both_repo(FILES, |h| {
        h.key("Ctrl+Shift+B");
        h.work();
        h.type_in("feature/x");
        h.key("Enter");
        h.work();
        assert!(calls(h).contains(&r#"prepare Branch("feature/x")"#.into()));
        assert_eq!(
            h.notice().map(|it| it.1),
            Some(Tone::Error),
            "просмотра нет"
        );
        let dir = PathBuf::from("/просмотр");
        h.git(|git| git.prepared = Some(Ok((dir.clone(), Some("abc".into()), "x".into()))));
        h.key("Ctrl+Shift+B");
        h.type_in("feature/x");
        h.key("Enter");
        h.work();
        let launched = (dir, Some("abc".into()), Some("x".into()));
        assert_eq!(h.git(|git| git.launches.clone()), [launched]);
    });
}

#[test]
fn branches_of_origin_come_from_the_server() {
    both_repo(FILES, |h| {
        let remote = format!("{}-origin.git", h.path("").display());
        let made = Command::new("git")
            .args(["clone", "-q", "--bare", ".", &remote])
            .current_dir(h.path(""))
            .output()
            .expect("git");
        assert!(made.status.success());
        git(h, &["remote", "add", "origin", &remote]);
        git(h, &["push", "-q", "origin", "trunk:far"]);
        // Локально ветку `far` не знают: она есть только на сервере.
        git(h, &["update-ref", "-d", "refs/remotes/origin/far"]);
        h.key("Ctrl+Shift+G");
        // В обратном прогоне ветки с сервера приходят раньше известных локально.
        let read = h.start();
        h.finish(read);
        h.work();
        let shown = words(h, &LINE);
        assert!(shown.contains(&"origin · 1".into()), "{shown:?}");
        h.key("Esc");
        h.key("Ctrl+Shift+G");
        h.work();
        let shown = words(h, &LINE);
        assert!(
            shown.contains(&"origin · 1".into()),
            "с сервера, а не известные: {shown:?}"
        );
        h.type_in("far");
        h.key("Enter");
        h.work();
        assert!(calls(h).contains(&"checkout far true".into()));
        std::fs::remove_dir_all(&remote).unwrap();
    });
}

#[test]
#[ignore = "В-p18-2"]
fn a_review_link_is_asked_in_the_status_line() {
    both_repo(FILES, |h| {
        h.key("Ctrl+Shift+M");
        h.type_in("не ссылка");
        h.key("Enter");
        assert_eq!(h.notice().map(|it| it.0), Some(t(Words::NotReviewLink)));
    });
}
