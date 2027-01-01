//! Сценарии действий с ветками: новая ветка, переключение с правками, переименование, удаление,
//! слияние, меню ветки и метки на кнопке.

use pepe_lib::infra::util::write_program;
use pepe_ui::{
    draw::parts::{BranchFormSpot, Tone},
    text::{Phrase, UiText, shown, t},
};

use super::{
    git_remote::in_both_orders_with_server,
    harness::Harness,
    status::stop_cross,
    vcs::{both_repo, git, git_output, press, refresh, spinner_turns, text_color, words},
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, HitSpot},
        panic_injection,
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    layout::view::WINDOW_BACKGROUND,
    popup::view::{Dialog, OpenMenu},
    status::view::SPINNER_INTERVAL,
    vcs::msg::VcsMsg,
};

const BRANCHES: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InputLine,
};
const FORM: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Modal,
};
const TOASTS: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Toasts,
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

fn branch(h: &Harness) -> String {
    git_output(h, &["branch", "--show-current"])
}

fn click(h: &mut Harness, area: &AreaKey, label: &str) {
    h.click_label(area, label);
    h.settle();
}

/// Набирает в окошке веток `text` и нажимает Enter.
fn choose(h: &mut Harness, text: &str) {
    press(h, "Ctrl+Shift+B");
    h.type_in(text);
    press(h, "Enter");
}

/// Открывает меню ветки `name` стрелкой вправо и выбирает в нём `item`.
fn choose_in_menu(h: &mut Harness, name: &str, item: &str) {
    press(h, "Ctrl+Shift+B");
    h.type_in(name);
    press(h, "Right");
    click(h, &MENU, item);
}

fn commit(h: &Harness, name: &str, text: &str, message: &str) {
    std::fs::write(h.path(name), text).unwrap();
    git(h, &["commit", "-q", "-am", message]);
}

#[test]
fn new_branch_starts_from_the_current_one_and_keeps_the_edits() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, t(UiText::NewBranchItem));
        let texts = words(h, &FORM);
        assert!(texts.contains(&"trunk".into()), "{texts:?}");
        assert!(
            texts.contains(&Phrase::EditsStay(1).to_string()),
            "{texts:?}"
        );
        press(h, "Enter");
        assert!(h.is_visible(&FORM), "без имени ветку не создать");
        h.type_in("feature/x");
        press(h, "Enter");
        assert_eq!(branch(h), "feature/x");
        assert_eq!(h.on_disk("a.txt"), "правка\n");
        let done = Phrase::BranchIs("feature/x".into()).to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        assert!(words(h, &WINDOW_BACKGROUND).contains(&"feature/x".into()));
    });
}

#[test]
fn bad_name_is_told_and_spaces_are_replaced() {
    both_repo(FILES, |h| {
        choose(h, t(UiText::NewBranchItem));
        // Замену принимает и Enter: следующий создал бы ветку.
        for by_key in [true, false] {
            press(h, "Ctrl+A");
            h.type_in("новая ветка");
            assert!(words(h, &FORM).join(" ").contains("Пробел"));
            match by_key {
                true => press(h, "Enter"),
                false => click(h, &FORM, t(UiText::ReplaceSpaces)),
            }
            assert!(words(h, &FORM).contains(&"новая-ветка".into()));
            assert_eq!(branch(h), "trunk");
        }
        press(h, "Ctrl+A");
        h.type_in("trunk");
        assert!(words(h, &FORM).join(" ").contains(t(UiText::BranchTaken)));
        press(h, "Esc");
        assert!(!h.is_visible(&FORM));
        assert_eq!(
            git_output(h, &["branch", "--format=%(refname:short)"]),
            "trunk"
        );
    });
}

/// Флажок снят: ветка заведена, а открыта прежняя.
#[test]
fn branch_can_be_created_without_switching() {
    both_repo(FILES, |h| {
        choose(h, t(UiText::NewBranchItem));
        h.type_in("later");
        press(h, "Tab");
        press(h, "Space");
        press(h, "Enter");
        assert_eq!(branch(h), "trunk");
        assert!(git_output(h, &["branch"]).contains("later"));
    });
}

/// Копия репозитория на "сервере", где основная ветка ушла вперёд.
fn add_server(h: &Harness) {
    add_remote(h, "origin");
}

/// То же, а удалённый зовётся `remote`.
fn add_remote(h: &Harness, remote: &str) {
    let server = h.path(".git/server").display().to_string();
    git(h, &["branch", "main"]);
    git(h, &["init", "-q", "--bare", "-b", "main", ".git/server"]);
    git(h, &["remote", "add", remote, &server]);
    git(h, &["push", "-q", remote, "main", "trunk"]);
    git(h, &["fetch", "-q", remote]);
    git(h, &["checkout", "-q", "main"]);
    commit(h, "b.txt", "свежее\n", "свежий коммит");
    git(h, &["push", "-q", remote, "main"]);
    git(h, &["checkout", "-q", "trunk"]);
    git(h, &["branch", "-q", "-D", "main"]);
    // О новом коммите локально ещё не знают.
    git(
        h,
        &[
            "update-ref",
            &format!("refs/remotes/{remote}/main"),
            "trunk",
        ],
    );
}

#[test]
fn new_branch_from_main_takes_it_fresh_from_the_server() {
    both_repo(FILES, |h| {
        add_server(h);
        refresh(h);
        choose(h, t(UiText::NewBranchItem));
        click(h, &FORM, "trunk");
        assert!(h.see::<OpenMenu>(&()).is_some());
        click(h, &MENU, "origin/main");
        h.type_in("fresh");
        press(h, "Enter");
        assert_eq!(branch(h), "fresh");
        assert_eq!(h.on_disk("b.txt"), "свежее\n");
        let upstream = git_output(
            h,
            &["config", "--default", "", "--get", "branch.fresh.merge"],
        );
        assert_eq!(upstream, "", "за основной веткой новая не следит");
    });
}

#[test]
fn edits_are_carried_to_another_branch() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "dev");
        let dialog = h.see::<Dialog>(&AreaId::Modal).unwrap();
        assert_eq!(dialog.title, Phrase::SwitchTitle("dev".into()).to_string());
        assert_eq!((&*dialog.name, &*dialog.files[0].name), ("trunk", "a.txt"));
        press(h, "Esc");
        assert_eq!(branch(h), "trunk");
        choose(h, "dev");
        press(h, "Enter");
        assert_eq!((&*branch(h), &*h.on_disk("a.txt")), ("dev", "правка\n"));
    });
}

/// Оставленные на ветке правки возвращаются вместе с ней: и в индекс, и новые файлы.
#[test]
fn edits_left_on_a_branch_come_back_with_it() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        git(h, &["add", "a.txt"]);
        std::fs::write(h.path("b.txt"), "ещё правка\n").unwrap();
        std::fs::write(h.path("новый.txt"), "н\n").unwrap();
        refresh(h);
        choose(h, "dev");
        click(h, &MODAL, t(UiText::LeaveOnBranch));
        assert_eq!((&*branch(h), &*h.on_disk("a.txt")), ("dev", FILES[0].1));
        assert!(!h.path("новый.txt").exists());
        assert!(git_output(h, &["stash", "list"]).contains("pepe: trunk"));
        // Чужая запись stash с похожей подписью не мешает.
        std::fs::write(h.path("a.txt"), "чужое\n").unwrap();
        git(h, &["stash", "push", "-q", "-m", "pepe: trunk"]);
        refresh(h);
        choose(h, "trunk");
        assert_eq!(h.on_disk("a.txt"), "правка\n");
        assert_eq!(h.on_disk("b.txt"), "ещё правка\n");
        assert_eq!(h.on_disk("новый.txt"), "н\n");
        let status = git_output(h, &["status", "--short", "a.txt", "b.txt"]);
        assert_eq!(status, "M  a.txt\n M b.txt");
        let done = Phrase::BranchWithEdits("trunk".into()).to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        assert_eq!(git_output(h, &["stash", "list"]).lines().count(), 1);
    });
}

/// Ветку уже сменили, но хук переключения отказал: правки прежней ветки на новую не ложатся, и
/// сказано, где они ждут.
#[test]
fn edits_wait_for_their_branch_when_the_switch_ends_with_a_refusal() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        let hook = h.path(".git/hooks/post-checkout");
        pepe_lib::infra::util::write_program(&hook, "echo отказ хука >&2; exit 1");
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "dev");
        click(h, &MODAL, t(UiText::LeaveOnBranch));
        assert_eq!((&*branch(h), &*h.on_disk("a.txt")), ("dev", FILES[0].1));
        assert!(git_output(h, &["stash", "list"]).contains("pepe: trunk"));
        let (text, tone) = h.notice().expect("сказано, где правки");
        assert!(text.contains(t(UiText::SwitchFailed)), "{text}");
        assert!(text.contains("stash@{0}"), "{text}");
        assert_eq!(tone, Tone::Error);
        std::fs::remove_file(hook).unwrap();
        refresh(h);
        choose(h, "trunk");
        assert_eq!(h.on_disk("a.txt"), "правка\n");
    });
}

/// Переключиться не вышло, ветка прежняя: оставленные на ней правки сразу возвращаются.
#[test]
fn edits_come_back_at_once_when_the_branch_is_not_left() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "dev");
        git(h, &["branch", "-D", "dev"]);
        click(h, &MODAL, t(UiText::LeaveOnBranch));
        assert_eq!((&*branch(h), &*h.on_disk("a.txt")), ("trunk", "правка\n"));
        assert_eq!(git_output(h, &["stash", "list"]), "");
        assert_eq!(h.notice(), Some((t(UiText::SwitchFailed), Tone::Error)));
    });
}

/// Клавиша Enter стоит в меню ветки у того, что она делает в списке: у переключения, а когда ветку
/// выбирают для слияния, - у него.
#[test]
fn menu_names_enter_at_what_it_does() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        refresh(h);
        let merge = Phrase::MergeInto("dev".into()).to_string();
        for (is_for_merge, expected) in [(false, t(UiText::SwitchItem)), (true, &*merge)] {
            press(h, "Ctrl+Shift+B");
            if is_for_merge {
                click(h, &BRANCHES, t(UiText::MergeItem));
            }
            h.type_in("dev");
            press(h, "Right");
            let menu = h.see::<OpenMenu>(&()).expect("меню ветки");
            let with_enter = menu.items.iter().filter(|item| item.key.is_some());
            let texts: Vec<&str> = with_enter.map(|item| item.text.as_str()).collect();
            assert_eq!(texts, [expected]);
            for _ in 0..3 {
                press(h, "Esc");
            }
        }
    });
}

/// Правки мешают переключению: git отказывает, правки и ветка на месте.
/// Правки не вернулись: подсказка называет их запись, а не верхнюю.
#[test]
fn waiting_edits_are_named_by_their_stash() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "dev");
        click(h, &MODAL, t(UiText::LeaveOnBranch));
        commit(h, "a.txt", "другое\n", "другое");
        git(h, &["branch", "-f", "trunk", "dev"]);
        std::fs::write(h.path("b.txt"), "чужое\n").unwrap();
        git(h, &["stash", "push", "-q", "-m", "своя запись"]);
        refresh(h);
        choose(h, "trunk");
        let (text, _) = h.notice().expect("сказано, где правки");
        assert!(text.contains("stash@{1}"), "{text}");
    });
}

#[test]
fn refused_switch_keeps_everything() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "dev"]);
        commit(h, "a.txt", "на dev\n", "dev");
        git(h, &["checkout", "-q", "trunk"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "dev");
        press(h, "Enter");
        assert_eq!((&*branch(h), &*h.on_disk("a.txt")), ("trunk", "правка\n"));
        assert_eq!(h.notice(), Some((t(UiText::SwitchFailed), Tone::Error)));
        // Оставить на ветке можно: правки уходят с дороги и возвращаются.
        choose(h, "dev");
        click(h, &MODAL, t(UiText::LeaveOnBranch));
        assert_eq!(h.on_disk("a.txt"), "на dev\n");
        let tone = h.notice().map(|(_, tone)| tone);
        assert_eq!(tone, Some(Tone::Done), "прошлый отказ больше не нужен");
        choose(h, "trunk");
        assert_eq!(h.on_disk("a.txt"), "правка\n");
    });
}

const REQUESTS: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Requests,
};

/// Заголовок говорит, что идёт переключение на `name`, и ни ветку, ни запрос выбрать нельзя.
fn assert_switching(h: &mut Harness, name: &str) {
    let title = words(h, &WINDOW_BACKGROUND);
    assert!(title.contains(&name.into()), "{title:?}");
    assert!(!title.contains(&"trunk".into()), "{title:?}");
    let turns = spinner_turns(h, &WINDOW_BACKGROUND);
    assert_eq!(turns.len(), 1, "{turns:?}");
    for label in [name, t(UiText::OpenRequest)] {
        assert_eq!(
            text_color(h, &WINDOW_BACKGROUND, label),
            Some(h.exec.views().style().theme.disabled),
            "{label}"
        );
        h.exec.move_pointer(h.label(&WINDOW_BACKGROUND, label));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default, "{label}");
        h.click_label(&WINDOW_BACKGROUND, label);
        assert!(!h.is_visible(&BRANCHES) && !h.is_visible(&REQUESTS));
    }
    for keys in ["Ctrl+Shift+B", "Ctrl+Shift+M"] {
        h.key(keys);
        assert!(!h.is_visible(&BRANCHES) && !h.is_visible(&REQUESTS));
    }
    h.advance_and_wake(SPINNER_INTERVAL);
    assert_ne!(spinner_turns(h, &WINDOW_BACKGROUND), turns, "вращается");
}

/// Ветка открыта, и всё снова нажимается.
fn assert_switched(h: &mut Harness, name: &str) {
    let title = words(h, &WINDOW_BACKGROUND);
    assert!(title.contains(&name.into()), "{title:?}");
    assert!(spinner_turns(h, &WINDOW_BACKGROUND).is_empty());
    for (label, area) in [(name, BRANCHES), (t(UiText::OpenRequest), REQUESTS)] {
        assert_eq!(
            text_color(h, &WINDOW_BACKGROUND, label),
            Some(h.exec.views().style().theme.muted)
        );
        h.click_label(&WINDOW_BACKGROUND, label);
        assert!(h.is_visible(&area), "{label}");
        press(h, "Esc");
    }
}

/// Доводит начатое до конца по одному кругу и проверяет, что прежней ветки в заголовке нет ни в
/// одном из них.
fn settle_without(h: &mut Harness, old_name: &str) {
    while spinner_turns(h, &WINDOW_BACKGROUND).len() == 1 {
        let finished_works = h.run_works();
        assert!(!finished_works.is_empty(), "переключение не кончается");
        h.finish(finished_works);
        h.receive_all();
        let title = words(h, &WINDOW_BACKGROUND);
        assert!(!title.contains(&old_name.into()), "{title:?}");
    }
    h.settle();
}

/// Переключение видно в заголовке сразу после выбора ветки и до ответа git о том, какая открыта.
#[test]
fn switch_is_shown_in_the_title_at_once() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        refresh(h);
        press(h, "Ctrl+Shift+B");
        h.type_in("dev");
        h.key("Enter");
        assert_switching(h, "dev");
        settle_without(h, "trunk");
        assert_eq!(branch(h), "dev");
        assert_switched(h, "dev");
    });
}

/// То же, когда правки остаются на прежней ветке: до ответа на вопрос о них ветка прежняя.
#[test]
fn switch_with_left_edits_is_shown_until_the_end() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "dev");
        assert!(words(h, &WINDOW_BACKGROUND).contains(&"trunk".into()));
        assert!(spinner_turns(h, &WINDOW_BACKGROUND).is_empty());
        h.click_label(&MODAL, t(UiText::LeaveOnBranch));
        assert_switching(h, "dev");
        settle_without(h, "trunk");
        assert_eq!((&*branch(h), &*h.on_disk("a.txt")), ("dev", FILES[0].1));
        assert_switched(h, "dev");
    });
}

/// Вопрос о правках относится к ветке своего проекта: с другим проектом он закрывается.
#[test]
fn question_about_edits_goes_away_with_its_project() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        let other_root = h.path("другой");
        std::fs::create_dir_all(&other_root).unwrap();
        git(h, &["-C", "другой", "init", "-q"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "dev");
        assert!(h.is_visible(&MODAL));
        h.exec.set_project(other_root);
        h.settle();
        assert!(!h.is_visible(&MODAL));
    });
}

/// Git отказал: в заголовке снова прежняя ветка, и выбирать можно.
#[test]
fn refused_switch_returns_the_title() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "dev"]);
        commit(h, "a.txt", "на dev\n", "dev");
        git(h, &["checkout", "-q", "trunk"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "dev");
        h.key("Enter");
        assert_switching(h, "dev");
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::SwitchFailed), Tone::Error)));
        assert_switched(h, "trunk");
    });
}

/// Новая ветка, на которую сразу переключаются, видна так же.
#[test]
fn creation_with_a_switch_is_shown_in_the_title() {
    both_repo(FILES, |h| {
        choose(h, t(UiText::NewBranchItem));
        h.type_in("fresh");
        h.key("Enter");
        assert_switching(h, "fresh");
        h.settle();
        assert_eq!(branch(h), "fresh");
        assert_switched(h, "fresh");
    });
}

/// Переключение не останавливается, даже пока загружает ветку с сервера: ни крестиком, которого у
/// него нет, ни закрытием окна, которое ждёт его конца.
#[test]
fn switch_is_not_stopped_while_it_downloads() {
    let from_server = |h: &mut Harness| {
        press(h, "Ctrl+Shift+B");
        h.type_in("far");
        h.key("Enter");
    };
    let new_from_main = |h: &mut Harness| {
        choose(h, t(UiText::NewBranchItem));
        click(h, &FORM, "trunk");
        click(h, &MENU, "origin/main");
        h.type_in("fresh");
        h.key("Enter");
    };
    for name in ["far", "fresh"] {
        both_repo(FILES, |h| {
            add_server(h);
            git(h, &["push", "-q", "origin", "trunk:far"]);
            refresh(h);
            match name {
                "far" => from_server(h),
                _ => new_from_main(h),
            }
            assert_eq!(h.shown_work(), Some(UiText::WorkFetching));
            assert_switching(h, name);
            let work = h.works_of(ComponentId::Vcs).first().cloned();
            assert!(work.is_some_and(|work| !work.can_stop));
            assert_eq!(stop_cross(h), None);
            h.exec.send(VcsMsg::StopWrite);
            h.exec.close_requested();
            let text = t(UiText::WindowClosesAfterGit);
            assert_eq!(h.notice(), Some((text, Tone::Plain)));
            assert!(!h.exec.should_close());
            h.settle();
            assert_eq!(branch(h), name);
            assert!(h.exec.should_close());
        });
    }
}

/// Обновление ветки, начатое посреди переключения, перемотало бы другую ветку: его не будет.
#[test]
fn branch_is_not_updated_in_the_middle_of_a_switch() {
    both_repo(FILES, |h| {
        add_server(h);
        git(h, &["branch", "dev"]);
        refresh(h);
        press(h, "Ctrl+Shift+B");
        h.type_in("dev");
        h.key("Enter");
        h.git(|git| git.calls.clear());
        h.exec.send(VcsMsg::Update);
        h.settle();
        assert_eq!(branch(h), "dev");
        let calls = h.git(|git| git.calls.clone());
        assert!(!calls.iter().any(|it| it.starts_with("fetch")), "{calls:?}");
    });
}

/// Паника посреди переключения: команда доходит до конца, а заголовок называет открытую ветку.
#[test]
fn title_survives_a_panic_during_the_switch() {
    let (mut checkpoint, mut checked_count) = (0, 0);
    let mut has_panicked = true;
    while has_panicked {
        has_panicked = false;
        assert!(checkpoint < 100, "переключение не кончается");
        both_repo(FILES, |h| {
            git(h, &["branch", "dev"]);
            refresh(h);
            press(h, "Ctrl+Shift+B");
            h.type_in("dev");
            h.key("Enter");
            h.panic_at(ComponentId::Vcs, ComponentCall::Handle, checkpoint);
            let finished_works = h.run_works();
            h.finish(finished_works);
            has_panicked |= panic_injection::pending().is_none();
            panic_injection::inject(None);
            h.settle();
            assert_eq!(branch(h), "dev", "{checkpoint}");
            // Сам итог команды потерян: для очереди она ещё идёт.
            if h.works_of(ComponentId::Vcs).is_empty() {
                assert_switched(h, "dev");
                checked_count += 1;
            }
        });
        checkpoint += 1;
    }
    assert!(checked_count > 10, "{checked_count} из {checkpoint}");
}

#[test]
fn branch_is_renamed_from_its_menu() {
    both_repo(FILES, |h| {
        git(h, &["branch", "old"]);
        refresh(h);
        choose_in_menu(h, "old", t(UiText::RenameItem));
        h.type_in("new");
        press(h, "Enter");
        let branches = git_output(h, &["branch", "--format=%(refname:short)"]);
        assert_eq!(branches, "new\ntrunk");
    });
}

/// Оставленные правки находят ветку и под новым именем, а чужие записи `git stash` остаются на своих
/// местах. Запись бывает и верхней, и под чужой.
#[test]
fn edits_left_on_a_branch_follow_its_new_name() {
    for has_other_stash in [false, true] {
        both_repo(FILES, |h| {
            git(h, &["checkout", "-q", "-b", "work/old"]);
            std::fs::write(h.path("a.txt"), "правка\n").unwrap();
            git(h, &["add", "a.txt"]);
            std::fs::write(h.path("b.txt"), "ещё правка\n").unwrap();
            std::fs::write(h.path("новый.txt"), "н\n").unwrap();
            refresh(h);
            choose(h, "trunk");
            click(h, &MODAL, t(UiText::LeaveOnBranch));
            assert_eq!(h.on_disk("a.txt"), FILES[0].1);
            if has_other_stash {
                std::fs::write(h.path("a.txt"), "чужое\n").unwrap();
                git(h, &["stash", "push", "-q", "-m", "своя запись"]);
            }
            refresh(h);
            choose_in_menu(h, "work/old", t(UiText::RenameItem));
            press(h, "Ctrl+A");
            h.type_in("new");
            press(h, "Enter");
            let done = Phrase::BranchIs("new".into()).to_string();
            assert_eq!(h.notice(), Some((&*done, Tone::Done)));
            choose(h, "new");
            assert_eq!(branch(h), "new");
            assert_eq!(h.on_disk("a.txt"), "правка\n");
            assert_eq!(h.on_disk("b.txt"), "ещё правка\n");
            assert_eq!(h.on_disk("новый.txt"), "н\n");
            let status = git_output(h, &["status", "--short", "a.txt", "b.txt"]);
            assert_eq!(status, "M  a.txt\n M b.txt");
            let stashes = git_output(h, &["stash", "list"]);
            assert_eq!(stashes.lines().count(), usize::from(has_other_stash));
            assert!(!stashes.contains("pepe"), "{stashes}");
        });
    }
}

/// О правках, которые ждут ветку, сказано до её удаления. Они остаются в `git stash`, а на новую
/// ветку с тем же именем не ложатся.
#[test]
fn edits_left_on_a_branch_are_told_before_it_is_deleted() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "old"]);
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        choose(h, "trunk");
        click(h, &MODAL, t(UiText::LeaveOnBranch));
        refresh(h);
        choose_in_menu(h, "old", t(UiText::Delete));
        let dialog = h.see::<Dialog>(&AreaId::Modal).expect("вопрос о правках");
        let edits = Phrase::EditsOutliveBranch("old".into()).to_string();
        assert_eq!(dialog.text, edits);
        press(h, "Esc");
        assert!(git_output(h, &["branch"]).contains("old"));
        choose_in_menu(h, "old", t(UiText::Delete));
        click(h, &MODAL, t(UiText::Delete));
        assert!(!git_output(h, &["branch"]).contains("old"));
        git(h, &["branch", "old"]);
        refresh(h);
        choose(h, "old");
        assert_eq!((&*branch(h), &*h.on_disk("a.txt")), ("old", FILES[0].1));
        let kept = git_output(h, &["stash", "show", "-p", "stash@{0}"]);
        assert!(kept.contains("+правка"), "{kept}");
    });
}

/// Пока окошко об удалении открыто, на ветке появился коммит: она остаётся.
#[test]
fn branch_that_moved_under_the_question_is_kept() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "alone"]);
        commit(h, "a.txt", "1\n", "один");
        git(h, &["checkout", "-q", "trunk"]);
        refresh(h);
        choose_in_menu(h, "alone", t(UiText::Delete));
        assert!(h.see::<Dialog>(&AreaId::Modal).is_some());
        git(h, &["checkout", "-q", "alone"]);
        commit(h, "a.txt", "2\n", "два");
        git(h, &["checkout", "-q", "trunk"]);
        click(h, &MODAL, t(UiText::Delete));
        assert!(git_output(h, &["branch"]).contains("alone"));
        let (text, tone) = h.notice().expect("сказано, почему ветка осталась");
        assert!(text.contains(t(UiText::BranchMoved)), "{text}");
        assert_eq!(tone, Tone::Error);
    });
}

#[test]
fn unmerged_branch_is_deleted_only_after_consent() {
    both_repo(FILES, |h| {
        git(h, &["branch", "merged"]);
        git(h, &["checkout", "-q", "-b", "alone"]);
        commit(h, "a.txt", "1\n", "один");
        commit(h, "a.txt", "2\n", "два");
        let hash = git_output(h, &["rev-parse", "--short", "HEAD"]);
        git(h, &["checkout", "-q", "trunk"]);
        refresh(h);
        choose_in_menu(h, "merged", t(UiText::Delete));
        assert_eq!(h.title(), None, "терять нечего: спрашивать не о чем");
        assert!(!git_output(h, &["branch"]).contains("merged"));
        choose_in_menu(h, "alone", t(UiText::Delete));
        let dialog = h.see::<Dialog>(&AreaId::Modal).unwrap();
        let name = &"alone";
        assert_eq!(
            dialog.text,
            Phrase::OnlyHere {
                name: shown(name),
                count: 2
            }
            .to_string()
        );
        press(h, "Enter");
        assert!(
            git_output(h, &["branch"]).contains("alone"),
            "сначала выбрана отмена"
        );
        choose_in_menu(h, "alone", t(UiText::Delete));
        click(h, &MODAL, t(UiText::Delete));
        assert!(!git_output(h, &["branch"]).contains("alone"));
        assert!(h.notice().is_some_and(|(text, _)| text.contains(&hash)));
    });
}

/// Две ветки на одном коммите удалили подряд: вторая ждала очереди и стала единственной с ним.
#[test]
fn last_branch_with_its_commits_is_kept() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "alone"]);
        commit(h, "a.txt", "1\n", "один");
        git(h, &["branch", "twin"]);
        git(h, &["checkout", "-q", "trunk"]);
        refresh(h);
        press(h, "Ctrl+Shift+B");
        h.type_in("alone");
        press(h, "Right");
        h.click_label(&MENU, t(UiText::Delete));
        let checked_deletion = h.run_works();
        h.finish(checked_deletion);
        git(h, &["branch", "-D", "twin"]);
        h.settle();
        assert!(git_output(h, &["branch"]).contains("alone"));
        let reason = t(UiText::BranchBecameTheOnlyOne);
        assert!(h.notice().is_some_and(|(text, _)| text.contains(reason)));
    });
}

/// Проверка перед удалением относится к ветке своего проекта: в другом такая же остаётся.
#[test]
fn deletion_is_not_carried_to_another_project() {
    both_repo(FILES, |h| {
        git(h, &["branch", "лишняя"]);
        let other_root = h.path("другой");
        git(h, &["clone", "-q", ".", "другой"]);
        git(h, &["-C", "другой", "branch", "лишняя"]);
        refresh(h);
        press(h, "Ctrl+Shift+B");
        h.type_in("лишняя");
        press(h, "Right");
        h.click_label(&MENU, t(UiText::Delete));
        let checked_deletion = h.run_works();
        assert!(!checked_deletion.is_empty(), "проверка началась");
        h.exec.set_project(other_root);
        h.finish(checked_deletion);
        h.settle();
        for project in [".", "другой"] {
            let branches = git_output(h, &["-C", project, "branch"]);
            assert!(branches.contains("лишняя"), "{project}: {branches}");
        }
    });
}

/// Защищённую ветку не переименовать и не удалить, а открытую - не удалить.
#[test]
fn menu_offers_only_what_is_allowed() {
    both_repo(FILES, |h| {
        git(h, &["branch", "main"]);
        refresh(h);
        let items = |h: &mut Harness, name: &str| {
            press(h, "Ctrl+Shift+B");
            h.type_in(name);
            press(h, "Right");
            let menu = h.see::<OpenMenu>(&()).unwrap();
            let texts: Vec<String> = menu.texts().iter().map(|it| (*it).to_owned()).collect();
            press(h, "Esc");
            press(h, "Esc");

            texts
        };
        let main = items(h, "main");
        assert!(!main.contains(&t(UiText::Delete).into()), "{main:?}");
        assert!(!main.contains(&t(UiText::RenameItem).into()), "{main:?}");
        assert!(main.contains(&t(UiText::SwitchItem).into()), "{main:?}");
        let current = items(h, "trunk");
        assert!(!current.contains(&t(UiText::Delete).into()), "{current:?}");
        assert!(
            current.contains(&t(UiText::RenameItem).into()),
            "{current:?}"
        );
    });
}

#[test]
fn branch_is_merged_into_the_current_one() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "dev"]);
        commit(h, "a.txt", "с dev\n", "dev");
        git(h, &["checkout", "-q", "trunk"]);
        refresh(h);
        // Через действие: сначала выбирают "Слить", потом ветку; текущей в списке нет.
        choose(h, t(UiText::MergeItem));
        let texts = words(h, &BRANCHES);
        assert!(!texts.contains(&"trunk".into()), "{texts:?}");
        h.type_in("dev");
        press(h, "Enter");
        assert_eq!(h.on_disk("a.txt"), "с dev\n");
        assert_eq!(h.notice(), Some((t(UiText::MergeDone), Tone::Done)));
    });
}

/// Своя ветка отстала от сервера: в списке слияния есть и она, и та, что на сервере.
#[test]
fn server_branch_is_merged_even_if_there_is_a_local_one() {
    in_both_orders_with_server(|h, colleague| {
        git(h, &["checkout", "-q", "-b", "feature"]);
        colleague.push("b.txt", "чужое\n");
        git(h, &["fetch", "-q"]);
        refresh(h);
        choose(h, t(UiText::MergeItem));
        h.type_in("trunk");
        let texts = words(h, &BRANCHES);
        assert!(texts.contains(&"origin · 1".into()), "{texts:?}");
        press(h, "Down");
        press(h, "Down");
        press(h, "Enter");
        assert_eq!(h.on_disk("b.txt"), "чужое\n");
        // Переключаются по-прежнему только на свою.
        press(h, "Ctrl+Shift+B");
        h.type_in("trunk");
        assert!(!words(h, &BRANCHES).contains(&"origin · 1".into()));
    });
}

/// Тег с именем ветки сливаться вместо неё не должен.
#[test]
fn branch_is_merged_even_when_a_tag_has_its_name() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "dev"]);
        commit(h, "a.txt", "с dev\n", "dev");
        git(h, &["checkout", "-q", "trunk"]);
        git(h, &["tag", "dev", "trunk"]);
        commit(h, "b.txt", "своё\n", "своё");
        refresh(h);
        choose(h, t(UiText::MergeItem));
        h.type_in("dev");
        press(h, "Enter");
        assert_eq!(h.on_disk("a.txt"), "с dev\n");
        assert_eq!(
            git_output(h, &["log", "-1", "--format=%s"]),
            "Merge branch 'dev'"
        );
    });
}

/// Git не ответил об общем предке: сравнение не выдаёт всю ветку за новую, а говорит об отказе.
#[test]
fn unknown_ancestor_is_not_a_missing_one() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "--orphan", "чужая"]);
        commit(h, "a.txt", "с нуля\n", "начало чужой");
        git(h, &["checkout", "-q", "trunk"]);
        refresh(h);
        let tabs = h.tabs();
        h.git(|git| git.failing = Some("merge-base"));
        choose_in_menu(h, "чужая", t(UiText::CompareItem));
        assert_eq!(h.notice().map(|(_, tone)| tone), Some(Tone::Error));
        assert_eq!(h.tabs(), tabs);
        h.git(|git| git.failing = None);
        choose_in_menu(h, "чужая", t(UiText::CompareItem));
        assert_ne!(h.tabs(), tabs, "общего предка нет: сравнение показано");
    });
}

/// Проект сменили, пока сравнивалась ветка прежнего: в новом ничего не открывается, а в окошке нет
/// веток прежнего и до ответа git.
#[test]
fn branches_of_the_former_project_are_forgotten() {
    both_repo(FILES, |h| {
        git(h, &["branch", "прежняя"]);
        refresh(h);
        let other_root = h.path("другой");
        std::fs::create_dir_all(&other_root).unwrap();
        git(h, &["-C", "другой", "init", "-q"]);
        press(h, "Ctrl+Shift+B");
        h.type_in("прежняя");
        press(h, "Right");
        h.click_label(&MENU, t(UiText::CompareItem));
        let finished_works = h.run_works();
        assert!(!finished_works.is_empty(), "сравнение началось");
        h.key("Esc");
        h.exec.set_project(other_root);
        h.key("Ctrl+Shift+B");
        assert!(!words(h, &BRANCHES).contains(&"прежняя".into()));
        h.key("Esc");
        let tabs = h.tabs();
        h.finish(finished_works);
        h.settle();
        assert_eq!(h.tabs(), tabs);
    });
}

#[test]
fn button_shows_the_distance_and_the_merge() {
    both_repo(FILES, |h| {
        add_server(h);
        git(h, &["branch", "-q", "--set-upstream-to=origin/trunk"]);
        commit(h, "a.txt", "1\n", "правка");
        refresh(h);
        let title = words(h, &WINDOW_BACKGROUND);
        assert!(title.contains(&"↑1".into()), "{title:?}");
        git(h, &["checkout", "-q", "-b", "dev", "HEAD~1"]);
        commit(h, "a.txt", "2\n", "другая");
        git(h, &["checkout", "-q", "trunk"]);
        refresh(h);
        choose_in_menu(h, "dev", &Phrase::MergeInto("dev".into()).to_string());
        let title = words(h, &WINDOW_BACKGROUND);
        assert!(title.contains(&t(UiText::MergingMark).into()), "{title:?}");
        assert!(h.is_visible(&TOASTS), "конфликт назван");
    });
}

/// Удалённый зовётся не `origin`: окошко веток называет его, а основная ветка берётся с него.
#[test]
fn remote_of_any_name_gives_its_branches_and_the_main_one() {
    both_repo(FILES, |h| {
        add_remote(h, "upstream");
        // О новом удалённом окошко узнаёт, когда уже открыто.
        press(h, "Ctrl+Shift+B");
        let texts = words(h, &BRANCHES);
        assert!(texts.contains(&"upstream · 1".into()), "{texts:?}");
        assert!(texts.contains(&Phrase::FetchFrom("upstream".into()).to_string()));
        press(h, "Esc");
        choose(h, t(UiText::NewBranchItem));
        click(h, &FORM, "trunk");
        click(h, &MENU, "upstream/main");
        h.type_in("fresh");
        press(h, "Enter");
        assert_eq!(branch(h), "fresh");
        assert_eq!(h.on_disk("b.txt"), "свежее\n");
    });
}

#[test]
fn fetch_brings_new_branches_of_the_server() {
    both_repo(FILES, |h| {
        add_server(h);
        refresh(h);
        choose(h, &Phrase::FetchFrom("origin".into()).to_string());
        assert_eq!(
            h.notice(),
            Some((&*Phrase::Fetched(None).to_string(), Tone::Done))
        );
        assert_eq!(
            git_output(h, &["log", "-1", "--format=%s", "origin/main"]),
            "свежий коммит"
        );
    });
}

/// Все части окошка новой ветки нажимаются там, где нарисованы.
#[test]
fn parts_of_the_form_are_pressed_by_the_pointer() {
    both_repo(FILES, |h| {
        choose(h, t(UiText::NewBranchItem));
        for (label, expected) in [
            (t(UiText::SwitchToNew), BranchFormSpot::Check),
            (t(UiText::CreateButton), BranchFormSpot::Accept),
            ("trunk", BranchFormSpot::Base),
            (t(UiText::Cancel), BranchFormSpot::Cancel),
        ] {
            let at = h.label(&FORM, label);
            h.exec.move_pointer(at);
            let target = h.see::<PointerTarget>(&()).unwrap();
            let spot = target.hovered.as_ref().map(|(_, spot)| *spot);
            assert_eq!(spot, Some(HitSpot::BranchForm(expected)), "{label}");
        }
        click(h, &FORM, t(UiText::Cancel));
        assert!(!h.is_visible(&FORM));
    });
}

/// Стрелка у строки и правая кнопка открывают то же меню, что клавиша.
#[test]
fn menu_opens_from_the_row() {
    both_repo(FILES, |h| {
        git(h, &["branch", "dev"]);
        refresh(h);
        press(h, "Ctrl+Shift+B");
        let row = h.label(&BRANCHES, "dev");
        h.click_at(row, Button::Right);
        h.settle();
        assert!(h.see::<OpenMenu>(&()).is_some());
        press(h, "Esc");
        assert!(h.is_visible(&BRANCHES), "окошко веток осталось");
        let place = crate::exec::place_of(&h.exec, &BRANCHES).unwrap();
        let arrow = Point {
            x: place.x + place.width - 14.0,
            y: row.y,
        };
        h.click_at(arrow, Button::Left);
        h.settle();
        assert!(h.see::<OpenMenu>(&()).is_some());
    });
}

/// Вопрос о файле пропускает щелчки к окошку веток: ветка выбрана, но с несохранённым текстом на
/// неё не перейти.
#[test]
fn branch_is_clicked_under_the_disk_question() {
    both_repo(FILES, |h| {
        git(h, &["branch", "другая"]);
        refresh(h);
        h.open("a.txt", false);
        h.type_in("правка");
        h.rewrite("a.txt", "снаружи\n");
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!(h.questions(), 1);
        press(h, "Ctrl+Shift+B");
        click(h, &BRANCHES, "другая");
        assert!(!h.is_visible(&BRANCHES));
        assert_eq!(branch(h), "trunk");
        let save = Phrase::SaveBeforeBranch("Ctrl+S".into()).to_string();
        assert_eq!(h.notice().map(|(text, _)| text), Some(&*save));
    });
}

/// Прежние версии git называли в подписи записи только последнюю часть имени ветки.
#[test]
fn edits_of_a_branch_with_a_folder_are_found_under_an_old_title() {
    both_repo(FILES, |h| {
        git(h, &["branch", "feature/x"]);
        for (text, message) in [
            ("правка\n", "On x: pepe: feature/x"),
            ("чужое\n", "On x: pepe: other/x"),
        ] {
            std::fs::write(h.path("a.txt"), text).unwrap();
            let stash = git_output(h, &["stash", "create"]);
            git(h, &["stash", "store", "-m", message, &stash]);
            git(h, &["checkout", "-q", "a.txt"]);
        }
        refresh(h);
        choose(h, "feature/x");
        assert_eq!(branch(h), "feature/x");
        assert_eq!(h.on_disk("a.txt"), "правка\n");
        assert_eq!(git_output(h, &["stash", "list"]).lines().count(), 1);
    });
}

/// Слияние своих веток к серверу не обращается: слова хука о правах - не отказ сервера.
#[test]
fn local_merge_is_never_refused_by_the_server() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "dev"]);
        commit(h, "a.txt", "другое\n", "другое");
        git(h, &["checkout", "-q", "trunk"]);
        commit(h, "b.txt", "своё\n", "своё");
        let hook = h.path(".git/hooks/pre-merge-commit");
        write_program(&hook, "echo 'log.txt: Permission denied' >&2\nexit 1");
        refresh(h);
        choose_in_menu(h, "dev", &Phrase::MergeInto("dev".into()).to_string());
        assert_eq!(h.notice(), Some((t(UiText::MergeFailed), Tone::Error)));
    });
}

/// Git не ответил, какой в ветке коммит: показан его отказ, а не "ветка не получена".
#[test]
fn refusal_to_name_the_commit_is_not_a_missing_branch() {
    both_repo(FILES, |h| {
        git(h, &["branch", "вторая"]);
        refresh(h);
        h.git(|git| git.failing = Some("rev-parse"));
        choose_in_menu(h, "вторая", t(UiText::CompareItem));
        let refusal = Phrase::ProgramFailed("git".into()).to_string();
        assert_eq!(h.notice(), Some((&*refusal, Tone::Error)));
    });
}
