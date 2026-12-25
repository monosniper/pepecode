//! Сценарии обмена с сервером: отправка ветки, обновление, слияние с парой на сервере, отказы и
//! уведомления о них. Сервер - голый репозиторий в каталоге `.git` проекта.

use std::{path::PathBuf, process::Command};

use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, t},
};

use super::{
    harness::Harness,
    vcs::{git, words},
};
use crate::{
    exec::{
        ComponentId,
        input::Button,
        view::{Activity, AreaId, AreaKey, Point},
    },
    popup::view::{Dialog, DialogView},
    status::view::STATUS_AREA,
};

const TOASTS: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Toasts,
};
const OUTPUT: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::GitOutput,
};
const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

const FILES: &[(&str, &str)] = &[("a.txt", "один\nдва\nтри\n"), ("b.txt", "б\n")];

/// Другая копия репозитория: из неё на сервер попадают чужие коммиты.
struct Colleague(PathBuf);

impl Colleague {
    /// Правит файл `name`, коммитит и отправляет ветку `trunk`.
    fn push(&self, name: &str, text: &str) {
        self.git(&["pull", "-q"]);
        std::fs::write(self.0.join(name), text).unwrap();
        self.git(&["commit", "-q", "-am", "правка коллеги"]);
        self.git(&["push", "-q", "origin", "trunk"]);
    }

    fn git(&self, arguments: &[&str]) {
        let output = Command::new("git")
            .args(["-c", "user.name=Коллега", "-c", "user.email=k@k"])
            .args(arguments)
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(output.status.success(), "{arguments:?}: {output:?}");
    }
}

/// Проект на ветке `trunk`, которая есть на сервере, и копия коллеги.
fn with_server(is_order_reversed: bool) -> (Harness, Colleague) {
    let mut h = Harness::not_started(FILES, is_order_reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    git(&h, &["init", "-q", "--bare", "-b", "trunk", ".git/server"]);
    let server = h.path(".git/server").display().to_string();
    git(&h, &["remote", "add", "origin", &server]);
    git(&h, &["push", "-q", "-u", "origin", "trunk"]);
    git(&h, &["clone", "-q", &server, ".git/colleague"]);
    let colleague = Colleague(h.path(".git/colleague"));
    h.begin();

    (h, colleague)
}

fn in_both_orders_with_server(scenario: impl Fn(&mut Harness, &Colleague)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let (mut h, colleague) = with_server(is_order_reversed);
        scenario(&mut h, &colleague);
        h.check();
    }
}

fn commit(h: &Harness, name: &str, text: &str, message: &str) {
    std::fs::write(h.path(name), text).unwrap();
    git(h, &["commit", "-q", "-am", message]);
}

/// Вывод git в каталоге проекта.
fn output(h: &Harness, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(h.path(""))
        .output()
        .unwrap();

    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Тема последнего коммита ветки `trunk` на сервере.
fn server_subject(h: &Harness) -> String {
    let server = h.path(".git/server").display().to_string();

    output(h, &["-C", &server, "log", "-1", "--format=%s", "trunk"])
}

fn dialog(h: &Harness) -> Option<&DialogView> {
    h.see::<Dialog>(&AreaId::Modal)
}

fn press(h: &mut Harness, name: &str) {
    h.key(name);
    h.settle();
}

fn click(h: &mut Harness, area: &AreaKey, label: UiText) {
    h.click_label(area, t(label));
    h.settle();
}

#[test]
fn push_shows_the_commits_and_sends_them() {
    in_both_orders_with_server(|h, _| {
        commit(h, "a.txt", "1\n", "первая правка");
        commit(h, "a.txt", "2\n", "вторая правка");
        press(h, "Ctrl+Shift+K");
        let view = dialog(h).expect("окошко отправки");
        assert_eq!(view.title, t(UiText::PushTitle));
        assert_eq!(view.text, "trunk → origin/trunk");
        let names: Vec<_> = view.files.iter().map(|row| &*row.name).collect();
        assert_eq!(names, ["вторая правка", "первая правка"]);
        assert_eq!(server_subject(h), "начало", "до согласия ничего не уходит");
        press(h, "Enter");
        assert_eq!(server_subject(h), "вторая правка");
        let branch = &"trunk";
        let done = Phrase::Pushed { branch, count: 2 }.to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        press(h, "Ctrl+Shift+K");
        assert_eq!(dialog(h), None);
        assert_eq!(h.notice(), Some((t(UiText::NothingToPush), Tone::Plain)));
    });
}

#[test]
fn cancelled_push_sends_nothing() {
    in_both_orders_with_server(|h, _| {
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        press(h, "Esc");
        assert_eq!((dialog(h), &*server_subject(h)), (None, "начало"));
    });
}

/// Ветка следит за чужой, а отправляется под своим именем.
#[test]
fn new_branch_goes_to_the_server_under_its_own_name() {
    in_both_orders_with_server(|h, _| {
        git(
            h,
            &["checkout", "-q", "-b", "feature", "--track", "origin/trunk"],
        );
        commit(h, "a.txt", "1\n", "правка");
        h.return_to_window();
        h.settle();
        press(h, "Ctrl+Shift+K");
        let view = dialog(h).expect("окошко отправки");
        assert_eq!(view.text, Phrase::PushNew(&"feature").to_string());
        press(h, "Enter");
        assert_eq!(server_subject(h), "начало", "чужая ветка цела");
        let upstream = ["rev-parse", "--abbrev-ref", "feature@{upstream}"];
        assert_eq!(output(h, &upstream), "origin/feature");
    });
}

#[test]
fn update_moves_the_branch_and_the_open_text() {
    in_both_orders_with_server(|h, colleague| {
        h.open("a.txt", false);
        colleague.push("a.txt", "свежее\n");
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.text("a.txt"), "свежее\n");
        let branch = &"trunk";
        let done = Phrase::Updated { branch, count: 1 }.to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.notice(), Some((t(UiText::NothingToUpdate), Tone::Plain)));
    });
}

#[test]
fn diverged_branch_is_merged_only_after_consent() {
    in_both_orders_with_server(|h, colleague| {
        colleague.push("b.txt", "чужое\n");
        commit(h, "a.txt", "своё\n", "своя правка");
        press(h, "Ctrl+Alt+U");
        assert_eq!(dialog(h).unwrap().title, t(UiText::DivergedTitle));
        assert_eq!(h.on_disk("b.txt"), "б\n");
        press(h, "Enter");
        assert_eq!(h.on_disk("b.txt"), "чужое\n");
        assert_eq!(h.on_disk("a.txt"), "своё\n");
        assert_eq!(h.notice(), Some((t(UiText::MergeDone), Tone::Done)));
    });
}

/// На сервере новые коммиты, о которых ещё не известно: отправку отклоняет сервер, а уведомление
/// предлагает слить и отправить.
#[test]
fn rejected_push_offers_to_merge_and_push_again() {
    in_both_orders_with_server(|h, colleague| {
        colleague.push("b.txt", "чужое\n");
        commit(h, "a.txt", "своё\n", "своя правка");
        press(h, "Ctrl+Shift+K");
        press(h, "Enter");
        let texts = words(h, &TOASTS).join(" ");
        assert!(texts.contains("новые коммиты"), "{texts}");
        click(h, &TOASTS, UiText::ShowServerCommits);
        let view = dialog(h).expect("коммиты сервера");
        assert_eq!(view.files[0].name, "правка коллеги");
        press(h, "Esc");
        assert!(h.is_visible(&TOASTS), "уведомление ждёт решения");
        click(h, &TOASTS, UiText::MergeAndPush);
        assert!(!h.is_visible(&TOASTS));
        // Слияние прошло: осталось согласиться на отправку.
        assert_eq!(dialog(h).unwrap().title, t(UiText::PushTitle));
        press(h, "Enter");
        assert!(
            server_subject(h).starts_with("Merge"),
            "{}",
            server_subject(h)
        );
    });
}

/// После дополнения отправленного коммита ветку на сервере заменяют только через окошко.
#[test]
fn amended_commit_replaces_the_server_one_only_on_request() {
    in_both_orders_with_server(|h, colleague| {
        commit(h, "a.txt", "1\n", "правка");
        git(h, &["push", "-q"]);
        git(h, &["commit", "-q", "--amend", "-m", "правка лучше"]);
        press(h, "Ctrl+Shift+K");
        click(h, &MODAL, UiText::ReplaceOnServer);
        assert_eq!(server_subject(h), "правка лучше");
        // Пока окошко открыто, коллега отправил своё: оно не теряется.
        git(h, &["commit", "-q", "--amend", "-m", "правка ещё лучше"]);
        press(h, "Ctrl+Shift+K");
        colleague.git(&["fetch", "-q"]);
        colleague.git(&["reset", "-q", "--hard", "origin/trunk"]);
        colleague.push("b.txt", "чужое\n");
        click(h, &MODAL, UiText::ReplaceOnServer);
        assert_eq!(server_subject(h), "правка коллеги");
        assert!(h.is_visible(&TOASTS));
    });
}

#[test]
fn protected_branch_is_never_replaced() {
    in_both_orders_with_server(|h, _| {
        git(h, &["checkout", "-q", "-b", "build_1"]);
        git(h, &["push", "-q", "-u", "origin", "build_1"]);
        git(h, &["commit", "-q", "--amend", "-m", "иначе"]);
        h.return_to_window();
        h.settle();
        press(h, "Ctrl+Shift+K");
        let view = dialog(h).unwrap();
        let labels: Vec<_> = view.buttons.iter().map(|(label, _)| &**label).collect();
        assert!(!labels.contains(&t(UiText::ReplaceOnServer)), "{labels:?}");
        assert!(view.text.contains(t(UiText::ProtectedNoReplace)));
    });
}

/// Отказ хука сервера: короткое сообщение, а целиком вывод - в окошке.
#[test]
fn declined_push_tells_the_reason_and_keeps_the_output() {
    in_both_orders_with_server(|h, _| {
        let hook = h.path(".git/server/hooks/pre-receive");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\necho нельзя по пятницам\nexit 1\n").unwrap();
        pepe_lib::platform::set_mode(&hook, 0o755).unwrap();
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        press(h, "Enter");
        let texts = words(h, &TOASTS);
        assert!(
            texts.contains(&t(UiText::PushFailed).to_owned()),
            "{texts:?}"
        );
        assert!(
            texts.contains(&t(UiText::PushDeclined).to_owned()),
            "{texts:?}"
        );
        click(h, &TOASTS, UiText::GitOutputButton);
        let lines = words(h, &OUTPUT).join("\n");
        assert!(lines.contains("нельзя по пятницам"), "{lines}");
        press(h, "Esc");
        assert!(!h.is_visible(&OUTPUT));
        assert!(h.is_visible(&TOASTS), "уведомление остаётся");
    });
}

/// Ответ сервера GitLab со ссылкой на новый запрос.
#[test]
fn link_to_a_new_request_is_offered_after_the_push() {
    in_both_orders_with_server(|h, _| {
        let hook = h.path(".git/server/hooks/post-receive");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        let link = "https://git.x.ru/a/b/-/merge_requests/new?merge_request%5Bsource_branch%5D=c";
        std::fs::write(&hook, format!("#!/bin/sh\necho \"  {link}\"\n")).unwrap();
        pepe_lib::platform::set_mode(&hook, 0o755).unwrap();
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        press(h, "Enter");
        click(h, &TOASTS, UiText::CreateRequest);
        assert_eq!(h.browsed_links(), [link]);
        assert!(!h.is_visible(&TOASTS));
    });
}

#[test]
fn conflict_with_the_server_can_be_aborted() {
    in_both_orders_with_server(|h, colleague| {
        colleague.push("a.txt", "чужое\n");
        commit(h, "a.txt", "своё\n", "своя правка");
        press(h, "Ctrl+Alt+U");
        press(h, "Enter");
        let texts = words(h, &TOASTS).join(" ");
        assert!(texts.contains("a.txt"), "{texts}");
        assert!(h.on_disk("a.txt").contains("<<<<<<<"));
        // Пока слияние не кончено, другие действия с веткой не начинаются.
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.notice(), Some((t(UiText::FinishOperation), Tone::Plain)));
        click(h, &TOASTS, UiText::AbortMerge);
        assert_eq!(dialog(h).unwrap().title, t(UiText::AbortTitle));
        click(h, &MODAL, UiText::AbortMerge);
        assert_eq!(h.on_disk("a.txt"), "своё\n");
        assert_eq!(h.notice(), Some((t(UiText::OperationAborted), Tone::Done)));
    });
}

/// Имена файлов с конфликтами неизвестны: отказ всё равно называет конфликт словами git.
#[test]
fn conflict_is_told_even_without_its_files() {
    in_both_orders_with_server(|h, colleague| {
        colleague.push("a.txt", "чужое\n");
        commit(h, "a.txt", "своё\n", "своя правка");
        press(h, "Ctrl+Alt+U");
        h.git(|git| git.failing = "--diff-filter=U");
        press(h, "Enter");
        h.git(|git| git.failing = "");
        let texts = words(h, &TOASTS).join(" ");
        assert!(texts.contains("Automatic merge failed"), "{texts}");
    });
}

#[test]
fn unsaved_edits_stop_the_update() {
    in_both_orders_with_server(|h, colleague| {
        h.open("a.txt", false);
        h.type_in("правка");
        colleague.push("b.txt", "чужое\n");
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.on_disk("b.txt"), "б\n");
        assert!(h.notice().is_some_and(|(text, _)| text.contains("Ctrl+S")));
    });
}

/// Ход виден в строке статуса с начала записи, а нажатие на него её останавливает.
#[test]
fn press_on_the_progress_stops_the_push() {
    in_both_orders_with_server(|h, _| {
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        h.key("Enter");
        let activity = h.see::<Activity>(&ComponentId::Vcs).copied().flatten();
        assert!(activity.is_some_and(|activity| activity.can_stop));
        let label = h.label(&STATUS_AREA, t(UiText::WorkPushing));
        h.click_at(label, Button::Left);
        h.settle();
        assert_eq!(server_subject(h), "начало");
        assert_eq!(h.notice(), Some((t(UiText::OperationStopped), Tone::Plain)));
        assert_eq!(h.indicator(), "");
    });
}

/// Сбой в компоненте не обрывает идущую команду, а ждущие забываются.
#[test]
fn running_command_outlives_a_panic() {
    use crate::exec::ComponentCall;

    in_both_orders_with_server(|h, _| {
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        h.key("Enter");
        h.panic_at(ComponentId::Vcs, ComponentCall::Handle, 0);
        h.key("Ctrl+Alt+A");
        h.assert_panicked();
        h.settle();
        assert_eq!(server_subject(h), "правка");
        let done = Phrase::Pushed {
            branch: &"trunk",
            count: 1,
        };
        assert_eq!(h.notice(), Some((&*done.to_string(), Tone::Done)));
    });
}

#[test]
fn long_output_is_scrolled_and_closed_by_a_press_outside() {
    in_both_orders_with_server(|h, _| {
        let hook = h.path(".git/hooks/pre-push");
        let script = "#!/bin/sh\nfor i in $(seq 1 60); do echo строка $i; done\nexit 1\n";
        std::fs::write(&hook, script).unwrap();
        pepe_lib::platform::set_mode(&hook, 0o755).unwrap();
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        press(h, "Enter");
        click(h, &TOASTS, UiText::GitOutputButton);
        assert!(words(h, &OUTPUT).contains(&"строка 1".into()));
        h.key("End");
        assert!(!words(h, &OUTPUT).contains(&"строка 1".into()));
        assert!(
            words(h, &OUTPUT)
                .iter()
                .any(|line| line.contains("failed to push"))
        );
        h.click_at(Point { x: 700.0, y: 100.0 }, Button::Left);
        assert!(!h.is_visible(&OUTPUT));
    });
}
