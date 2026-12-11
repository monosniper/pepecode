//! Состояния файлов в git для цвета имён: фоновый `git status` через общий кэш ответов,
//! вопрос с задержкой после записи, изменений на диске и в `.git` (подряд идущие сливаются
//! в один), разбор вывода `--porcelain=v2 -z`.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_ui::git_status::{GitStatus, GitStatuses};

use super::git;
use super::msg::{VcsEvent, VcsMsg};
use crate::{
    app::{Fx, Keep, Reply},
    infra::{answers::Key, process::LOCAL},
};

/// Задержка вопроса после изменения: изменения за это время сливаются в один вопрос.
const DELAY: Duration = Duration::from_millis(300);

/// Состояния файлов каталога; без блокировки индекса: вопрос не пишет в `.git` и не будит
/// слежку за ним.
const STATUS: [&str; 6] = [
    "--no-optional-locks",
    "status",
    "--porcelain=v2",
    "-z",
    "--ignored=matching",
    ".",
];

impl super::Vcs {
    /// Состояния файлов могли смениться: git спросят через `DELAY`, если вопрос ещё не
    /// назначен. Окно просмотра ветки берёт состояния от ревизии просмотра.
    pub(super) fn status_soon(&mut self) {
        if self.has_project() && self.base.is_none() {
            (self.status_due).get_or_insert(Instant::now() + DELAY);
        }
    }

    /// Спрашивает у git в фоновом потоке состояния файлов проекта; ответ приходит итогом
    /// `Statuses`: известный - сразу, свежий - следом, если другой.
    pub(super) fn git_status(&mut self, fx: &mut Fx<super::Vcs>) {
        self.status_due = None;
        if !self.has_project() || self.base.is_some() {
            return;
        }
        self.status_question += 1;
        let asked = self.status_question;
        let root = self.root.clone();
        let key = Key::project(format!("status {}", root.display()));
        let answers = self.answers.clone();
        let lost = VcsMsg::Done(VcsEvent::Statuses(asked, Arc::clone(&self.statuses)));
        let job = move |reply: Reply<super::Vcs>| {
            let fetch = || {
                let top = git::run(&root, &["rev-parse", "--show-toplevel"], LOCAL).ok()?;
                let listed = git::run(&root, &STATUS, LOCAL).ok()?;

                Some(format!("{}\0{listed}", top.trim_end()))
            };
            // Каталог вне репозитория - пустой ответ: состояний нет.
            answers.answer(
                key,
                || Some(fetch().unwrap_or_default()),
                |answer| {
                    let statuses = Arc::new(GitStatuses::new(&root, parse(&answer)));
                    reply.send(VcsMsg::Done(VcsEvent::Statuses(asked, statuses)));
                },
            );
            reply.end();
        };
        fx.stream("состояния файлов", job, lost, Keep::Detach);
    }
}

/// Разбирает ответ: корень репозитория, нулевой байт, вывод `git status --porcelain=v2 -z`
/// (записи через нулевой байт, у переименования следом - прежний путь; папку целиком git
/// пишет с `/` в конце).
fn parse(answer: &str) -> Vec<(PathBuf, GitStatus)> {
    let mut records = answer.split('\0');
    let Some(top) = records.next().filter(|top| !top.is_empty()) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    while let Some(record) = records.next() {
        // Число полей до пути: путь может содержать пробелы.
        let (status, fields) = match record.as_bytes() {
            [b'1', _, index, tree, ..] => {
                let status = match (index, tree) {
                    (b'A', _) => GitStatus::Added,
                    (b'D', _) | (_, b'D') => GitStatus::Deleted,
                    _ => GitStatus::Modified,
                };
                (status, 9)
            }
            [b'2', ..] => {
                records.next();
                (GitStatus::Renamed, 10)
            }
            [b'u', ..] => (GitStatus::Conflict, 11),
            [b'?', ..] => (GitStatus::Untracked, 2),
            [b'!', ..] => (GitStatus::Ignored, 2),
            _ => continue,
        };
        if let Some(path) = record.splitn(fields, ' ').nth(fields - 1) {
            found.push((Path::new(top).join(path.trim_end_matches('/')), status));
        }
    }

    found
}

/// Состояние файла по букве `git diff --name-status`.
pub(super) fn of_letter(letter: &str) -> GitStatus {
    match letter.as_bytes().first() {
        Some(b'A') => GitStatus::Added,
        Some(b'D') => GitStatus::Deleted,
        Some(b'R' | b'C') => GitStatus::Renamed,
        Some(b'U') => GitStatus::Conflict,
        _ => GitStatus::Modified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain_v2_gives_every_status_with_spaces_renames_and_whole_folders() {
        let hash = "0".repeat(40);
        let ordinary =
            |xy: &str, path: &str| format!("1 {xy} N... 100644 100644 100644 {hash} {hash} {path}");
        let records = [
            "/r".to_owned(),
            ordinary(".M", "src/a b.rs"),
            ordinary("A.", "new.rs"),
            ordinary("M.", "staged.rs"),
            ordinary(".D", "gone.rs"),
            format!("2 R. N... 100644 100644 100644 {hash} {hash} R100 moved.rs"),
            "old.rs".to_owned(),
            format!("u UU N... 100644 100644 100644 100644 {hash} {hash} {hash} both.rs"),
            "? notes.txt".to_owned(),
            "? fresh/".to_owned(),
            "! vendor/".to_owned(),
            String::new(),
        ];
        let parsed = parse(&records.join("\0"));
        let path = |name: &str| Path::new("/r").join(name);
        assert_eq!(
            parsed,
            [
                (path("src/a b.rs"), GitStatus::Modified),
                (path("new.rs"), GitStatus::Added),
                (path("staged.rs"), GitStatus::Modified),
                (path("gone.rs"), GitStatus::Deleted),
                (path("moved.rs"), GitStatus::Renamed),
                (path("both.rs"), GitStatus::Conflict),
                (path("notes.txt"), GitStatus::Untracked),
                (path("fresh"), GitStatus::Untracked),
                (path("vendor"), GitStatus::Ignored),
            ]
        );
        assert!(parse("").is_empty());
    }

    #[test]
    fn real_git_status_lists_the_working_tree() {
        let root = crate::infra::util::TempDir::new("status");
        let run = |arguments: &[&str]| git::run(&root, arguments, LOCAL).unwrap();
        run(&["init", "-q"]);
        std::fs::write(root.join(".gitignore"), "skip/\n").unwrap();
        std::fs::write(root.join("kept.rs"), "a").unwrap();
        run(&["add", "."]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "a",
        ]);
        std::fs::write(root.join("kept.rs"), "b").unwrap();
        std::fs::create_dir(root.join("skip")).unwrap();
        std::fs::write(root.join("skip/x"), "").unwrap();
        std::fs::write(root.join("new.rs"), "").unwrap();
        let top = run(&["rev-parse", "--show-toplevel"]);
        let listed = run(&STATUS);
        let mut parsed = parse(&format!("{}\0{listed}", top.trim_end()));
        parsed.sort_by(|a, b| a.0.cmp(&b.0));
        let top = PathBuf::from(top.trim_end());
        assert_eq!(
            parsed,
            [
                (top.join("kept.rs"), GitStatus::Modified),
                (top.join("new.rs"), GitStatus::Untracked),
                (top.join("skip"), GitStatus::Ignored),
            ]
        );
    }
}
