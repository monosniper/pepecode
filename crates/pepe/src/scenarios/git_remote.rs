//! Сценарии обмена с сервером: отправка ветки, обновление, слияние с парой на сервере, отказы и
//! уведомления о них. Сервер - голый репозиторий в каталоге `.git` проекта.

use std::path::PathBuf;

use pepe_lib::infra::util::write_program;
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, Wording, shown, t},
};

use super::{
    harness::Harness,
    status::stop_cross,
    vcs::{git, git_command, git_output, press, refresh, words},
};
use crate::{
    exec::{
        ComponentId,
        input::Button,
        view::{AreaId, AreaKey, Point, WorkRank, WorkView},
    },
    popup::view::{Dialog, DialogView},
    scenarios::{probes::ObserverProbeMsg, status::own_work},
    status::view::STATUS_AREA,
    vcs::msg::VcsMsg,
};

const TOASTS: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Toasts,
};
const OUTPUT: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Output,
};
const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};

const FILES: &[(&str, &str)] = &[("a.txt", "один\nдва\nтри\n"), ("b.txt", "б\n")];

/// Другая копия репозитория: из неё на сервер попадают чужие коммиты.
pub(super) struct Colleague(PathBuf);

impl Colleague {
    /// Правит файл `name`, коммитит и отправляет ветку `trunk`.
    pub(super) fn push(&self, name: &str, text: &str) {
        self.git(&["pull", "-q"]);
        self.write(name, text);
        self.git(&["commit", "-q", "-am", "правка коллеги"]);
        self.git(&["push", "-q", "origin", "trunk"]);
    }

    pub(super) fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    pub(super) fn git(&self, arguments: &[&str]) {
        let output = git_command(&self.0, arguments)
            .env("GIT_AUTHOR_NAME", "Коллега")
            .env("GIT_AUTHOR_EMAIL", "k@k")
            .output()
            .unwrap();
        assert!(output.status.success(), "{arguments:?}: {output:?}");
    }
}

/// Проект на ветке `trunk`, которая есть на сервере, и копия коллеги. Удалённый в проекте зовётся
/// `remote`.
fn with_server(remote: &str, is_order_reversed: bool) -> (Harness, Colleague) {
    let mut h = Harness::not_started(FILES, is_order_reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    git(&h, &["init", "-q", "--bare", "-b", "trunk", ".git/server"]);
    let server = h.path(".git/server").display().to_string();
    git(&h, &["remote", "add", remote, &server]);
    git(&h, &["push", "-q", "-u", remote, "trunk"]);
    git(&h, &["clone", "-q", &server, ".git/colleague"]);
    let colleague = Colleague(h.path(".git/colleague"));
    h.begin();

    (h, colleague)
}

pub(super) fn in_both_orders_with_server(scenario: impl Fn(&mut Harness, &Colleague)) {
    in_both_orders_with_remote("origin", scenario);
}

fn in_both_orders_with_remote(remote: &str, scenario: impl Fn(&mut Harness, &Colleague)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let (mut h, colleague) = with_server(remote, is_order_reversed);
        scenario(&mut h, &colleague);
        h.check();
    }
}

fn commit(h: &Harness, name: &str, text: &str, message: &str) {
    std::fs::write(h.path(name), text).unwrap();
    git(h, &["commit", "-q", "-am", message]);
}

/// Тема последнего коммита ветки `trunk` на сервере.
fn server_subject(h: &Harness) -> String {
    let server = h.path(".git/server").display().to_string();

    git_output(h, &["-C", &server, "log", "-1", "--format=%s", "trunk"])
}

pub(super) fn dialog(h: &Harness) -> Option<&DialogView> {
    h.see::<Dialog>(&AreaId::Modal)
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
        let done = Phrase::Pushed {
            branch: shown(branch),
            count: 2,
        }
        .to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        press(h, "Ctrl+Shift+K");
        assert_eq!(dialog(h), None);
        assert_eq!(h.notice(), Some((t(UiText::NothingToPush), Tone::Plain)));
    });
}

/// Проект сменили, пока git считал, что отправить: в новом окошко отправки не появляется.
#[test]
fn push_of_the_former_project_is_not_offered() {
    in_both_orders_with_server(|h, _| {
        commit(h, "a.txt", "1\n", "правка");
        let other_root = h.path("другой");
        std::fs::create_dir_all(&other_root).unwrap();
        git(h, &["-C", "другой", "init", "-q"]);
        h.key("Ctrl+Shift+K");
        let push_plan = h.run_works();
        h.exec.set_project(other_root.clone());
        h.finish(push_plan);
        h.settle();
        assert!(dialog(h).is_none());
        h.exec.set_project(h.path(""));
        h.settle();
        press(h, "Ctrl+Shift+K");
        assert!(dialog(h).is_some());
        h.exec.set_project(other_root);
        h.settle();
        assert!(dialog(h).is_none(), "и открытое закрывается");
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
        let new = Phrase::PushNew {
            branch: "feature".into(),
            remote: None,
        };
        assert_eq!(view.text, new.to_string());
        press(h, "Enter");
        assert_eq!(server_subject(h), "начало", "чужая ветка цела");
        let upstream = ["rev-parse", "--abbrev-ref", "feature@{upstream}"];
        assert_eq!(git_output(h, &upstream), "origin/feature");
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
        let done = Phrase::Updated {
            branch: shown(branch),
            count: 1,
        }
        .to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.notice(), Some((t(UiText::NothingToUpdate), Tone::Plain)));
    });
}

/// Метка зовётся как ветка сервера, а короткое имя git читает сначала как метку.
#[test]
fn tag_named_as_the_server_branch_does_not_replace_it() {
    in_both_orders_with_server(|h, colleague| {
        git(h, &["tag", "origin/trunk"]);
        h.open("a.txt", false);
        colleague.push("a.txt", "свежее\n");
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.text("a.txt"), "свежее\n");
        colleague.push("b.txt", "чужое\n");
        commit(h, "a.txt", "своё\n", "своя правка");
        press(h, "Ctrl+Shift+K");
        press(h, "Enter");
        click(h, &TOASTS, UiText::ShowServerCommits);
        let view = dialog(h).expect("коммиты сервера");
        assert_eq!(view.files.len(), 1);
        assert_eq!(view.files[0].name, "правка коллеги");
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
        write_program(&hook, "echo нельзя по пятницам\nexit 1");
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        press(h, "Enter");
        assert!(!h.is_visible(&TOASTS), "предложить нечего");
        let reason = Wording::from(UiText::PushFailed).because(UiText::PushDeclined);
        assert_eq!(h.notice(), Some((&*reason.to_string(), Tone::Error)));
        press(h, "Ctrl+Alt+E");
        let lines = words(h, &OUTPUT).join("\n");
        assert!(lines.contains("нельзя по пятницам"), "{lines}");
        press(h, "Esc");
        assert!(!h.is_visible(&OUTPUT));
        press(h, "Ctrl+Alt+E");
        assert!(h.is_visible(&OUTPUT), "вывод доступен и потом");
    });
}

/// Ответ сервера GitLab со ссылкой на новый запрос.
#[test]
fn link_to_a_new_request_is_offered_after_the_push() {
    in_both_orders_with_server(|h, _| {
        let hook = h.path(".git/server/hooks/post-receive");
        let link = "https://git.x.ru/a/b/-/merge_requests/new?merge_request%5Bsource_branch%5D=c";
        write_program(&hook, &format!("echo \"  {link}\""));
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
        h.git(|git| git.failing = Some("--diff-filter=U"));
        press(h, "Enter");
        h.git(|git| git.failing = None);
        assert_eq!(h.notice(), Some((t(UiText::MergeFailed), Tone::Error)));
        press(h, "Ctrl+Alt+E");
        let lines = words(h, &OUTPUT).join("\n");
        assert!(lines.contains("Automatic merge failed"), "{lines}");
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

/// Ход виден в строке статуса с начала записи. Нажатие на него ничего не делает: отправку
/// останавливает только крестик.
#[test]
fn only_the_cross_stops_the_push() {
    in_both_orders_with_server(|h, _| {
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        h.key("Enter");
        let work = h.works_of(ComponentId::Vcs).first().cloned();
        assert!(work.is_some_and(|work| work.can_stop));
        let label = h.label(&STATUS_AREA, t(UiText::WorkPushing));
        h.click_at(label, Button::Left);
        let work = h.works_of(ComponentId::Vcs).first().cloned();
        assert!(work.is_some_and(|work| work.can_stop));
        let cross = stop_cross(h).expect("у работы под указателем есть крестик");
        h.click_at(cross, Button::Left);
        h.settle();
        assert_eq!(server_subject(h), "начало");
        assert_eq!(h.notice(), Some((t(UiText::OperationStopped), Tone::Plain)));
        assert_eq!(h.shown_work(), None);
    });
}

/// Крестик останавливает показанную работу, а не всякую, которую можно остановить.
#[test]
fn cross_of_another_work_does_not_stop_the_push() {
    in_both_orders_with_server(|h, _| {
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        h.key("Enter");
        let more_important = WorkView {
            rank: WorkRank::Preparing,
            can_stop: true,
            ..own_work(h, UiText::WorkIndexing)
        };
        h.exec
            .send(ObserverProbeMsg::ShowWorks(vec![more_important]));
        let cross = stop_cross(h).expect("крестик чужой работы");
        h.click_at(cross, Button::Left);
        let push = h.works_of(ComponentId::Vcs).first().cloned();
        assert!(push.is_some_and(|work| work.can_stop), "отправка идёт");
        h.exec.send(ObserverProbeMsg::ShowWorks(Vec::new()));
        let cross = stop_cross(h).expect("крестик отправки");
        h.click_at(cross, Button::Left);
        h.settle();
        assert_eq!(server_subject(h), "начало");
    });
}

/// Сервер получил всё: ветка на нём сдвинется, поэтому останавливать отправку поздно.
#[test]
fn sent_push_is_not_stopped() {
    in_both_orders_with_server(|h, _| {
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        h.key("Enter");
        let finished_works = h.run_works();
        h.receive_all();
        let work = h.works_of(ComponentId::Vcs).first().cloned();
        let work = work.expect("итог отправки ещё не пришёл");
        assert_eq!((work.percent, work.can_stop), (Some(100), false));
        assert_eq!(stop_cross(h), None);
        h.exec.send(VcsMsg::StopWrite);
        h.finish(finished_works);
        h.settle();
        assert_eq!(server_subject(h), "правка");
        assert_eq!(h.notice().map(|it| it.1), Some(Tone::Done));
    });
}

/// Загрузка останавливается, и слияние после неё не начинается; само слияние крестика не имеет.
#[test]
fn update_is_stopped_only_while_it_downloads() {
    in_both_orders_with_server(|h, colleague| {
        colleague.push("b.txt", "чужое\n");
        h.key("Ctrl+Alt+U");
        assert_eq!(h.shown_work(), Some(UiText::WorkFetching));
        h.exec.send(VcsMsg::StopWrite);
        assert_eq!(stop_cross(h), None, "второй раз не просят");
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::OperationStopped), Tone::Plain)));
        assert_eq!(h.on_disk("b.txt"), "б\n");
        assert_eq!(git_output(h, &["log", "-1", "--format=%s"]), "начало");

        h.key("Ctrl+Alt+U");
        let finished_works = h.run_works();
        h.receive_all();
        let work = h.works_of(ComponentId::Vcs).first().cloned();
        let work = work.expect("итог слияния ещё не пришёл");
        assert_eq!(work.label, UiText::WorkMerging);
        assert_eq!((work.percent, work.can_stop), (None, false));
        assert_eq!(stop_cross(h), None);
        h.exec.send(VcsMsg::StopWrite);
        h.finish(finished_works);
        h.settle();
        assert_eq!(h.on_disk("b.txt"), "чужое\n");
        assert_eq!(h.notice().map(|it| it.1), Some(Tone::Done));
    });
}

/// Ветку забрали, а записать файлы не вышло: слова git о правах - не отказ сервера.
#[test]
fn refused_change_of_files_is_not_blamed_on_the_server() {
    in_both_orders_with_server(|h, colleague| {
        colleague.push("b.txt", "чужое\n");
        // Отказывает только сдвиг своей ветки, а не загрузка.
        let hook = h.path(".git/hooks/reference-transaction");
        let script = "while read old new name; do case $1:$name in prepared:refs/heads/*) \
                      echo 'b.txt: Permission denied' >&2; exit 1;; esac; done";
        pepe_lib::infra::util::write_program(&hook, script);
        press(h, "Ctrl+Alt+U");
        let refusal = Some((t(UiText::BranchUpdateFailed), Tone::Error));
        assert_eq!(h.notice(), refusal);
        std::fs::remove_file(&hook).unwrap();
        commit(h, "a.txt", "своё\n", "своя правка");
        pepe_lib::infra::util::write_program(&hook, script);
        press(h, "Ctrl+Alt+U");
        press(h, "Enter");
        assert_eq!(h.notice(), Some((t(UiText::MergeFailed), Tone::Error)));
    });
}

/// Закрытие окна ждёт конца слияния и говорит об этом, а загрузку прерывает.
#[test]
fn closing_waits_for_the_merge_and_not_for_the_download() {
    in_both_orders_with_server(|h, colleague| {
        colleague.push("b.txt", "чужое\n");
        h.key("Ctrl+Alt+U");
        let finished_works = h.run_works();
        h.receive_all();
        h.exec.close_requested();
        let text = t(UiText::WindowClosesAfterGit);
        assert_eq!(h.notice(), Some((text, Tone::Plain)));
        assert!(!h.exec.should_close());
        // Действие отменяет закрытие, как и при записи файлов.
        h.key("Down");
        assert_ne!(h.notice().map(|it| it.0), Some(text));
        h.exec.close_requested();
        h.finish(finished_works);
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("b.txt"), "чужое\n");
    });
    // Действие отменило закрытие совсем: команда кончилась, а окно осталось.
    in_both_orders_with_server(|h, colleague| {
        colleague.push("b.txt", "чужое\n");
        h.key("Ctrl+Alt+U");
        let finished_works = h.run_works();
        h.receive_all();
        h.exec.close_requested();
        h.key("Down");
        h.finish(finished_works);
        h.settle();
        assert_eq!(h.on_disk("b.txt"), "чужое\n");
        assert!(!h.exec.should_close());
    });
    in_both_orders_with_server(|h, colleague| {
        colleague.push("b.txt", "чужое\n");
        h.key("Ctrl+Alt+U");
        h.exec.close_requested();
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("b.txt"), "б\n", "слияние не началось");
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
        let waiting = h.path("b.txt");
        h.exec.send(VcsMsg::PullLfs(waiting.clone()));
        assert!(
            h.see::<crate::vcs::view::LfsPull>(&waiting).is_some(),
            "команда ждёт первую"
        );
        h.panic_at(ComponentId::Vcs, ComponentCall::Handle, 0);
        h.key("Ctrl+Alt+A");
        h.assert_panicked();
        h.settle();
        let calls = h.git(|git| git.calls.clone());
        assert!(
            !calls.iter().any(|call| call.contains("lfs fetch")),
            "{calls:?}"
        );
        assert_eq!(server_subject(h), "правка");
        let done = Phrase::Pushed {
            branch: "trunk".into(),
            count: 1,
        };
        assert_eq!(h.notice(), Some((&*done.to_string(), Tone::Done)));
    });
}

#[test]
fn long_output_is_scrolled_and_closed_by_a_press_outside() {
    in_both_orders_with_server(|h, _| {
        let hook = h.path(".git/hooks/pre-push");
        let script = "for i in $(seq 1 60); do echo строка $i; done\nexit 1";
        write_program(&hook, script);
        commit(h, "a.txt", "1\n", "правка");
        press(h, "Ctrl+Shift+K");
        press(h, "Enter");
        press(h, "Ctrl+Alt+E");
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

/// Удалённый зовётся не `origin`: ветку забирают, сливают и отправляют туда, где она есть.
#[test]
fn branch_is_exchanged_with_a_remote_of_any_name() {
    in_both_orders_with_remote("upstream", |h, colleague| {
        colleague.push("b.txt", "свежее\n");
        press(h, "Ctrl+Alt+U");
        assert_eq!(h.on_disk("b.txt"), "свежее\n");
        colleague.push("b.txt", "ещё свежее\n");
        commit(h, "a.txt", "своё\n", "своя правка");
        press(h, "Ctrl+Shift+K");
        assert_eq!(dialog(h).unwrap().text, "trunk → upstream/trunk");
        press(h, "Enter");
        let texts = words(h, &TOASTS).join(" ");
        assert!(texts.contains("upstream/trunk"), "{texts}");
        click(h, &TOASTS, UiText::ShowServerCommits);
        assert_eq!(dialog(h).unwrap().files[0].name, "правка коллеги");
        press(h, "Esc");
        click(h, &TOASTS, UiText::MergeAndPush);
        press(h, "Enter");
        assert!(server_subject(h).starts_with("Merge"));
        assert_eq!(h.on_disk("b.txt"), "ещё свежее\n");
    });
}

/// Новая ветка без пары уходит единственному удалённому и дальше следит за ним.
#[test]
fn new_branch_goes_to_the_only_remote() {
    in_both_orders_with_remote("upstream", |h, _| {
        git(h, &["checkout", "-q", "-b", "feature"]);
        commit(h, "a.txt", "1\n", "правка");
        refresh(h);
        press(h, "Ctrl+Shift+K");
        let view = dialog(h).expect("окошко отправки");
        assert_eq!(view.files.len(), 1, "отправленные коммиты не повторяются");
        press(h, "Enter");
        let upstream = ["rev-parse", "--abbrev-ref", "feature@{upstream}"];
        assert_eq!(git_output(h, &upstream), "upstream/feature");
    });
}

/// Удалённых несколько, и ни один не `origin`: чей это обмен, выбирает человек. У ветки с парой
/// вопроса нет.
#[test]
fn one_of_several_remotes_is_chosen_by_the_user() {
    in_both_orders_with_remote("upstream", |h, _| {
        git(h, &["init", "-q", "--bare", ".git/fork"]);
        let fork = h.path(".git/fork").display().to_string();
        git(h, &["remote", "add", "fork", &fork]);
        git(h, &["checkout", "-q", "-b", "feature"]);
        commit(h, "a.txt", "1\n", "правка");
        refresh(h);
        press(h, "Ctrl+Shift+K");
        assert_eq!(dialog(h), None);
        h.click_label(&MENU, &Phrase::PushToRemote("fork".into()).to_string());
        h.settle();
        let new = Phrase::PushNew {
            branch: "feature".into(),
            remote: Some("fork".into()),
        };
        assert_eq!(dialog(h).unwrap().text, new.to_string());
        press(h, "Enter");
        let subject = ["-C", &fork, "log", "-1", "--format=%s", "feature"];
        assert_eq!(git_output(h, &subject), "правка");
        commit(h, "a.txt", "2\n", "ещё правка");
        refresh(h);
        press(h, "Ctrl+Shift+K");
        assert_eq!(dialog(h).unwrap().text, "feature → fork/feature");
        press(h, "Esc");

        git(h, &["checkout", "-q", "-b", "other"]);
        refresh(h);
        press(h, "Ctrl+Alt+U");
        h.click_label(&MENU, &Phrase::UpdateFrom("upstream".into()).to_string());
        h.settle();
        let missing = Wording::from(UiText::BranchUpdateFailed)
            .because(Phrase::BranchNotOnServer(Some("upstream".into())))
            .to_string();
        assert_eq!(h.notice().map(|(text, _)| text), Some(&*missing));
    });
}
