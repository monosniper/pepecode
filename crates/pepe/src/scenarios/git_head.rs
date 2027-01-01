//! Сценарии сдвига HEAD: серверы языка узнают о неоткрытых файлах, которые сменились на диске
//! вместе с веткой.

use super::{harness::Harness, vcs::git};
use crate::vcs::view::STATUS_DELAY;

const FILES: &[(&str, &str)] = &[("a.rs", "a\n"), ("b.rs", "b\n"), ("d.rs", "d\n")];

/// Окно проекта `FILES` на ветке `trunk`. В ветке `другая` правлены `a.rs` и `b.rs`, добавлен
/// `c.rs` и удалён `d.rs`.
fn repo_with_branch(is_order_reversed: bool) -> Harness {
    let mut h = Harness::not_started(FILES, is_order_reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    git(&h, &["checkout", "-q", "-b", "другая"]);
    h.rewrite("a.rs", "a2\n");
    h.rewrite("b.rs", "b2\n");
    h.rewrite("c.rs", "c\n");
    std::fs::remove_file(h.path("d.rs")).unwrap();
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "ветка"]);
    git(&h, &["checkout", "-q", "trunk"]);
    h.begin();

    h
}

fn both_orders(scenario: impl Fn(&mut Harness)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = repo_with_branch(is_order_reversed);
        h.open("a.rs", false);
        h.settle();
        h.take_notices();
        scenario(&mut h);
        h.check();
    }
}

/// Ветку сменили в терминале: об этом говорит только каталог `.git`.
fn switch_in_terminal(h: &mut Harness) {
    git(h, &["checkout", "-q", "другая"]);
    h.watched(&[".git/HEAD"]);
    h.settle();
    h.advance_and_wake(STATUS_DELAY);
    h.settle();
}

/// Уведомления о файлах на диске; уведомления об открытых текстах пишутся строчными.
fn watched_notices(h: &Harness) -> Vec<String> {
    let mut notices = h.take_notices();
    notices.retain(|it| it.starts_with(char::is_uppercase));
    notices.sort();

    notices
}

#[test]
fn closed_files_changed_by_the_branch_are_sent_to_the_server() {
    both_orders(|h| {
        switch_in_terminal(h);
        let notices = watched_notices(h);
        for notice in ["Changed b.rs", "Created c.rs", "Deleted d.rs"] {
            assert!(notices.contains(&notice.into()), "{notices:?}");
        }
        assert!(head_comparison(h).is_some());
    });
}

/// Команда git, которая сравнивала прежний HEAD с новым.
fn head_comparison(h: &Harness) -> Option<String> {
    let calls = h.git(|git| git.calls.clone());

    (calls.into_iter()).find(|call| call.starts_with("diff ") && call.contains(" --name-status"))
}

/// Открытый файл сервер получает текстом, а не уведомлением о диске.
#[test]
fn open_file_changed_by_the_branch_is_not_sent_as_watched() {
    both_orders(|h| {
        switch_in_terminal(h);
        let notices = watched_notices(h);
        assert!(notices.contains(&"Changed b.rs".into()), "{notices:?}");
        assert!(!notices.contains(&"Changed a.rs".into()), "{notices:?}");
    });
}

/// Первый HEAD другого проекта не сравнивается с HEAD прежнего, даже если история у них общая.
#[test]
fn first_head_of_another_project_sends_nothing() {
    both_orders(|h| {
        git(h, &["clone", "-q", ".", "другой"]);
        git(h, &["-C", "другой", "checkout", "-q", "другая"]);
        h.git(|git| git.calls.clear());
        h.exec.set_project(h.path("другой"));
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert_eq!(head_comparison(h), None);
        assert_eq!(watched_notices(h), Vec::<String>::new());
    });
}
