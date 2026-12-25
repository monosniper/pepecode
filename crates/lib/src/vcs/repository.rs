//! Ветки репозитория и начатое в нём действие: разбирает вывод `git for-each-ref` и смотрит, какие
//! служебные файлы лежат в каталоге git.

use std::path::{Path, PathBuf};

/// Команда, которая печатает локальные ветки от свежих к старым; разбирает её `local_branches`.
/// Число коммитов в `upstream:track` git подписывает на языке системы, поэтому сторону говорит
/// `trackshort`.
pub const LOCAL_BRANCHES_COMMAND: [&str; 4] = [
    "for-each-ref",
    "--sort=-committerdate",
    // `short` у ветки с именем метки - `heads/<имя>`.
    "--format=%(refname:lstrip=2)%00%(upstream:short)%00%(upstream:trackshort)%00\
     %(upstream:track,nobracket)%00%(worktreepath)",
    "refs/heads",
];

/// Локальная ветка и её пара на сервере.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalBranch {
    pub name: String,
    /// Имя пары вместе с сервером: `origin/main`; `None` - пары нет.
    pub upstream: Option<String>,
    /// Сколько коммитов не отправлено и сколько не забрано.
    pub ahead: usize,
    pub behind: usize,
    /// Рабочая копия, в которой ветка сейчас открыта.
    pub worktree: Option<PathBuf>,
}

pub fn local_branches(output: &str) -> Vec<LocalBranch> {
    output.lines().filter_map(local_branch).collect()
}

fn local_branch(line: &str) -> Option<LocalBranch> {
    let mut fields = line.split('\0');
    let name = fields.next().filter(|name| !name.is_empty())?;
    let upstream = fields.next().filter(|upstream| !upstream.is_empty());
    let side = fields.next().unwrap_or_default();
    let track = fields.next().unwrap_or_default();
    let worktree = fields.next().filter(|path| !path.is_empty());
    let mut counts = track
        .split(|char: char| !char.is_ascii_digit())
        .filter_map(|count| count.parse().ok());
    let (ahead, behind) = match side {
        ">" => (counts.next().unwrap_or(0), 0),
        "<" => (0, counts.next().unwrap_or(0)),
        "<>" => (counts.next().unwrap_or(0), counts.next().unwrap_or(0)),
        _ => (0, 0),
    };

    Some(LocalBranch {
        name: name.to_owned(),
        // Пару на сервере удалили: `track` говорит об этом словом, а сторона пуста.
        upstream: upstream
            .filter(|_| !(side.is_empty() && !track.is_empty()))
            .map(str::to_owned),
        ahead,
        behind,
        worktree: worktree.map(PathBuf::from),
    })
}

/// Действие, которое git начал и ждёт, пока его закончат.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Merge,
    CherryPick,
    Revert,
    Rebase,
    /// Письма с правками: `git am`.
    Am,
}

impl Operation {
    /// Команда git, которая прерывает действие и возвращает всё как было.
    pub fn abort_command(self) -> [&'static str; 2] {
        let name = match self {
            Operation::Merge => "merge",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
            Operation::Rebase => "rebase",
            Operation::Am => "am",
        };

        [name, "--abort"]
    }
}

/// Какое действие начато, если `exists` отвечает, есть ли файл в каталоге `git_dir`.
pub fn operation(git_dir: &Path, exists: impl Fn(&Path) -> bool) -> Option<Operation> {
    let markers = [
        ("rebase-merge", Operation::Rebase),
        // Тот же каталог у `git am`, но отметка в нём своя.
        ("rebase-apply/applying", Operation::Am),
        ("rebase-apply", Operation::Rebase),
        ("MERGE_HEAD", Operation::Merge),
        ("CHERRY_PICK_HEAD", Operation::CherryPick),
        ("REVERT_HEAD", Operation::Revert),
    ];
    let marker = markers.iter().find(|(name, _)| exists(&git_dir.join(name)));

    marker.map(|&(_, operation)| operation)
}

/// Ветки, которые на сервере не заменяют: основные и сборочные.
pub fn is_protected(branch: &str) -> bool {
    matches!(branch, "main" | "master") || branch.starts_with("build_")
}

/// Коммит в списке: короткий хеш, тема, автор и время.
#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub time: i64,
}

/// Формат `git log`, который разбирает `commits`.
pub const COMMIT_FORMAT: &str = "--format=%H%x00%h%x00%s%x00%an%x00%ct%x1e";

pub fn commits(output: &str) -> Vec<Commit> {
    let commit = |record: &str| {
        let mut fields = record.trim_start_matches('\n').split('\0');
        let mut next = || Some(fields.next()?.to_owned());

        Some(Commit {
            hash: next().filter(|hash| !hash.is_empty())?,
            short_hash: next()?,
            subject: next()?,
            author: next()?,
            time: next()?.parse().unwrap_or(0),
        })
    };

    output.split('\x1e').filter_map(commit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        infra::{process::LOCAL_TIMEOUT, util::TempDir},
        vcs::user_command::call_for_user,
    };

    #[test]
    fn branches_know_their_pairs_and_distance() {
        let output = "a\0origin/a\0<>\0впереди 2, позади 10\0/w\nб\0\0\0\0\n\
                      c\0origin/c\0<\0behind 3\0\nd\0origin/d\0\0gone\0\ne\0origin/e\0=\0\0\n";
        let branches = local_branches(output);
        let numbers: Vec<_> = (branches.iter())
            .map(|branch| {
                (
                    &*branch.name,
                    branch.upstream.as_deref(),
                    branch.ahead,
                    branch.behind,
                )
            })
            .collect();
        assert_eq!(
            numbers,
            [
                ("a", Some("origin/a"), 2, 10),
                ("б", None, 0, 0),
                ("c", Some("origin/c"), 0, 3),
                ("d", None, 0, 0),
                ("e", Some("origin/e"), 0, 0),
            ]
        );
        assert_eq!(branches[0].worktree.as_deref(), Some(Path::new("/w")));
        assert_eq!(branches[1].worktree, None);
    }

    /// Настоящий вывод git разбирается: ветка впереди своей пары, начатое слияние видно по файлам.
    #[test]
    fn real_repository_is_read() {
        let root = TempDir::new("repository");
        let run = |arguments: &[&str]| {
            let author = ["-c", "user.name=t", "-c", "user.email=t@t"];
            call_for_user(&root, &[&author[..], arguments].concat(), LOCAL_TIMEOUT)
        };
        let commit = |name: &str, text: &str| {
            std::fs::write(root.join("a"), text).unwrap();
            run(&["add", "-A"]).unwrap();
            run(&["commit", "-q", "-m", name]).unwrap();
        };
        run(&["init", "-q", "-b", "main"]).unwrap();
        commit("раз", "1\n");
        run(&["checkout", "-q", "-b", "next", "--track", "main"]).unwrap();
        commit("два", "2\n");
        let branches = local_branches(&run(&LOCAL_BRANCHES_COMMAND).unwrap());
        let next = branches
            .iter()
            .find(|branch| branch.name == "next")
            .unwrap();
        assert_eq!((next.upstream.as_deref(), next.ahead), (Some("main"), 1));
        assert!(next.worktree.is_some());
        run(&["tag", "--no-sign", "next"]).unwrap();
        let branches = local_branches(&run(&LOCAL_BRANCHES_COMMAND).unwrap());
        assert!(
            branches.iter().any(|branch| branch.name == "next"),
            "метка с именем ветки: {branches:?}"
        );
        let log = commits(&run(&["log", COMMIT_FORMAT]).unwrap());
        let subjects: Vec<_> = log.iter().map(|commit| &*commit.subject).collect();
        assert_eq!(subjects, ["два", "раз"]);
        assert!(log[0].hash.starts_with(&log[0].short_hash) && log[0].time > 0);

        run(&["checkout", "-q", "main"]).unwrap();
        commit("три", "3\n");
        let git_dir = root.join(".git");
        assert_eq!(operation(&git_dir, Path::exists), None);
        assert!(run(&["merge", "next"]).is_err());
        assert_eq!(operation(&git_dir, Path::exists), Some(Operation::Merge));
        run(&Operation::Merge.abort_command()).unwrap();
        assert_eq!(operation(&git_dir, Path::exists), None);
    }

    #[test]
    fn patches_are_not_a_rebase() {
        let operation_of = |files: &'static [&'static str]| {
            operation(Path::new("/g"), |path| {
                files.iter().any(|file| path == Path::new("/g").join(file))
            })
        };
        assert_eq!(operation_of(&["rebase-apply"]), Some(Operation::Rebase));
        let patches = operation_of(&["rebase-apply", "rebase-apply/applying"]);
        assert_eq!(patches, Some(Operation::Am));
        assert_eq!(Operation::Am.abort_command(), ["am", "--abort"]);
    }

    #[test]
    fn main_and_build_branches_are_protected() {
        for name in ["main", "master", "build_2026"] {
            assert!(is_protected(name), "{name}");
        }
        for name in ["mainline", "feature/main", "build"] {
            assert!(!is_protected(name), "{name}");
        }
    }
}
