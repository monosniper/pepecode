//! Проверки цвета имён по состояниям git: вкладки, дерево, папки с изменениями, пересчёт
//! после записи.

use std::{fs, path::Path, sync::mpsc::Receiver, time::Duration};

use pepe_core::Command;

use super::{color, frame, in_tabs, project, screen};
use crate::app::{App, Event, FileEvent, VcsEvent};
use crate::frame::derive::layout;
use crate::infra::process::LOCAL;
use crate::paint::drawn::{self, Drawn, Place};

fn git(dir: &Path, arguments: &[&str]) {
    crate::vcs::git::run(dir, arguments, LOCAL).unwrap();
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

/// Спрашивает у git ветки и состояния файлов открытого проекта сейчас, без задержки.
fn ask_statuses(app: &mut App) {
    let root = app.parts.files.tree().root().to_owned();
    app.git(crate::vcs::Git::Project(root));
}

/// Ждёт ответа git о состояниях файлов и отдаёт его окну.
fn take_statuses(app: &mut App, events: &Receiver<Event>) {
    loop {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Vcs(statuses @ VcsEvent::Statuses(..)) => {
                return app.git(crate::vcs::Git::Done(statuses));
            }
            _ => continue,
        }
    }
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

    app.parts
        .texts
        .apply(app.parts.panes.get(0), Command::Type("y".into()));
    app.save_files(vec![dir.join("a.rs")]);
    loop {
        match events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::File(FileEvent::Saved(saved)) => break drop(app.saved(saved)),
            _ => continue,
        }
    }
    let due = crate::app::Component::next_deadline(&*app.parts.review)
        .map(|(at, _)| at)
        .expect("вопрос назначен");
    app.deadlines(due);
    take_statuses(&mut app, &events);
    let (_, list) = frame(&mut app);
    let modified = color(&app, "modified");
    assert_eq!(
        drawn::text_color(&in_tabs(&app, &list), "a.rs"),
        Some(modified)
    );
    assert!(
        crate::app::Component::next_deadline(&*app.parts.review)
            .map(|(at, _)| at)
            .is_none()
    );
}
