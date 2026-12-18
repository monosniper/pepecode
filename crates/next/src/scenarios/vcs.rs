//! Git: ветка в заголовке, цвет имён по состояниям, авторы строк, вопрос о программе git.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use pepe_ui::draw::USUAL;

use super::harness::{Harness, both};
use crate::{
    exec::view::AreaRef,
    layout::view::FRAME,
    panes::view::strip,
    world::{Prepared, Target},
};

/// Подложной git: настоящая программа в каталоге сценария, просмотр и окна - записью.
#[derive(Default)]
pub struct Git {
    /// Команды по порядку.
    pub calls: Vec<String>,
    pub prepared: Option<Prepared>,
    /// Запущенные окна: проект, ревизия, подпись.
    pub launches: Vec<(PathBuf, Option<String>, Option<String>)>,
}

impl Git {
    pub fn run(
        &mut self,
        absent: bool,
        dir: &Path,
        arguments: &[&str],
        limit: Duration,
    ) -> Result<String, String> {
        self.calls.push(arguments.join(" "));
        if absent {
            return Err("git: нет такой программы".into());
        }

        pepe_lib::vcs::git::run(dir, arguments, limit)
    }

    pub fn checkout(&mut self, root: &Path, name: &str, remote: bool) -> Result<(), String> {
        self.calls.push(format!("checkout {name} {remote}"));
        let run = pepe_lib::vcs::git::run(root, &["checkout", name], Duration::from_secs(20));

        run.map(drop)
    }

    pub fn prepare(&mut self, target: &Target) -> Prepared {
        self.calls.push(format!("prepare {target:?}"));

        self.prepared.clone().unwrap_or(Err("просмотра нет".into()))
    }

    pub fn launch(
        &mut self,
        root: &Path,
        base: Option<&str>,
        label: Option<&str>,
    ) -> Result<(), String> {
        let launch = (root.to_owned(), base.map(Into::into), label.map(Into::into));
        self.launches.push(launch);

        Ok(())
    }
}

/// Команда git в каталоге проекта с постоянными автором и временем.
pub fn git(h: &Harness, arguments: &[&str]) {
    let done = Command::new("git")
        .args(arguments)
        .current_dir(h.path(""))
        .env("GIT_AUTHOR_NAME", "Мария Котова")
        .env("GIT_AUTHOR_EMAIL", "m@k")
        .env("GIT_COMMITTER_NAME", "Мария Котова")
        .env("GIT_COMMITTER_EMAIL", "m@k")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .output()
        .expect("git");
    assert!(done.status.success(), "{arguments:?}: {done:?}");
}

/// Проект `files` - репозиторий на ветке `trunk` с одним коммитом всех файлов; окно открыто.
pub fn repo(files: &[(&str, &str)], reversed: bool) -> Harness {
    let mut h = Harness::unstarted(files, reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    h.begin();

    h
}

/// Сценарий на репозитории в двух порядках.
fn both_repo(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = repo(files, reversed);
        scenario(&mut h);
        h.check();
    }
}

/// Цвет первой надписи `text` в области `area`.
fn color(h: &Harness, area: &AreaRef, text: &str) -> Option<u32> {
    let drawn = h.exec.drawn(area).next()?;
    let texts = drawn.texts();

    texts.iter().find(|it| it.text == text).map(|it| it.color)
}

/// Надписи области.
fn words(h: &Harness, area: &AreaRef) -> Vec<String> {
    h.rows(area).into_iter().map(|(_, text)| text).collect()
}

const FILES: &[(&str, &str)] = &[("a.txt", "один\nдва\n"), ("b.txt", "б\n")];

#[test]
fn the_title_shows_the_branch_of_the_project() {
    both_repo(FILES, |h| {
        assert!(
            words(h, &FRAME).contains(&"trunk".into()),
            "{:?}",
            words(h, &FRAME)
        );
    });
}

#[test]
fn without_git_the_title_has_no_branch() {
    both(FILES, |h| {
        let words = words(h, &FRAME);
        assert!(!words.iter().any(|it| it == "trunk"), "{words:?}");
    });
}

#[test]
fn names_of_tabs_take_the_colour_of_their_state() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("c.txt"), "новый\n").unwrap();
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            h.open(name, false);
        }
        h.focus_window(true);
        h.wait(400);
        h.work();
        let theme = &USUAL.theme;
        let tabs = strip(false);
        assert_eq!(color(h, &tabs, "b.txt"), Some(theme.modified));
        assert_eq!(color(h, &tabs, "c.txt"), Some(theme.untracked));
        assert_ne!(color(h, &tabs, "a.txt"), Some(theme.modified));
    });
}

#[test]
fn the_cursor_line_is_signed_with_its_author() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let area = h.text_area("a.txt");
        let words = words(h, &area);
        let note = words.iter().find(|it| it.starts_with("Мария Котова, "));
        assert!(note.is_some_and(|it| it.ends_with("· начало")), "{words:?}");
    });
}
