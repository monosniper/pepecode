//! Сценарии зависимостей в копии просмотра: сервер языка запускается, когда ссылки на них уже стоят,
//! а запущенный раньше - запускается заново.

use pepe_lib::vcs::merge_requests::RECENT_FILE;
use pepe_ui::{
    keys::KeyAction,
    text::{UiText, t},
};

use super::{
    git_freshness::push,
    git_review_session::{close_request, closed_window, open_request},
    harness::Harness,
    vcs::{REQUEST_LINK, review_window},
};
use crate::{
    exec::{
        input::{Action, HitSpot},
        view::{EDITOR, Project},
    },
    registry::default_handler,
    session::msg::SessionMsg,
    status::view::TOASTS_AREA,
};

const LINK: &str = "vendor";

/// Запрос меняет файл, у языка которого есть сервер; сервер уже запущен без зависимостей.
fn both_reviews(scenario: impl Fn(&mut Harness)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let files = &[("a.rs", "fn a() {}\n"), (".gitignore", "vendor\n")];
        let changed = &[("a.rs", "fn b() {}\n")];
        let mut h = review_window(files, changed, is_order_reversed);
        assert_eq!(h.starts().len(), 1);
        h.git(|git| git.dependencies.link = Some(LINK));
        scenario(&mut h);
        h.check();
    }
}

/// Стояла ли ссылка при каждом запуске сервера с прошлого вопроса.
fn served(h: &Harness) -> Vec<bool> {
    h.git(|git| std::mem::take(&mut git.dependencies.served))
}

fn refresh(h: &mut Harness) {
    let action = Action::Key(KeyAction::GitRefreshRequest);
    h.exec
        .send(default_handler(action, HitSpot::Keyboard, EDITOR).unwrap());
    h.settle();
}

#[test]
fn server_starts_after_the_dependencies_are_linked() {
    both_reviews(|h| {
        // Запрос закрыли и открыли из кэша.
        close_request(h);
        served(h);
        open_request(h, REQUEST_LINK);
        assert_eq!(served(h), [true]);
        // Редактор закрыли с открытым запросом и запустили снова.
        std::fs::remove_file(h.path(LINK)).unwrap();
        h.quit();
        h.settle();
        let mut next = closed_window(h);
        next.git(|git| git.dependencies.link = Some(LINK));
        next.begin();
        next.exec.send(SessionMsg::RestoreReview(None));
        next.settle();
        next.wait(1000);
        assert_eq!(next.see::<Project>(&()), Some(&next.path("")));
        assert_eq!(served(&next), [true]);
        next.check();
    });
}

#[test]
fn running_server_is_restarted_when_the_links_have_changed() {
    both_reviews(|h| {
        // Тот же запрос открыт ещё раз.
        open_request(h, REQUEST_LINK);
        assert_eq!(served(h), [true]);
        assert_eq!(h.starts().len(), 2);
        open_request(h, REQUEST_LINK);
        refresh(h);
        assert_eq!(h.starts().len(), 2, "ссылки те же");
        std::fs::remove_file(h.path(LINK)).unwrap();
        refresh(h);
        assert_eq!(served(h), [true]);
        assert_eq!(h.starts().len(), 3);
    });
}

/// Запрос помнится с репозиторием, откуда его скачали: зависимости всё равно берутся из открытого
/// проекта, а новые коммиты скачиваются туда, где лежит копия.
#[test]
fn dependencies_come_from_the_project_and_commits_from_the_repository_of_the_copy() {
    both_reviews(|h| {
        let home = h.state_file("дом");
        close_request(h);
        let recent = std::fs::read_to_string(h.state_file(RECENT_FILE)).unwrap();
        assert!(recent.contains(REQUEST_LINK), "{recent}");
        open_request(h, REQUEST_LINK);
        open_request(h, REQUEST_LINK);
        let projects = h.git(|git| std::mem::take(&mut git.dependencies.projects));
        assert_eq!(projects, vec![home; 3]);
        assert_eq!(h.git(|git| git.refreshed_in.clone()), None, "не просили");
        push(h, &[("b.txt", "б\n")]);
        refresh(h);
        refresh(h);
        assert_eq!(h.git(|git| git.refreshed_in.clone()), Some(h.path("")));
    });
}

/// Новые коммиты показаны по просьбе - кнопкой или из уведомления: ссылки при этом сверены, и сервер
/// запущен заново. До согласия копия прежняя.
#[test]
fn agreed_refresh_links_the_dependencies() {
    for is_by_toast in [false, true] {
        both_reviews(|h| {
            open_request(h, REQUEST_LINK);
            std::fs::remove_file(h.path(LINK)).unwrap();
            served(h);
            push(h, &[("b.txt", "б\n")]);
            refresh(h);
            assert!(served(h).is_empty());
            assert!(!h.path("b.txt").exists() && !h.path(LINK).is_symlink());
            match is_by_toast {
                true => {
                    h.click_label(&TOASTS_AREA, t(UiText::Update));
                    h.settle();
                }
                false => refresh(h),
            }
            assert!(h.path("b.txt").exists());
            assert_eq!(served(h), [true]);
        });
    }
}
