//! Сценарии возврата к запросу на слияние: вкладки, места, развёрнутое и панель такие, какими их
//! оставили.

use std::path::PathBuf;

use pepe_lib::{session::reviews::REVIEWS_FILE, vcs::merge_requests::PreparedRequest};
use pepe_ui::text::{Phrase, UiText, t};

use super::{
    harness::Harness,
    vcs::{REQUEST_LINK, git, git_command, git_failure, press, review_window, words},
};
use crate::{
    exec::{
        ComponentId,
        view::{AreaKey, Project},
    },
    files::view::{ExpandedFolders, PANEL, TREE, panel_list_area},
    layout::view::WINDOW_BACKGROUND,
    panes::view::ShownFiles,
    session::view::SAVE_INTERVAL,
    status::view::TOASTS_AREA,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, LineGaps, Viewport},
    },
};

const LIST: AreaKey = panel_list_area(ComponentId::Vcs);
const OTHER_LINK: &str = "https://git.example.ru/core/app/-/merge_requests/77";

fn long_text() -> String {
    (0..100).map(|line| format!("строка {line}\n")).collect()
}

/// Прежний текст, где сменились строки 20, 50 и 80.
fn changed_text(old: &str) -> String {
    [20, 50, 80].iter().fold(old.to_owned(), |text, line| {
        text.replace(&format!("строка {line}\n"), &format!("линия {line}\n"))
    })
}

/// Запрос меняет `app/a.txt`, `lib/b.txt` и `z.txt`, а `docs/e.txt` не трогает.
pub(super) fn both_reviews(scenario: impl Fn(&mut Harness)) {
    let old = long_text();
    let new = changed_text(&old);
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let files = &[
            ("app/a.txt", &*old),
            ("docs/e.txt", "е\n"),
            ("lib/b.txt", "б\n"),
            ("z.txt", "я\n"),
        ];
        let changed = &[("app/a.txt", &*new), ("lib/b.txt", "в\n"), ("z.txt", "ю\n")];
        let mut h = review_window(files, changed, is_order_reversed);
        h.resize(1200.0, 800.0);
        h.settle();
        scenario(&mut h);
        h.check();
    }
}

/// Файл `name` в открытом каталоге: копия просмотра бывает и не каталогом сценария.
fn path(h: &Harness, name: &str) -> PathBuf {
    h.see::<Project>(&()).unwrap().join(name)
}

pub(super) fn open(h: &mut Harness, name: &str) {
    h.exec.send(TextsMsg::Open {
        path: path(h, name),
        at: None,
        params: crate::texts::msg::OpenParams {
            show: true,
            cause: JumpCause::Jump,
            ..Default::default()
        },
    });
    h.settle();
}

pub(super) fn shown_name(h: &Harness) -> Option<String> {
    let shown_path = h.see::<ShownFiles>(&())?.active()?.clone();

    Some(shown_path.strip_prefix(path(h, "")).ok()?.to_str()?.into())
}

fn code(h: &Harness, name: &str) -> Vec<String> {
    let area = crate::panes::view::text_area(path(h, name));

    words(h, &area)
}

/// Свёрнутые строки `app/a.txt`: видимая перед ними и последняя скрытая.
fn folds(h: &Harness) -> Vec<(usize, usize)> {
    let id = (ComponentId::Changes, path(h, "app/a.txt"));

    h.see::<LineGaps>(&id).unwrap().folds.clone()
}

fn label(count: usize) -> String {
    Phrase::UnchangedLines(count).to_string()
}

/// Курсор и верхняя видимая строка.
fn place(h: &Harness, name: &str) -> (usize, usize, i32) {
    let path = path(h, name);
    let caret = h.see::<Caret>(&path).unwrap().position.line;
    let row = &h.see::<Viewport>(&path).unwrap().rows[0];

    (caret, row.line, row.top)
}

pub(super) fn close_request(h: &mut Harness) {
    h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
    h.settle();
    assert_eq!(h.see::<Project>(&()), Some(&h.state_file("дом")));
}

pub(super) fn open_request(h: &mut Harness, link: &str) {
    press(h, "Ctrl+Shift+M");
    h.type_in(link);
    h.settle();
    press(h, "Enter");
    h.settle();
    h.wait(1000);
}

pub(super) fn prepared(h: &Harness) -> PreparedRequest {
    h.git(|git| git.prepared.clone()).unwrap().unwrap()
}

/// Исполняет git в каталоге `name` состояния: это рабочая копия того же репозитория.
fn run(h: &Harness, name: &str, arguments: &[&str]) -> String {
    let output = git_command(&h.state_file(name), arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");

    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Рабочая копия `name` на ревизии `revision`.
fn add_worktree(h: &Harness, name: &str, revision: &str) -> PathBuf {
    let worktree = h.state_file(name);
    let place = worktree.to_string_lossy();
    git(h, &["worktree", "add", "-q", "--detach", &place, revision]);

    worktree
}

/// Коммит поверх `parent`, где файлы заменены на `files`, а `deleted` удалены.
fn commit(h: &Harness, parent: &str, files: &[(&str, &str)], deleted: &[&str]) -> String {
    let server = h.state_file("сервер");
    match server.exists() {
        true => _ = run(h, "сервер", &["checkout", "-q", "--detach", parent]),
        false => _ = add_worktree(h, "сервер", parent),
    }
    for (name, text) in files {
        std::fs::write(server.join(name), text).unwrap();
    }
    for name in deleted {
        std::fs::remove_file(server.join(name)).unwrap();
    }
    run(h, "сервер", &["add", "-A"]);
    run(h, "сервер", &["commit", "-q", "-m", "ещё"]);

    run(h, "сервер", &["rev-parse", "HEAD"])
}

fn set_prepared(h: &Harness, request: PreparedRequest) {
    h.git(|git| git.prepared = Some(Ok(request)));
}

/// Открывает вкладки, разворачивает строки 24-46 в `app/a.txt`, ставит в нём курсор и прокрутку,
/// сворачивает `lib` в списке файлов и раскрывает `docs` в дереве.
pub(super) fn look_around(h: &mut Harness) {
    open(h, "docs/e.txt");
    h.click_label(&TREE, "docs");
    h.settle();
    h.click_label(&PANEL, t(UiText::RequestChanges));
    h.settle();
    h.click_label(&LIST, "lib");
    h.settle();
    open(h, "app/a.txt");
    let area = crate::panes::view::text_area(path(h, "app/a.txt"));
    h.click_label(&area, &label(23));
    h.settle();
    h.exec.send(TextsMsg::MoveCaret {
        path: path(h, "app/a.txt"),
        at: (49, 2).into(),
        cause: JumpCause::Jump,
    });
    h.settle();
    h.wait(1000);
}

pub(super) type Look = (
    String,
    Option<String>,
    (usize, usize, i32),
    Vec<String>,
    Vec<String>,
    Vec<PathBuf>,
    Vec<(usize, usize)>,
);

/// Всё, что должно вернуться.
pub(super) fn look(h: &Harness) -> Look {
    let folders = h.see::<ExpandedFolders>(&()).unwrap().iter();
    let root = path(h, "");
    let folders = folders.filter_map(|path| Some(path.strip_prefix(&root).ok()?.to_owned()));

    (
        h.tabs(),
        shown_name(h),
        place(h, "app/a.txt"),
        code(h, "app/a.txt"),
        words(h, &LIST),
        folders.collect(),
        folds(h),
    )
}

#[test]
fn reopened_request_looks_the_way_it_was_left() {
    both_reviews(|h| {
        look_around(h);
        let old = look(h);
        assert_eq!(old.0, "!z.txt e.txt *a.txt|");
        assert!(old.2.1 > 0, "текст прокручен: {:?}", old.2);
        assert!(old.3.contains(&"строка 40".into()), "{:?}", old.3);
        assert!(!old.4.contains(&"b.txt".into()), "{:?}", old.4);
        assert!(old.5.contains(&"docs".into()), "{:?}", old.5);
        assert_eq!(old.6, [(0, 16), (53, 76), (83, 100)]);
        close_request(h);
        open_request(h, REQUEST_LINK);
        assert_eq!(look(h), old);
        // Проект со своим сеансом не смешался.
        close_request(h);
        assert_eq!(h.tabs(), "!|");
    });
}

/// Вкладка "Коммиты", дерево проекта и свёрнутая панель тоже возвращаются.
#[test]
fn panel_of_the_request_returns() {
    both_reviews(|h| {
        h.click_label(&PANEL, t(UiText::RequestCommits));
        h.settle();
        let commits = words(h, &LIST);
        close_request(h);
        open_request(h, REQUEST_LINK);
        assert_eq!(words(h, &LIST), commits);
        h.click_label(&PANEL, t(UiText::Files));
        h.settle();
        close_request(h);
        open_request(h, REQUEST_LINK);
        assert!(!h.is_visible(&LIST) && h.is_visible(&TREE));
        assert_eq!(shown_name(h).as_deref(), Some("z.txt"));
        press(h, "Ctrl+K");
        assert!(h.is_visible(&LIST));
        h.exec.send(crate::layout::msg::LayoutMsg::CollapsePanel);
        h.settle();
        close_request(h);
        open_request(h, REQUEST_LINK);
        assert!(!h.is_visible(&PANEL));
    });
}

/// Редактор закрыли с открытым запросом, а в новом окне его файлы лежат уже в другой копии.
#[test]
fn request_returns_after_a_restart_in_another_copy() {
    both_reviews(|h| {
        look_around(h);
        let old = look(h);
        h.quit();
        h.settle();
        let copy = add_worktree(h, "view-2", &prepared(h).head);
        let mut next = restarted(h);
        next.git(|git| git.review = Ok(copy.clone()));
        open_request(&mut next, REQUEST_LINK);
        assert_eq!(next.see::<Project>(&()), Some(&copy));
        assert_eq!(look(&next), old);
        next.check();
    });
}

/// Следующий запрос занял ту же копию: у каждого остаётся своё.
#[test]
fn requests_of_one_copy_are_remembered_apart() {
    both_reviews(|h| {
        look_around(h);
        let old = look(h);
        let first = prepared(h);
        let other_text = long_text().replace("строка 70\n", "черта 70\n");
        let head = commit(h, &first.base, &[("app/a.txt", &other_text)], &[]);
        let other = PreparedRequest {
            link: OTHER_LINK.into(),
            number: 77,
            head,
            ..first.clone()
        };
        set_prepared(h, other.clone());
        open_request(h, OTHER_LINK);
        assert_eq!(h.tabs(), "!*a.txt|", "первый из изменённых");
        assert_eq!(place(h, "app/a.txt").0, 70, "первое изменение");
        assert!(words(h, &LIST).contains(&"a.txt".into()));
        set_prepared(h, first);
        open_request(h, REQUEST_LINK);
        assert_eq!(look(h), old);
        set_prepared(h, other);
        open_request(h, OTHER_LINK);
        assert_eq!((h.tabs(), place(h, "app/a.txt").0), ("!*a.txt|".into(), 70));
    });
}

/// Курсор оставили в начале файла: при возврате он не уходит на первое изменение. Вкладка, которую
/// при возврате не показывали, и в третий раз открывается с развёрнутым.
#[test]
fn places_survive_a_visit_without_the_tab() {
    both_reviews(|h| {
        look_around(h);
        h.exec.send(TextsMsg::MoveCaret {
            path: path(h, "app/a.txt"),
            at: (0, 0).into(),
            cause: JumpCause::Jump,
        });
        h.settle();
        open(h, "z.txt");
        for _ in 0..2 {
            close_request(h);
            open_request(h, REQUEST_LINK);
            assert_eq!(h.tabs(), "!*z.txt e.txt a.txt|");
        }
        open(h, "app/a.txt");
        assert_eq!(folds(h), [(0, 16), (53, 76), (83, 100)]);
        assert_eq!(place(h, "app/a.txt").0, 0);
    });
}

/// Копия не переключилась: открытый запрос и дальше помнится.
#[test]
fn request_is_remembered_after_a_refused_switch() {
    both_reviews(|h| {
        let first = prepared(h);
        let other = PreparedRequest {
            link: OTHER_LINK.into(),
            number: 77,
            ..first.clone()
        };
        let review = h.git(|git| std::mem::replace(&mut git.review, Err(git_failure("нельзя"))));
        set_prepared(h, other);
        open_request(h, OTHER_LINK);
        h.git(|git| git.review = review);
        set_prepared(h, first);
        look_around(h);
        let old = look(h);
        close_request(h);
        open_request(h, REQUEST_LINK);
        assert_eq!(look(h), old);
    });
}

/// Пока запрос был закрыт, в нём появились коммиты и сменился общий предок. Вкладки удалённого
/// файла и файла, который запрос больше не меняет, не открываются, а развёрнутое и курсор стоят у
/// прежних строк, хотя номера у них другие.
#[test]
fn request_with_a_new_head_keeps_what_is_left_of_it() {
    both_reviews(|h| {
        open(h, "lib/b.txt");
        look_around(h);
        assert_eq!(h.tabs(), "!z.txt b.txt e.txt *a.txt|");
        let first = prepared(h);
        close_request(h);
        let old = format!("{}{}", "сверху\n".repeat(40), long_text());
        let base = commit(h, &first.base, &[("app/a.txt", &old)], &[]);
        let new = changed_text(&old);
        let files = &[("app/a.txt", &*new), ("lib/b.txt", "б\n")];
        let head = commit(h, &base, files, &["z.txt"]);
        set_prepared(
            h,
            PreparedRequest {
                base,
                head,
                ..first
            },
        );
        // Недавние помнят прежнюю голову: по ним запрос открылся бы прежним и потом обновился.
        std::fs::remove_file(h.state_file("merge-requests")).unwrap();
        let mut next = restarted(h);
        for _ in 0..2 {
            open_request(&mut next, REQUEST_LINK);
            check_moved(&mut next);
            close_request(&mut next);
        }
    });
}

/// То же, но запрос открыт из недавних: сначала прежним, а новое показано, когда об этом попросили.
/// Открытые вкладки остаются.
#[test]
fn request_refreshed_after_opening_keeps_what_is_left_of_it() {
    both_reviews(|h| {
        open(h, "lib/b.txt");
        look_around(h);
        let first = prepared(h);
        close_request(h);
        let old = format!("{}{}", "сверху\n".repeat(40), long_text());
        let base = commit(h, &first.base, &[("app/a.txt", &old)], &[]);
        let files = &[("app/a.txt", &*changed_text(&old)), ("lib/b.txt", "б\n")];
        let head = commit(h, &base, files, &["z.txt"]);
        set_prepared(
            h,
            PreparedRequest {
                base,
                head,
                ..first
            },
        );
        open_request(h, "48");
        assert_eq!(h.tabs(), "!z.txt b.txt e.txt *a.txt|");
        h.click_label(&TOASTS_AREA, t(UiText::Update));
        h.settle();
        assert_eq!(h.tabs(), "!z.txt b.txt e.txt *a.txt|");
        // Перечитанный файл держит курсор под прежним номером, и строки вокруг него видны.
        assert_eq!(place(h, "app/a.txt").0, 49);
        assert_eq!(folds(h), MOVED_FOLDS[1..]);
    });
}

/// Свёрнутое в тексте, где сверху добавилось 40 строк.
const MOVED_FOLDS: &[(usize, usize)] = &[(0, 56), (93, 116), (123, 140)];

/// Окно с тем же каталогом состояния, которое ещё не открыли.
pub(super) fn closed_window(h: &Harness) -> Harness {
    let window = super::harness::window(1200.0, 800.0);
    let (dir, home) = (h.path(""), h.state_file("дом"));
    let next = Harness::with_root(dir, home, window, h.is_order_reversed);
    let (prepared, review) = h.git(|git| (git.prepared.clone(), git.review.clone()));
    next.git(|git| (git.prepared, git.review) = (prepared, review));

    next
}

/// Новое окно с тем же каталогом состояния.
fn restarted(h: &Harness) -> Harness {
    let mut next = closed_window(h);
    next.begin();

    next
}

fn check_moved(h: &mut Harness) {
    assert_eq!(h.tabs(), "!e.txt *a.txt|");
    assert_eq!(place(h, "app/a.txt").0, 89);
    assert_eq!(folds(h), MOVED_FOLDS);
}

/// Просмотр пишется под ссылкой на запрос и не ждёт, пока запрос закроют; сеанса у каталога копии
/// нет.
#[test]
fn reviews_are_written_while_the_request_is_open() {
    both_reviews(|h| {
        open(h, "app/a.txt");
        h.advance_and_wake(SAVE_INTERVAL);
        h.settle();
        let text = std::fs::read_to_string(h.state_file(REVIEWS_FILE)).unwrap();
        assert!(
            text.starts_with(&format!("review {REQUEST_LINK}\n")),
            "{text}"
        );
        assert!(text.contains("changed "), "{text}");
        assert_eq!(text.matches("review ").count(), 1, "{text}");
        let sessions = h.state_file("sessions");
        let names = std::fs::read_dir(sessions).into_iter().flatten().flatten();
        let review = pepe_lib::session::projects::session_name(&h.path(""));
        assert!(names.into_iter().all(|it| it.file_name() != review));
    });
}
