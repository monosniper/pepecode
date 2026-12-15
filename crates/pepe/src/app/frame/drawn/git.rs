//! Проверки цвета имён по состояниям git (вкладки, дерево, папки с изменениями, пересчёт после
//! записи) и колонки авторов строк.

use std::{
    fs,
    path::Path,
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

use pepe_core::{Command, Cursor};

use super::{color, frame, in_tabs, project, screen};
use crate::app::{App, Event, Msg};
use crate::frame::derive::layout;
use crate::infra::process::LOCAL;
use crate::paint::drawn::{self, Drawn, Kind, Place};
use crate::vcs::msg::{VcsEvent, VcsMsg};

fn git(dir: &Path, arguments: &[&str]) {
    pepe_lib::vcs::git::run(dir, arguments, LOCAL).unwrap();
}

/// Репозиторий в `dir` с одним коммитом файлов `files`.
fn committed(dir: &Path, files: &[&str]) {
    git(dir, &["init", "-q"]);
    let mut add = vec!["add", "--"];
    add.extend(files);
    git(dir, &add);
    let author = ["-c", "user.name=t", "-c", "user.email=t@t"];
    git(dir, &[&author[..], &["commit", "-q", "-m", "a"]].concat());
}

/// Спрашивает у git состояния файлов открытого проекта сейчас, без задержки.
fn ask_statuses(app: &mut App) {
    // Коммит сделан вне редактора: окно получило фокус, вопрос о состояниях - по сроку.
    app.focused(true);
    app.deadlines(due());
}

/// Срок, к которому назначенный вопрос о состояниях файлов уже наступил.
fn due() -> Instant {
    Instant::now() + Duration::from_secs(1)
}

/// Ждёт ответа git на нынешний вопрос о состояниях файлов и отдаёт его окну; ответы на
/// прежние вопросы - по пути. Известный ответ приходит сразу, свежий - следом, если другой: после
/// первого ответа на нынешний вопрос ждёт ещё секунду.
fn take_statuses(app: &mut App, events: &Receiver<Event>) {
    let mut wait = Duration::from_secs(20);
    while let Ok(event) = events.recv_timeout(wait) {
        if let Event::Reply(msg @ Msg::Vcs(VcsMsg::Done(VcsEvent::Statuses(..)))) = event {
            let Msg::Vcs(VcsMsg::Done(VcsEvent::Statuses(asked, _))) = &msg else {
                unreachable!();
            };
            if *asked == crate::app::tests::review(app).status_question() {
                wait = Duration::from_secs(1);
            }
            app.send(msg);
        }
    }
    assert!(wait < Duration::from_secs(20), "ответа git нет");
}

/// Нарисованное в панели файлов.
fn in_panel(app: &App, list: &[Drawn]) -> Vec<Drawn> {
    let panel = Place::from(layout(&app.parts, screen(app)).panel);

    (list.iter())
        .filter(|drawn| drawn.place.within(&panel))
        .cloned()
        .collect()
}

#[test]
fn names_in_tabs_and_tree_take_the_git_status_color_and_folders_with_changes_are_modified() {
    let names = [
        "edited.rs",
        "added.rs",
        "fresh.rs",
        "kept.rs",
        "noise.log",
        "src/inner.rs",
        "clean/x.rs",
    ];
    let tabs = ["edited.rs", "added.rs", "fresh.rs", "kept.rs"];
    let (dir, mut app, events) = project(1600, &names, &tabs, "x\n");
    fs::write(dir.join(".gitignore"), "*.log\n").unwrap();
    let tracked = [
        ".gitignore",
        "edited.rs",
        "kept.rs",
        "src/inner.rs",
        "clean/x.rs",
    ];
    committed(&dir, &tracked);
    fs::write(dir.join("edited.rs"), "y\n").unwrap();
    fs::write(dir.join("src/inner.rs"), "y\n").unwrap();
    git(&dir, &["add", "--", "added.rs"]);
    ask_statuses(&mut app);
    take_statuses(&mut app, &events);
    let (_, list) = frame(&mut app);
    let (modified, added, untracked) = (
        color(&app, "modified"),
        color(&app, "added"),
        color(&app, "untracked"),
    );
    let tabs = in_tabs(&app, &list);
    assert_eq!(drawn::text_color(&tabs, "edited.rs"), Some(modified));
    assert_eq!(drawn::text_color(&tabs, "added.rs"), Some(added));
    assert_eq!(drawn::text_color(&tabs, "fresh.rs"), Some(untracked));
    assert_eq!(
        drawn::text_color(&tabs, "kept.rs"),
        Some(color(&app, "muted"))
    );
    let tree = in_panel(&app, &list);
    let text = color(&app, "text");
    assert_eq!(drawn::text_color(&tree, "edited.rs"), Some(modified));
    assert_eq!(drawn::text_color(&tree, "kept.rs"), Some(text));
    assert_eq!(
        drawn::text_color(&tree, "noise.log"),
        Some(color(&app, "dim"))
    );
    assert_eq!(drawn::text_color(&tree, "src"), Some(modified), "папка");
    assert_eq!(
        drawn::text_color(&tree, "clean"),
        Some(text),
        "чистая папка"
    );

    app.parts
        .config
        .tune(|settings| settings.changed_folders = false);
    let (_, list) = frame(&mut app);
    let tree = in_panel(&app, &list);
    assert_eq!(
        drawn::text_color(&tree, "src"),
        Some(text),
        "без подсветки папок"
    );
}

#[test]
fn saving_a_file_asks_git_again_and_its_tab_turns_modified() {
    let names = ["a.rs"];
    let (dir, mut app, events) = project(1400, &names, &names, "x\n");
    committed(&dir, &names);
    ask_statuses(&mut app);
    take_statuses(&mut app, &events);
    let (_, list) = frame(&mut app);
    let text = color(&app, "text");
    assert_eq!(drawn::text_color(&in_tabs(&app, &list), "a.rs"), Some(text));

    crate::app::tests::opened(&mut app, 0);
    app.parts
        .texts
        .apply(app.parts.panes.get(0), Command::Type("y".into()));
    crate::app::tests::save(&mut app, &events, vec![dir.join("a.rs")]);
    app.deadlines(due());
    take_statuses(&mut app, &events);
    let (_, list) = frame(&mut app);
    let modified = color(&app, "modified");
    assert_eq!(
        drawn::text_color(&in_tabs(&app, &list), "a.rs"),
        Some(modified)
    );
    assert!(
        crate::app::Component::next_deadline(crate::app::tests::review(&app))
            .map(|(at, _)| at)
            .is_none()
    );
}

#[test]
fn authors_column_leaves_the_cursor_row_plain_and_signs_every_committed_row() {
    let names = ["a.rs"];
    let (_dir, mut app, events) = project(1400, &names, &names, "0\n1\n2\n3\n4\n5\n");
    crate::app::tests::tab_mut(&mut app, 0).apply(Command::Place {
        cursor: Cursor { line: 1, column: 0 },
        select: false,
    });
    crate::app::tests::opened(&mut app, 0);
    // Проект - репозиторий: авторов спрашивают.
    app.send(VcsMsg::Done(VcsEvent::Heads(
        String::new(),
        Vec::new(),
        true,
    )));
    app.send(VcsMsg::ToggleBlame);
    let (path, asked) = loop {
        let event = events.recv_timeout(Duration::from_secs(20)).unwrap();
        if let Event::Reply(crate::app::Msg::Vcs(VcsMsg::Done(VcsEvent::BlameReady(
            path,
            asked,
            _,
        )))) = event
        {
            break (path, asked);
        }
    };
    let commit = |label: &str, time| {
        Some(Arc::new(pepe_ui::blame::Blame {
            author: label.into(),
            time,
            summary: String::new(),
            label: label.into(),
        }))
    };
    let (a, b) = (
        commit("A. First", 1_600_000_000),
        commit("B. Second", 1_700_000_000),
    );
    let lines = vec![a.clone(), a.clone(), a, None, b.clone(), b, None];
    app.send(VcsMsg::Done(VcsEvent::BlameReady(
        path,
        asked,
        lines.clone(),
    )));
    let (_, list) = frame(&mut app);
    let column = Place::from(layout(&app.parts, screen(&app)).blame);
    assert!(column.width() > 0.0, "колонка показана");
    let line = crate::frame::derive::line_px(&app.parts, Some(screen(&app))) as f32;
    let row = |at: usize| Place {
        top: column.top + at as f32 * line,
        bottom: column.top + (at + 1) as f32 * line,
        ..column
    };
    // Цвет ряда - последний прямоугольник, закрывший его середину.
    let tint = |at: usize| {
        let middle = Place {
            top: row(at).top + line / 2.0,
            bottom: row(at).top + line / 2.0 + 1.0,
            ..column
        };
        (list.iter())
            .rev()
            .find(|drawn| drawn.kind == Kind::Rect && middle.within(&drawn.place))
            .map(|drawn| drawn.color)
    };
    assert_eq!(tint(1), tint(0), "строка курсора не подсвечена");
    assert_eq!(tint(1), tint(2));
    for (at, written) in lines.iter().enumerate().take(6) {
        let signs = (list.iter())
            .filter(|drawn| matches!(drawn.kind, Kind::Text { .. }))
            .filter(|drawn| drawn.place.within(&row(at)))
            .count();
        let expected = if written.is_some() { 2 } else { 0 };
        assert_eq!(signs, expected, "строка {at}: автор и дата");
    }
}
