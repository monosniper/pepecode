//! Сценарии свежести открытого запроса: новые коммиты на сервере, пока запрос смотрят.

use std::path::PathBuf;

use pepe_lib::vcs::merge_requests::{InfoRefusal, PreparedRequest, RequestInfo};
use pepe_ui::{
    draw::parts::{ToastSpot, Tone},
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::{
    harness::Harness,
    vcs::{git_command, review_window, words},
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Action, Button, HitSpot},
        panic_injection, place_of,
        view::{AreaKey, EDITOR, Point, PointerTarget},
        work::FinishedWork,
    },
    files::view::{PANEL, panel_list_area},
    layout::view::WINDOW_BACKGROUND,
    registry::default_handler,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Viewport},
    },
    vcs::view::{OpenedRequest, REQUEST_CHECK_INTERVAL, TOASTS_AREA},
};

const LIST: AreaKey = panel_list_area(ComponentId::Vcs);
const NUMBER: u64 = 4812;

/// Строки "строка 0" ... "строка 99".
fn long_text() -> String {
    (0..100).map(|line| format!("строка {line}\n")).collect()
}

/// Файл запроса: сменились все строки, поэтому свёрнутого в нём нет.
fn changed_text() -> String {
    long_text().replace("строка", "линия")
}

fn both_reviews(mut scenario: impl FnMut(&mut Harness)) {
    let (old, new) = (long_text(), changed_text());
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let files = &[("a.txt", &*old), ("b.txt", "б\n")];
        let mut h = review_window(files, &[("a.txt", &new)], is_order_reversed);
        h.resize(1200.0, 800.0);
        h.settle();
        h.git(|git| git.calls.clear());
        scenario(&mut h);
        h.check();
    }
}

fn prepared(h: &Harness) -> PreparedRequest {
    h.git(|git| git.prepared.clone()).unwrap().unwrap()
}

fn set_prepared(h: &Harness, request: PreparedRequest) {
    h.git(|git| git.prepared = Some(Ok(request)));
}

/// Добавляет в запрос на сервере коммит с файлами `files`; копия просмотра не меняется.
fn push(h: &Harness, files: &[(&str, &str)]) {
    let server: PathBuf = h.state_file("сервер");
    let run = |directory: &PathBuf, arguments: &[&str]| {
        let output = git_command(directory, arguments).output().unwrap();
        assert!(output.status.success(), "{arguments:?}: {output:?}");

        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let request = prepared(h);
    if !server.exists() {
        let path = server.to_string_lossy();
        let add = ["worktree", "add", "-q", "--detach", &path, &request.head];
        run(&h.path(""), &add);
    }
    for (name, text) in files {
        std::fs::write(server.join(name), text).unwrap();
    }
    run(&server, &["add", "-A"]);
    run(&server, &["commit", "-q", "--allow-empty", "-m", "ещё"]);
    let head = run(&server, &["rev-parse", "HEAD"]);
    set_prepared(h, PreparedRequest { head, ..request });
}

fn calls(h: &Harness, name: &str) -> usize {
    let call = format!("{name} {NUMBER}");

    h.git(|git| git.calls.iter().filter(|it| **it == call).count())
}

fn wait_for_check(h: &mut Harness) {
    h.advance_and_wake(REQUEST_CHECK_INTERVAL);
    h.settle();
}

fn return_to_window(h: &mut Harness) {
    h.return_to_window();
    h.settle();
}

fn refresh_by_command(h: &mut Harness) {
    let action = Action::Key(KeyAction::GitRefreshRequest);
    h.exec
        .send(default_handler(action, HitSpot::Keyboard, EDITOR).unwrap());
}

/// Закрывает единственное уведомление крестиком в его правом верхнем углу.
fn close_toast(h: &mut Harness) {
    let rect = place_of(&h.exec, &TOASTS_AREA).unwrap();
    let points = (0..60).flat_map(|x| (0..60).map(move |y| (f64::from(x), f64::from(y))));
    for (x, y) in points.step_by(7) {
        let at = Point {
            x: rect.x + rect.width - x,
            y: rect.y + y,
        };
        h.exec.move_pointer(at);
        let target = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
        if target.is_some_and(|(_, spot)| spot == HitSpot::Toast(0, ToastSpot::Close)) {
            return h.click_at(at, Button::Left);
        }
    }
    panic!("крестика нет");
}

fn new_commits(count: usize) -> String {
    let number = NUMBER;

    Phrase::NewCommits { number, count }.to_string()
}

fn is_told(h: &Harness, count: usize) -> bool {
    words(h, &TOASTS_AREA).contains(&new_commits(count))
}

/// Новые коммиты названы, но не показаны, пока не попросят. После "Обновить" курсор и прокрутка
/// открытого файла остаются на месте.
#[test]
fn new_commits_are_shown_only_when_asked() {
    both_reviews(|h| {
        h.exec.send(TextsMsg::MoveCaret {
            path: h.path("a.txt"),
            at: (50, 3).into(),
            cause: JumpCause::Jump,
        });
        h.settle();
        h.wait(1000);
        let old = h.text("a.txt");
        let new = old.replace("линия 90\n", "строка 90\nещё строка\n");
        push(h, &[("b.txt", "в\n")]);
        push(h, &[("a.txt", &new), ("c.txt", "новый\n")]);
        return_to_window(h);
        let toast = words(h, &TOASTS_AREA);
        assert!(toast.contains(&new_commits(2)), "{toast:?}");
        let is_author = |it: &String| it.starts_with("Мария Котова, ") && it.contains(".11.2023");
        assert!(toast.iter().any(is_author), "{toast:?}");
        assert_eq!(h.text("a.txt"), old);
        assert!(!words(h, &LIST).contains(&"c.txt".into()));
        assert!(!h.path("c.txt").exists());

        let place = |h: &Harness| {
            let path = h.path("a.txt");
            let caret = h.see::<Caret>(&path).unwrap().position;
            let rows = &h.see::<Viewport>(&path).unwrap().rows;

            (caret, rows[0].line, rows[0].top)
        };
        let old_place = place(h);
        assert!(old_place.1 > 0, "текст прокручен");
        h.click_label(&TOASTS_AREA, t(UiText::Update));
        assert_eq!(h.query_works(), [UiText::WorkViewing]);
        h.settle();
        assert_eq!(h.text("a.txt"), new);
        assert_eq!(place(h), old_place);
        assert!(!h.is_visible(&TOASTS_AREA));
        let files = words(h, &LIST);
        for name in ["a.txt", "b.txt", "c.txt"] {
            assert!(files.contains(&name.into()), "{name}: {files:?}");
        }
        h.click_label(&PANEL, t(UiText::RequestCommits));
        h.settle();
        let commits = words(h, &LIST);
        assert_eq!(commits.iter().filter(|it| *it == "ещё").count(), 2);
        wait_for_check(h);
        assert!(!h.is_visible(&TOASTS_AREA));
    });
}

/// Та же голова: скачивать и говорить нечего. Проверка одна на возврат в окно и одна на срок.
#[test]
fn unchanged_request_is_only_asked_for_its_head() {
    both_reviews(|h| {
        return_to_window(h);
        assert_eq!(calls(h, "head"), 1);
        h.advance_and_wake(REQUEST_CHECK_INTERVAL / 2);
        h.settle();
        assert_eq!(calls(h, "head"), 1, "срок не вышел");
        h.advance_and_wake(REQUEST_CHECK_INTERVAL / 2);
        h.settle();
        assert_eq!(calls(h, "head"), 2);
        wait_for_check(h);
        assert_eq!(calls(h, "head"), 3);
        assert_eq!(calls(h, "prepare"), 0);
        assert!(!h.is_visible(&TOASTS_AREA));
        assert_eq!(h.notice(), None);
    });
}

#[test]
fn window_without_focus_does_not_ask_the_server() {
    both_reviews(|h| {
        push(h, &[("b.txt", "в\n")]);
        h.focus_window(false);
        for _ in 0..3 {
            wait_for_check(h);
        }
        assert_eq!(calls(h, "head"), 0);
        h.focus_window(true);
        h.settle();
        assert_eq!(calls(h, "head"), 1);
        assert!(is_told(h, 1));
    });
}

/// Без открытого запроса сервер не спрашивают.
#[test]
fn closed_request_is_not_checked() {
    both_reviews(|h| {
        push(h, &[("b.txt", "в\n")]);
        return_to_window(h);
        assert!(is_told(h, 1));
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        assert!(!h.is_visible(&TOASTS_AREA));
        h.git(|git| git.calls.clear());
        return_to_window(h);
        wait_for_check(h);
        refresh_by_command(h);
        h.settle();
        assert_eq!((calls(h, "head"), calls(h, "prepare")), (0, 0));
    });
}

/// Запрос закрыли, пока он обновлялся: об отказе говорить уже не о чем.
#[test]
fn refresh_of_a_closed_request_is_forgotten() {
    both_reviews(|h| {
        h.git(|git| git.prepared = Some(Err("нет связи".into())));
        refresh_by_command(h);
        let works = h.run_works();
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        h.finish(works);
        h.settle();
        assert!(h.see::<OpenedRequest>(&()).is_none());
        assert!(!h.is_visible(&TOASTS_AREA));
    });
}

/// Пока сервер не ответил, второй раз его не спрашивают.
#[test]
fn checks_go_one_at_a_time() {
    both_reviews(|h| {
        h.return_to_window();
        let works = h.run_works();
        assert_eq!(calls(h, "head"), 1);
        return_to_window(h);
        h.advance_and_wake(REQUEST_CHECK_INTERVAL);
        h.settle();
        assert_eq!(calls(h, "head"), 1);
        h.finish(works);
        h.settle();
        wait_for_check(h);
        assert_eq!(calls(h, "head"), 2);
    });
}

/// Без связи - ни уведомления, ни сообщения, а следующая проверка идёт своим чередом.
#[test]
fn lost_connection_is_silent() {
    both_reviews(|h| {
        push(h, &[("b.txt", "в\n")]);
        let info = h.git(|git| std::mem::replace(&mut git.info, Err(InfoRefusal::NoConnection)));
        return_to_window(h);
        wait_for_check(h);
        assert_eq!((calls(h, "head"), calls(h, "prepare")), (2, 0));
        // Связь пропала, когда голова уже известна.
        h.git(|git| git.info = info);
        h.return_to_window();
        let works = h.run_works();
        let request = prepared(h);
        h.git(|git| git.prepared = Some(Err("ssh: Could not resolve hostname h".into())));
        h.finish(works);
        h.settle();
        assert_eq!(calls(h, "prepare"), 1);
        assert!(!h.is_visible(&TOASTS_AREA));
        assert_eq!(h.notice(), None);
        set_prepared(h, request);
        wait_for_check(h);
        assert!(is_told(h, 1));
    });
}

/// Закрытое уведомление об одних и тех же коммитах не возвращается, а о следующих - появляется.
#[test]
fn dismissed_notice_waits_for_the_next_commit() {
    both_reviews(|h| {
        push(h, &[("b.txt", "в\n")]);
        return_to_window(h);
        assert!(is_told(h, 1));
        close_toast(h);
        h.settle();
        assert!(!h.is_visible(&TOASTS_AREA));
        wait_for_check(h);
        assert!(!h.is_visible(&TOASTS_AREA));
        assert_eq!(calls(h, "prepare"), 1, "второй раз не скачано");
        push(h, &[("b.txt", "г\n")]);
        wait_for_check(h);
        assert!(is_told(h, 2));
    });
}

/// Новые коммиты с сервера убрали: уведомление о них пропадает.
#[test]
fn withdrawn_commits_are_no_longer_told_about() {
    both_reviews(|h| {
        let opened = prepared(h);
        push(h, &[("b.txt", "в\n")]);
        return_to_window(h);
        assert!(is_told(h, 1));
        set_prepared(h, opened);
        wait_for_check(h);
        assert!(!h.is_visible(&TOASTS_AREA));
    });
}

/// Из запроса убрали коммит: новых нет, но показано уже не то, что на сервере.
#[test]
fn dropped_commits_are_told_about_without_a_count() {
    both_reviews(|h| {
        let opened = prepared(h);
        push(h, &[("b.txt", "в\n")]);
        refresh_by_command(h);
        h.settle();
        assert!(h.text("b.txt") == "<закрыт>" && words(h, &LIST).contains(&"b.txt".into()));
        set_prepared(h, opened);
        return_to_window(h);
        assert!(is_told(h, 0), "{:?}", words(h, &TOASTS_AREA));
        h.click_label(&TOASTS_AREA, t(UiText::Update));
        h.settle();
        assert!(!words(h, &LIST).contains(&"b.txt".into()));
    });
}

/// Название сменили на сервере: оно обновляется само, файлы при этом не читаются.
#[test]
fn fresh_title_is_shown_by_the_check() {
    both_reviews(|h| {
        let info = RequestInfo {
            title: "Отзыв ключей".into(),
            ..prepared(h).info
        };
        h.git(|git| git.info = Ok(Some(info)));
        return_to_window(h);
        let title = words(h, &WINDOW_BACKGROUND);
        assert!(title.contains(&"Отзыв ключей".into()), "{title:?}");
        assert_eq!(calls(h, "prepare"), 0);
    });
}

/// "Обновить MR" показывает новое сразу, а если нового нет, говорит об этом.
#[test]
fn request_is_refreshed_by_the_command() {
    both_reviews(|h| {
        refresh_by_command(h);
        assert_eq!(h.query_works(), [UiText::WorkViewing]);
        h.settle();
        let nothing_new = Phrase::RequestIsFresh(NUMBER).to_string();
        assert_eq!(h.notice(), Some((&*nothing_new, Tone::Plain)));
        push(h, &[("b.txt", "в\n")]);
        refresh_by_command(h);
        h.settle();
        assert!(words(h, &LIST).contains(&"b.txt".into()));
        assert!(!h.is_visible(&TOASTS_AREA));
    });
}

/// Просьба обновить, пока новые коммиты ещё скачиваются, ждёт конца скачивания: двух сразу нет.
#[test]
fn refresh_waits_for_the_running_download() {
    both_reviews(|h| {
        push(h, &[("b.txt", "в\n")]);
        h.return_to_window();
        let mut download: Vec<FinishedWork> = Vec::new();
        while calls(h, "prepare") == 0 {
            h.finish(download);
            h.receive_all();
            download = h.run_works();
        }
        refresh_by_command(h);
        assert_eq!(h.query_works(), [UiText::WorkViewing]);
        h.run_works();
        assert_eq!(calls(h, "prepare"), 1);
        h.finish(download);
        h.settle();
        assert_eq!(calls(h, "prepare"), 2);
        assert!(words(h, &LIST).contains(&"b.txt".into()));
        assert!(!h.is_visible(&TOASTS_AREA));
    });
}

/// Отказ обновить по просьбе виден, запрос остаётся прежним, а о новых коммитах скажут снова.
#[test]
fn failed_refresh_is_explained() {
    both_reviews(|h| {
        push(h, &[("b.txt", "в\n")]);
        return_to_window(h);
        let request = prepared(h);
        h.git(|git| git.prepared = Some(Err("нет связи".into())));
        h.click_label(&TOASTS_AREA, t(UiText::Update));
        h.settle();
        let toast = words(h, &TOASTS_AREA);
        for text in [t(UiText::RequestNotRefreshed), "нет связи"] {
            assert!(toast.contains(&text.into()), "{toast:?}");
        }
        assert!(!words(h, &LIST).contains(&"b.txt".into()));
        set_prepared(h, request);
        wait_for_check(h);
        assert!(is_told(h, 1));
        h.click_label(&TOASTS_AREA, t(UiText::Update));
        h.settle();
        assert!(!h.is_visible(&TOASTS_AREA));
    });
}

/// После сброса компонента проверки продолжаются.
#[test]
fn checks_go_on_after_a_panic() {
    both_reviews(|h| {
        h.return_to_window();
        let works = h.run_works();
        h.panic_at(ComponentId::Vcs, ComponentCall::Handle, 0);
        h.finish(works);
        panic_injection::inject(None);
        h.settle();
        push(h, &[("b.txt", "в\n")]);
        wait_for_check(h);
        assert!(is_told(h, 1));
        assert_eq!(h.see::<OpenedRequest>(&()).unwrap().number, NUMBER);
    });
}

/// Паника в любом месте, где показывается свежее состояние: запрос обновлён или следующая проверка
/// предложит обновить его снова.
#[test]
fn panic_while_refreshing_is_mended_by_the_next_check() {
    let mut checkpoint = 0;
    let mut has_panicked = true;
    while has_panicked {
        assert!(checkpoint < 100, "обновление не кончается");
        both_reviews(|h| {
            push(h, &[("b.txt", "в\n")]);
            refresh_by_command(h);
            let works = h.run_works();
            h.panic_at(ComponentId::Vcs, ComponentCall::Handle, checkpoint);
            h.finish(works);
            has_panicked = panic_injection::pending().is_none();
            panic_injection::inject(None);
            h.settle();
            wait_for_check(h);
            if is_told(h, 1) {
                h.click_label(&TOASTS_AREA, t(UiText::Update));
                h.settle();
            }
            let files = &h.see::<OpenedRequest>(&()).unwrap().files;
            let has_new_file = files.iter().any(|it| it.file.path == "b.txt");
            assert!(has_new_file, "{checkpoint}: {files:?}");
            assert!(!is_told(h, 1), "{checkpoint}");
        });
        checkpoint += 1;
    }
    assert!(checkpoint > 3, "{checkpoint}");
}
