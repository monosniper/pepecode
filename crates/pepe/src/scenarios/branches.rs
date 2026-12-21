//! Окошко веток: переход на ветку, просмотр ветки в новом окне, ветки origin.

use std::{path::PathBuf, process::Command};

use pepe_lib::vcs::branch_review::STEPS as STEP_NAMES;
use pepe_ui::{
    draw::pen::Tone,
    text::{Phrase, UiText as Words, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, words},
};
use crate::{
    exec::{
        ComponentId,
        input::Button,
        view::{AreaId, AreaRef},
    },
    layout::view::FRAME,
    status::view::{STATUS, StatusInput},
    texts::view::Decorations,
    vcs::view::ReviewStep,
};

const LINE: AreaRef = AreaRef {
    component: ComponentId::Vcs,
    area: AreaId::InputLine,
};
const LINK: AreaRef = AreaRef {
    component: ComponentId::Vcs,
    area: AreaId::Status,
};
const STEPS: AreaRef = AreaRef {
    component: ComponentId::Vcs,
    area: AreaId::InfoPopup,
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
        let note = h.see::<Decorations>(&(ComponentId::Vcs, h.path("a.txt")));
        let note = note.and_then(|it| it.line_end_note.clone());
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
fn a_review_link_is_asked_in_the_status_line() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+M");
        h.type_in("не ссылка");
        let label = format!("{}: ", t(Words::AskReview));
        let status = words(h, &STATUS);
        assert!(status.contains(&label), "подпись: {status:?}");
        assert!(status.contains(&"не ссылка".to_owned()), "поле: {status:?}");
        assert!(
            !status.contains(&"a.txt".to_owned()),
            "пути нет: {status:?}"
        );
        h.key("Enter");
        assert!(words(h, &LINK).is_empty() && !asking(h), "Enter закрывает");
        assert_eq!(h.notice().map(|it| it.0), Some(t(Words::NotReviewLink)));
        h.key("Ctrl+Shift+M");
        assert!(asking(h));
        h.key("Ctrl+Shift+M");
        assert!(!asking(h), "повторное сочетание закрывает");
        h.key("Ctrl+Shift+M");
        h.key("Esc");
        assert!(!asking(h), "Esc закрывает");
        h.key("Ctrl+Shift+M");
        h.key("Ctrl+Shift+G");
        h.work();
        assert!(!asking(h) && open(h), "окошко веток вместо строки");
        h.key("Esc");
        h.key("Ctrl+Shift+M");
        h.type_in("https://github.com/o/r/pull/7");
        h.key("Ctrl+A");
        h.key("Ctrl+X");
        h.work();
        assert_eq!(
            h.see::<StatusInput>(&ComponentId::Vcs)
                .map(|it| it.text.as_str()),
            Some("")
        );
        h.key("Ctrl+V");
        h.work();
        h.key("Enter");
        h.work();
        let prepared = calls(h);
        assert!(
            prepared
                .iter()
                .any(|it| it.starts_with("prepare Review(") && it.contains("number: 7")),
            "{prepared:?}"
        );
    });
}

#[test]
fn a_press_in_the_text_keeps_the_link_line() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+M");
        let at = h.at(&h.text_area("a.txt"), 0, 1);
        h.press(at, Button::Left);
        assert!(asking(h), "строка на месте строки статуса остаётся");
    });
}

#[test]
fn without_a_project_there_is_no_link_line() {
    let mut h = Harness::new(&[], false);
    h.exec.set_project(PathBuf::new());
    h.settle();
    h.key("Ctrl+Shift+M");
    assert!(!asking(&h));
}

/// Строка ссылки в строке статуса открыта.
fn asking(h: &Harness) -> bool {
    h.see::<StatusInput>(&ComponentId::Vcs).is_some()
}

/// Строка шага `index` окошка шагов.
fn step(shown: &[String], index: usize) -> String {
    let name = STEP_NAMES[index];
    let row = shown
        .iter()
        .find(|it| it.ends_with(name) || it.ends_with(&format!("{name}…")));

    row.cloned().unwrap_or_default()
}

#[test]
fn steps_of_a_review_are_shown_while_it_is_prepared() {
    both_repo(FILES, |h| {
        let dir = PathBuf::from("/просмотр");
        h.git(|git| git.prepared = Some(Ok((dir.clone(), Some("abc".into()), "x".into()))));
        h.key("Ctrl+Shift+B");
        h.work();
        h.type_in("feature/x");
        h.key("Enter");
        let steps = |h: &Harness| words(h, &STEPS);
        let first = steps(h);
        assert_eq!(first.len(), 6, "пять шагов и секунды: {first:?}");
        assert_eq!(
            step(&first, 0),
            format!("| {}…", STEP_NAMES[0]),
            "{first:?}"
        );
        assert_eq!(step(&first, 1), format!("  {}", STEP_NAMES[1]), "{first:?}");
        let seconds = Phrase::Seconds(&0).to_string();
        assert!(first.contains(&seconds), "{first:?}");
        // Мир отдал шаг 1, работа ещё не кончена.
        let done = h.start();
        while h.exec.receive_background() {}
        let second = steps(h);
        assert_eq!(
            step(&second, 0),
            format!("+ {}", STEP_NAMES[0]),
            "{second:?}"
        );
        assert_eq!(
            step(&second, 1),
            format!("| {}…", STEP_NAMES[1]),
            "{second:?}"
        );
        h.wait(130);
        assert_eq!(
            step(&steps(h), 1),
            format!("/ {}…", STEP_NAMES[1]),
            "знак вращается"
        );
        h.finish(done);
        h.work();
        assert!(steps(h).is_empty(), "просмотр готов - окошка нет");
        assert!(h.see::<ReviewStep>(&()).is_none(), "шага нет");
    });
}

#[test]
fn steps_of_a_replaced_review_do_not_come() {
    both_repo(FILES, |h| {
        // Без `work`: шаг первого просмотра ещё не дошёл, когда второй его сменил.
        let view = |h: &mut Harness, name: &str| {
            h.key("Ctrl+Shift+B");
            h.type_in(name);
            h.key("Enter");
        };
        view(h, "x");
        let done = h.start();
        view(h, "y");
        while h.exec.receive_background() {}
        let shown = words(h, &STEPS);
        assert_eq!(
            step(&shown, 0),
            format!("| {}…", STEP_NAMES[0]),
            "{shown:?}"
        );
        h.finish(done);
        h.work();
    });
}
