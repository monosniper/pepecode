//! Окошко веток: переход на ветку, просмотр ветки в новом окне, ветки с сервера.

use std::process::Command;

use pepe_lib::config::settings::parse;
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
        view::{AreaId, AreaKey},
    },
    layout::view::WINDOW_BACKGROUND,
    texts::view::Decorations,
};

const INPUT_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InputLine,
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
        let shown_words = words(h, &INPUT_AREA);
        for expected in [t(UiText::Recent), "dev", "trunk", t(UiText::Current)] {
            assert!(
                shown_words.iter().any(|it| it == expected),
                "{expected}: {shown_words:?}"
            );
        }
        h.type_in("нет-такой");
        h.key("Enter");
        h.work();
        assert!(
            is_popup_open(h),
            "выбирать нечего: окошко ждёт другого имени"
        );
        h.key("Ctrl+A");
        assert!(
            !git_calls(h).iter().any(|it| it.starts_with("checkout")),
            "ветки нет"
        );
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
        for (value, hint_text) in [("Alt+S", "Alt+S"), ("none", "")] {
            let (settings, _) = parse(&format!("key.file.save = {value}\n"));
            h.exec.send(ConfigMsg::Settings(Box::new(settings)));
            h.settle();
            h.key("Ctrl+Shift+G");
            h.work();
            h.type_in("dev");
            h.key("Enter");
            h.work();
            assert_eq!(
                h.notice().map(|it| it.0.to_owned()),
                Some(refusal(hint_text))
            );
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
            let finished_works = h.run_works();
            if finished_works.is_empty() {
                break;
            }
            h.finish(finished_works);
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
        let finished_works = h.run_works();
        h.finish(finished_works);
        h.work();
        let shown_words = words(h, &INPUT_AREA);
        assert!(
            shown_words.contains(&"origin · 1".into()),
            "{shown_words:?}"
        );
        h.key("Esc");
        h.key("Ctrl+Shift+G");
        h.work();
        let shown_words = words(h, &INPUT_AREA);
        assert!(
            shown_words.contains(&"origin · 1".into()),
            "с сервера, а не известные: {shown_words:?}"
        );
        h.type_in("far");
        h.key("Enter");
        h.work();
        assert!(git_calls(h).contains(&"checkout far true".into()));
        std::fs::remove_dir_all(&remote).unwrap();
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
        let shown_words = words(h, &INPUT_AREA);
        assert!(
            shown_words.contains(
                &Phrase::ShownBranches {
                    shown_count: 2,
                    total: 2
                }
                .to_string()
            ),
            "{shown_words:?}"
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
        let shown_words = words(h, &INPUT_AREA);
        assert!(shown_words.contains(&"новая".into()), "{shown_words:?}");
        assert!(!shown_words.contains(&"прежняя".into()), "{shown_words:?}");
        h.finish(former);
        h.work();
        let shown_words = words(h, &INPUT_AREA);
        assert!(!shown_words.contains(&"прежняя".into()), "{shown_words:?}");
    });
}

/// У корня диска нет имени, но окошко веток под заголовком открывается и в таком проекте.
#[test]
fn branches_of_the_root_project_are_shown() {
    for is_order_reversed in [false, true] {
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let mut h = Harness::with_root(
            Harness::folder(FILES),
            "/".into(),
            window,
            is_order_reversed,
        );
        h.begin();
        h.key("Ctrl+Shift+G");
        assert!(is_popup_open(&h));
    }
}
