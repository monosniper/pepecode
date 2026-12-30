//! Сценарии запуска: окно, закрытое с открытым запросом на слияние, открывает его снова.

use pepe_lib::{
    session::reviews::{OPEN_REVIEWS_FILE, open_review},
    vcs::merge_requests::{InfoRefusal, RECENT_FILE, RequestInfo},
};
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, t},
};

use super::{
    git_review_session::{
        both_reviews, close_request, closed_window, look, look_around, open, prepared, shown_name,
    },
    harness::Harness,
    vcs::{REQUEST_LINK, git_failure},
};
use crate::{
    exec::view::Project,
    session::{msg::SessionMsg, view::SAVE_INTERVAL},
    status::view::TOASTS_AREA,
    texts::msg::{OpenParams, TextsMsg},
    vcs::view::OpenedRequest,
};

fn quit(h: &mut Harness) {
    h.quit();
    h.settle();
    assert!(h.exec.should_close());
}

/// Запуск командой `pepe` без пути.
fn launch(h: &mut Harness) {
    h.begin();
    h.exec.send(SessionMsg::RestoreReview(None));
    h.settle();
    h.wait(1000);
}

/// Окно, запущенное после закрытого `h`.
fn relaunched(h: &Harness) -> Harness {
    let mut next = closed_window(h);
    launch(&mut next);

    next
}

fn opened_link(h: &Harness) -> Option<String> {
    Some(h.see::<OpenedRequest>(&())?.link.clone())
}

/// Запрос, записанный открытым вместо проекта.
fn remembered(h: &Harness) -> Option<String> {
    let content = std::fs::read(h.state_file(OPEN_REVIEWS_FILE)).unwrap_or_default();

    open_review(&content, &h.state_file("дом")).map(str::to_owned)
}

fn has_token(h: &Harness) {
    h.git(|git| git.info = Ok(Some(RequestInfo::default())));
}

fn check_project(h: &Harness) {
    assert_eq!(h.see::<Project>(&()), Some(&h.state_file("дом")));
    assert_eq!(opened_link(h), None);
}

#[test]
fn request_open_at_exit_returns_at_start() {
    both_reviews(|h| {
        look_around(h);
        let old = look(h);
        quit(h);
        // Возвращённый запрос помнится и без новых действий в окне.
        let mut next = relaunched(h);
        assert_eq!(look(&next), old);
        quit(&mut next);
        let mut last = relaunched(&next);
        assert_eq!(look(&last), old);
        assert_eq!(opened_link(&last).as_deref(), Some(REQUEST_LINK));
        // Закрытый запрос возвращает проект.
        close_request(&mut last);
        quit(&mut last);
        check_project(&relaunched(&last));
        next.check();
        last.check();
    });
}

/// Процесс убили: сеанс записан раньше, и запрос возвращается.
#[test]
fn request_returns_after_a_crash() {
    both_reviews(|h| {
        open(h, "app/a.txt");
        h.advance_and_wake(SAVE_INTERVAL);
        h.settle();
        let next = relaunched(h);
        assert_eq!(opened_link(&next).as_deref(), Some(REQUEST_LINK));
        assert_eq!(shown_name(&next).as_deref(), Some("app/a.txt"));
    });
}

#[test]
fn request_closed_on_the_server_gives_way_to_the_project() {
    both_reviews(|h| {
        quit(h);
        let mut next = closed_window(h);
        has_token(&next);
        next.git(|git| git.is_request_closed = true);
        launch_without_waiting(&mut next);
        check_project(&next);
        let message = Phrase::RequestClosed(prepared(h).number).to_string();
        assert_eq!(next.notice(), Some((&*message, Tone::Plain)));
        assert!(!next.is_visible(&TOASTS_AREA));
        next.check();
        quit(&mut next);
        // Второй раз о нём не говорят.
        let mut last = closed_window(&next);
        launch_without_waiting(&mut last);
        assert_eq!(last.notice(), None);
        check_project(&last);
    });
}

/// То же, что `launch`, но сообщение ещё не погасло.
fn launch_without_waiting(h: &mut Harness) {
    h.begin();
    h.exec.send(SessionMsg::RestoreReview(None));
    h.settle();
}

/// Без связи запрос открывается из кэша, и ни об одном отказе не сказано.
#[test]
fn request_opens_from_the_cache_without_a_network() {
    both_reviews(|h| {
        look_around(h);
        let old = look(h);
        quit(h);
        let mut next = closed_window(h);
        next.git(|git| {
            git.info = Err(InfoRefusal::NoConnection);
            git.prepared = Some(Err(git_failure("нет связи")));
        });
        launch(&mut next);
        assert_eq!(look(&next), old);
        assert_eq!(next.notice(), None);
        assert!(!next.is_visible(&TOASTS_AREA));
        next.check();
    });
}

/// Коммитов запроса в кэше нет: он скачивается, а без связи остаётся проект и видна причина.
#[test]
fn request_lost_from_the_cache_is_downloaded() {
    both_reviews(|h| {
        look_around(h);
        let old = look(h);
        quit(h);
        std::fs::remove_file(h.state_file(RECENT_FILE)).unwrap();
        let mut next = closed_window(h);
        next.git(|git| git.prepared = Some(Err(git_failure("нет связи"))));
        launch(&mut next);
        check_project(&next);
        let (text, tone) = next.notice().expect("сказано почему");
        assert!(text.starts_with(t(UiText::RequestNotOpened)), "{text}");
        assert_eq!(tone, Tone::Error);
        next.check();
        // Это окно ещё не закрыто, и запись прежняя.
        assert_eq!(look(&relaunched(h)), old);
    });
}

/// Открыть просили файл: запроса нет ни в этом окне, ни при следующем запуске.
#[test]
fn named_file_is_opened_without_the_request() {
    both_reviews(|h| {
        quit(h);
        let file = h.state_file("дом").join("файл.txt");
        std::fs::write(&file, "текст\n").unwrap();
        let mut next = closed_window(h);
        next.begin();
        next.exec.send(TextsMsg::Open {
            path: file.clone(),
            at: None,
            params: OpenParams {
                show: true,
                ..OpenParams::default()
            },
        });
        next.settle();
        check_project(&next);
        assert_eq!(next.tabs(), "!*файл.txt|");
        quit(&mut next);
        let last = relaunched(&next);
        check_project(&last);
        assert_eq!(last.tabs(), "!*файл.txt|");
    });
}

#[test]
fn project_closed_without_a_request_opens_as_usual() {
    both_reviews(|h| {
        // Записано сразу, без новых действий в окне.
        assert_eq!(remembered(h).as_deref(), Some(REQUEST_LINK));
        close_request(h);
        assert_eq!(remembered(h), None);
        quit(h);
        let next = relaunched(h);
        check_project(&next);
        assert_eq!(next.notice(), None);
        let is_asked = next.git(|git| git.calls.contains(&"state 4812".into()));
        assert!(!is_asked, "о закрытом запросе не спрашивают");
    });
}

/// Перезапущенное окно получает свой запрос ссылкой, что бы ни записали другие окна проекта.
#[test]
fn restarted_window_returns_its_own_request() {
    both_reviews(|h| {
        look_around(h);
        let old = look(h);
        quit(h);
        let mut other = closed_window(h);
        other.begin();
        quit(&mut other);
        assert_eq!(remembered(h), None, "последним закрыли окно проекта");
        let mut next = closed_window(h);
        next.begin();
        let link = Some(REQUEST_LINK.to_owned());
        next.exec.send(SessionMsg::RestoreReview(link));
        next.settle();
        next.wait(1000);
        assert_eq!(look(&next), old);
        next.check();
    });
}

/// Из двух окон одного проекта помнится то, которое закрыли последним, даже если перед выходом в
/// нём ничего не меняли.
#[test]
fn last_closed_window_of_the_project_is_remembered() {
    both_reviews(|h| {
        let mut other = closed_window(h);
        other.begin();
        other.resize(1000.0, 700.0);
        other.advance_and_wake(SAVE_INTERVAL);
        other.settle();
        quit(h);
        assert_eq!(remembered(h).as_deref(), Some(REQUEST_LINK));
        quit(&mut other);
        assert_eq!(remembered(h), None);
    });
}

/// Окно закрыли раньше, чем запрос успел открыться: он откроется в следующий раз.
#[test]
fn request_is_remembered_while_it_is_opening() {
    both_reviews(|h| {
        quit(h);
        let mut next = closed_window(h);
        next.begin();
        next.exec.send(SessionMsg::RestoreReview(None));
        // Ссылка прочитана, а ответа сервера ещё нет.
        let answers = next.run_works();
        next.finish(answers);
        next.run_works();
        next.quit();
        let written = next.run_works();
        next.finish(written);
        assert!(next.exec.should_close());
        assert_eq!(opened_link(&next), None);
        assert_eq!(remembered(&next).as_deref(), Some(REQUEST_LINK));
    });
}
