//! Окошко веток: переход на ветку, просмотр ветки в новом окне, ветки с сервера.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use pepe_lib::{
    config::settings::parse,
    vcs::branch_review::{Review, STEPS},
};
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, words},
};
use crate::{
    config::msg::ConfigMsg,
    exec::{
        ComponentId,
        input::{Action, Button, HitSpot, KeyAction},
        view::{AreaId, AreaKey, OpenCause},
    },
    layout::view::WINDOW_BACKGROUND,
    status::view::{STATUS_AREA, StatusInput},
    texts::view::Decorations,
    vcs::{
        msg::VcsMsg,
        view::{ReviewStep, SPINNER_INTERVAL},
    },
};

const INPUT_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InputLine,
};
const LINK: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Status,
};
const STEPS_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InfoPopup,
};
const FILES: &[(&str, &str)] = &[("a.txt", "один\n")];

fn is_popup_open(h: &Harness) -> bool {
    !words(h, &INPUT_AREA).is_empty()
}

fn git_calls(h: &Harness) -> Vec<String> {
    h.git(|git| git.calls.clone())
}

#[test]
fn checkout_lists_local_branches_and_switches_the_project() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        h.key("Ctrl+Shift+G");
        h.work();
        let shown = words(h, &INPUT_AREA);
        for expected in [t(UiText::Recent), "dev", "trunk", t(UiText::Current)] {
            assert!(
                shown.iter().any(|it| it == expected),
                "{expected}: {shown:?}"
            );
        }
        h.type_in("нет-такой");
        h.key("Enter");
        h.work();
        assert!(!is_popup_open(h), "Enter закрывает окошко");
        assert!(
            !git_calls(h).iter().any(|it| it.starts_with("checkout")),
            "ветки нет"
        );
        h.key("Ctrl+Shift+G");
        h.work();
        h.type_in("dev");
        h.key("Enter");
        h.work();
        assert!(git_calls(h).contains(&"checkout dev false".into()));
        assert!(words(h, &WINDOW_BACKGROUND).contains(&"dev".into()));
        let message = Phrase::BranchIs(&"dev").to_string();
        assert_eq!(h.notice(), Some((message.as_str(), Tone::Done)));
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
        assert!(!git_calls(h).iter().any(|it| it.starts_with("checkout")));
        let refusal = |keys: &str| Phrase::SaveBeforeBranch(&keys).to_string();
        assert_eq!(
            h.notice().map(|it| it.0.to_owned()),
            Some(refusal("Ctrl+S"))
        );
        // Подсказка называет нынешнее сочетание, а без него не называет никакого.
        for (value, shown) in [("Alt+S", "Alt+S"), ("none", "")] {
            let (settings, _) = parse(&format!("key.file.save = {value}\n"));
            h.exec.send(ConfigMsg::Settings(Box::new(settings)));
            h.settle();
            h.key("Ctrl+Shift+G");
            h.work();
            h.type_in("dev");
            h.key("Enter");
            h.work();
            assert_eq!(h.notice().map(|it| it.0.to_owned()), Some(refusal(shown)));
        }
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
        h.click_label(&INPUT_AREA, "dev");
        while h.text("a.txt") != "два\n" {
            let finished = h.run_works();
            if finished.is_empty() {
                break;
            }
            h.finish(finished);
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
        h.click_label(&WINDOW_BACKGROUND, "trunk");
        h.work();
        assert!(is_popup_open(h), "кнопка открывает");
        h.click_label(&WINDOW_BACKGROUND, "trunk");
        assert!(!is_popup_open(h), "повторное нажатие закрывает");
        h.click_label(&WINDOW_BACKGROUND, "trunk");
        h.work();
        h.key("Esc");
        assert!(!is_popup_open(h));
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
        assert!(git_calls(h).contains(&r#"prepare Branch("feature/x")"#.into()));
        assert_eq!(
            h.notice().map(|it| it.1),
            Some(Tone::Error),
            "просмотра нет"
        );
        let dir = PathBuf::from("/просмотр");
        h.git(|git| git.prepared = Some(Ok(review(&dir, &[]))));
        h.key("Ctrl+Shift+B");
        h.type_in("feature/x");
        h.key("Enter");
        h.work();
        let expected_launch = (dir, Some("abc".into()), Some("x".into()));
        assert_eq!(h.git(|git| git.launches.clone()), [expected_launch]);
    });
}

/// Готовый просмотр в каталоге `worktree`; каталоги `kept` остались с правками.
fn review(worktree: &Path, kept: &[&str]) -> Review {
    Review {
        worktree: worktree.to_owned(),
        base: Some("abc".into()),
        label: "x".into(),
        kept_worktrees: kept.iter().map(PathBuf::from).collect(),
    }
}

#[test]
fn old_reviews_with_edits_are_named_in_the_status() {
    both_repo(FILES, |h| {
        let prepared = review(Path::new("/просмотр"), &["/кэш/а", "/кэш/б"]);
        h.git(|git| git.prepared = Some(Ok(prepared.clone())));
        h.key("Ctrl+Shift+B");
        h.type_in("feature/x");
        h.key("Enter");
        h.work();
        let message = Phrase::ReviewsKept(&"/кэш/а, /кэш/б").to_string();
        assert_eq!(h.notice().map(|it| it.0), Some(message.as_str()));
        assert_eq!(h.git(|git| git.launches.len()), 1);
    });
}

#[test]
fn branches_of_origin_come_from_the_server() {
    both_repo(FILES, |h| {
        let remote = format!("{}-origin.git", h.path("").display());
        let output = Command::new("git")
            .args(["clone", "-q", "--bare", ".", &remote])
            .current_dir(h.path(""))
            .output()
            .expect("git");
        assert!(output.status.success());
        git(h, &["remote", "add", "origin", &remote]);
        git(h, &["push", "-q", "origin", "trunk:far"]);
        // Локальный git о ветке `far` не знает: она есть только на сервере.
        git(h, &["update-ref", "-d", "refs/remotes/origin/far"]);
        h.key("Ctrl+Shift+G");
        // Когда итоги идут в обратном порядке, ветки с сервера приходят раньше известных локально.
        let finished = h.run_works();
        h.finish(finished);
        h.work();
        let shown = words(h, &INPUT_AREA);
        assert!(shown.contains(&"origin · 1".into()), "{shown:?}");
        h.key("Esc");
        h.key("Ctrl+Shift+G");
        h.work();
        let shown = words(h, &INPUT_AREA);
        assert!(
            shown.contains(&"origin · 1".into()),
            "с сервера, а не известные: {shown:?}"
        );
        h.type_in("far");
        h.key("Enter");
        h.work();
        assert!(git_calls(h).contains(&"checkout far true".into()));
        std::fs::remove_dir_all(&remote).unwrap();
    });
}

#[test]
fn a_review_link_is_asked_in_the_status_line() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+M");
        h.type_in("не ссылка");
        let label = format!("{}: ", t(UiText::AskReview));
        let status = words(h, &STATUS_AREA);
        assert!(status.contains(&label), "подпись: {status:?}");
        assert!(status.contains(&"не ссылка".to_owned()), "поле: {status:?}");
        assert!(
            !status.contains(&"a.txt".to_owned()),
            "пути нет: {status:?}"
        );
        h.key("Enter");
        assert!(
            words(h, &LINK).is_empty() && !is_link_line_open(h),
            "Enter закрывает"
        );
        assert_eq!(h.notice().map(|it| it.0), Some(t(UiText::NotReviewLink)));
        h.key("Ctrl+Shift+M");
        assert!(is_link_line_open(h));
        h.key("Ctrl+Shift+M");
        assert!(!is_link_line_open(h), "повторное сочетание закрывает");
        h.key("Ctrl+Shift+M");
        h.key("Esc");
        assert!(!is_link_line_open(h), "Esc закрывает");
        h.key("Ctrl+Shift+M");
        h.key("Ctrl+Shift+G");
        h.work();
        assert!(
            !is_link_line_open(h) && is_popup_open(h),
            "окошко веток вместо строки"
        );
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
        let prepared = git_calls(h);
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
        h.click_at(at, Button::Left);
        assert!(
            is_link_line_open(h),
            "строка на месте строки статуса остаётся"
        );
    });
}

#[test]
fn without_a_project_there_is_no_link_line() {
    let mut h = Harness::new(&[], false);
    h.exec.set_project(PathBuf::new());
    h.settle();
    h.key("Ctrl+Shift+M");
    assert!(!is_link_line_open(&h));
}

/// Открыта ли в строке статуса строка для ссылки на просмотр.
fn is_link_line_open(h: &Harness) -> bool {
    h.see::<StatusInput>(&ComponentId::Vcs).is_some()
}

/// Надпись шага `index` среди надписей окошка шагов.
fn step_line(texts: &[String], index: usize) -> String {
    let name = t(STEPS[index]);
    let line = texts
        .iter()
        .find(|it| it.ends_with(name) || it.ends_with(&format!("{name}…")));

    line.cloned().unwrap_or_default()
}

#[test]
fn steps_of_a_review_are_shown_while_it_is_prepared() {
    both_repo(FILES, |h| {
        let dir = PathBuf::from("/просмотр");
        h.git(|git| git.prepared = Some(Ok(review(&dir, &[]))));
        h.key("Ctrl+Shift+B");
        h.work();
        h.type_in("feature/x");
        h.key("Enter");
        let steps = |h: &Harness| words(h, &STEPS_AREA);
        let initial = steps(h);
        assert_eq!(initial.len(), 6, "пять шагов и секунды: {initial:?}");
        assert_eq!(
            step_line(&initial, 0),
            format!("| {}…", t(STEPS[0])),
            "{initial:?}"
        );
        assert_eq!(
            step_line(&initial, 1),
            format!("  {}", t(STEPS[1])),
            "{initial:?}"
        );
        let seconds = Phrase::Seconds(&0).to_string();
        assert!(initial.contains(&seconds), "{initial:?}");
        // Система сообщила о первом шаге, но работа ещё не кончилась.
        let finished = h.run_works();
        while h.exec.receive_background() {}
        let next = steps(h);
        assert_eq!(
            step_line(&next, 0),
            format!("+ {}", t(STEPS[0])),
            "{next:?}"
        );
        assert_eq!(
            step_line(&next, 1),
            format!("| {}…", t(STEPS[1])),
            "{next:?}"
        );
        h.advance_and_wake(SPINNER_INTERVAL);
        assert_eq!(
            step_line(&steps(h), 1),
            format!("/ {}…", t(STEPS[1])),
            "знак вращается"
        );
        h.finish(finished);
        h.work();
        assert!(steps(h).is_empty(), "просмотр готов - окошка нет");
        assert!(h.see::<ReviewStep>(&()).is_none(), "шага нет");
    });
}

#[test]
fn steps_of_a_replaced_review_do_not_come() {
    both_repo(FILES, |h| {
        // Работы намеренно не доведены до конца: шаг первого просмотра ещё не пришёл, когда начали
        // второй.
        let start_review = |h: &mut Harness, name: &str| {
            h.key("Ctrl+Shift+B");
            h.type_in(name);
            h.key("Enter");
        };
        start_review(h, "x");
        let finished = h.run_works();
        start_review(h, "y");
        while h.exec.receive_background() {}
        let shown = words(h, &STEPS_AREA);
        assert_eq!(
            step_line(&shown, 0),
            format!("| {}…", t(STEPS[0])),
            "{shown:?}"
        );
        h.finish(finished);
        h.work();
    });
}

/// Вставленное в поле веток видно сразу, даже если список от него не меняется.
#[test]
fn text_pasted_into_the_branches_is_shown_at_once() {
    both_repo(FILES, |h| {
        h.key("Ctrl+Shift+G");
        h.work();
        h.type_in("ы");
        h.copy_from_outside("нет такой");
        for text in ["ынет такой", "ынет такойнет такой"] {
            h.key("Ctrl+V");
            h.work();
            assert_eq!(words(h, &INPUT_AREA)[0], text);
        }
    });
}

/// Недавняя ветка стоит в списке дважды, а в счёте один раз.
#[test]
fn recent_branches_are_counted_once() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        h.key("Ctrl+Shift+G");
        h.work();
        let shown = words(h, &INPUT_AREA);
        assert!(
            shown.contains(&Phrase::Branches(2).to_string()),
            "{shown:?}"
        );
    });
}

/// Проект сменили, пока ветки прежнего читались с сервера: в окошке ветки нового.
#[test]
fn branches_of_the_former_project_are_not_shown() {
    both_repo(FILES, |h| {
        let remote = |name: &str| format!("refs/remotes/origin/{name}");
        git(h, &["update-ref", &remote("прежняя"), "HEAD"]);
        let other_root = h.path("другой");
        std::fs::create_dir_all(&other_root).unwrap();
        for arguments in [
            &["init", "-q", "-b", "trunk"][..],
            &["commit", "-q", "--allow-empty", "-m", "начало"],
            &["update-ref", &remote("новая"), "HEAD"],
        ] {
            git(h, &[&["-C", "другой"], arguments].concat());
        }
        h.key("Ctrl+Shift+G");
        let former = h.run_works();
        h.key("Esc");
        h.exec.set_project(other_root);
        h.work();
        h.key("Ctrl+Shift+G");
        h.work();
        let shown = words(h, &INPUT_AREA);
        assert!(shown.contains(&"новая".into()), "{shown:?}");
        assert!(!shown.contains(&"прежняя".into()), "{shown:?}");
        h.finish(former);
        h.work();
        let shown = words(h, &INPUT_AREA);
        assert!(!shown.contains(&"прежняя".into()), "{shown:?}");
    });
}

/// Подвал окошка говорит, что сделает Enter: в просмотре веток перехода нет.
#[test]
fn footer_names_what_enter_does() {
    for (checkout, expected, other) in [
        (true, UiText::SwitchTo, UiText::ShowReview),
        (false, UiText::ShowReview, UiText::SwitchTo),
    ] {
        both_repo(FILES, |h| {
            h.exec.send(VcsMsg::OpenBranches {
                origin: OpenCause {
                    action: Action::Key(KeyAction::GitBranches),
                    spot: HitSpot::Keyboard,
                },
                checkout,
            });
            h.work();
            let shown = words(h, &INPUT_AREA);
            assert!(shown.iter().any(|it| it == t(expected)), "{shown:?}");
            assert!(!shown.iter().any(|it| it == t(other)), "{shown:?}");
        });
    }
}

/// У корня диска нет имени, но окошко веток под заголовком открывается и в таком проекте.
#[test]
fn branches_of_the_root_project_are_shown() {
    for reversed in [false, true] {
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let mut h = Harness::with_root(Harness::folder(FILES), "/".into(), window, reversed);
        h.begin();
        h.key("Ctrl+Shift+G");
        assert!(is_popup_open(&h));
    }
}
