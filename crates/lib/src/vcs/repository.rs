//! Ветки репозитория и начатое в нём действие: разбирает вывод `git for-each-ref` и смотрит, какие
//! служебные файлы лежат в каталоге git.

use std::path::{Path, PathBuf};

use pepe_core::ShownName;

use super::output::{GitOutput, reference_name};
use crate::platform;

/// Поля локальной ветки в выводе `git for-each-ref`, за каждым - нулевой байт: в пути рабочей копии
/// бывает и перевод строки. Число коммитов в `upstream:track` git подписывает на языке системы,
/// поэтому сторону говорит `trackshort`.
// `short` у ветки с именем метки - `heads/<имя>`.
pub(super) const LOCAL_BRANCH_FORMAT: &str = "--format=%(refname:lstrip=2)%00%(upstream:short)%00%(upstream:trackshort)%00\
     %(upstream:track,nobracket)%00%(worktreepath)%00";

/// Ветка, на которой стоит HEAD.
#[derive(Clone, Debug, PartialEq)]
pub enum CurrentBranch {
    Named(String),
    /// Имя не в UTF-8, каким его показывают: ни в адрес, ни в поле ввода его не записать, и
    /// переключают такую ветку в терминале.
    NotUtf8(ShownName<'static>),
}

impl CurrentBranch {
    /// Имя, если его можно передать дальше.
    pub fn name(self) -> Option<String> {
        match self {
            CurrentBranch::Named(name) => Some(name),
            CurrentBranch::NotUtf8(_) => None,
        }
    }
}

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

/// Локальные ветки из вывода с форматом `LOCAL_BRANCH_FORMAT`.
pub(super) fn local_branches(output: &GitOutput) -> Vec<LocalBranch> {
    let fields: Vec<&[u8]> = output.records().collect();

    (fields.as_chunks().0.iter())
        .filter_map(local_branch)
        .collect()
}

fn local_branch(&[name, upstream, side, track, worktree]: &[&[u8]; 5]) -> Option<LocalBranch> {
    // Перевод строки git ставит за каждой веткой, и он стоит перед следующей.
    let name = reference_name(name.strip_prefix(b"\n").unwrap_or(name))?;
    let track = String::from_utf8_lossy(track);
    let mut counts = track
        .split(|char: char| !char.is_ascii_digit())
        .filter_map(|count| count.parse().ok());
    let mut next = || counts.next().unwrap_or(0);
    let (ahead, behind) = match side {
        b">" => (next(), 0),
        b"<" => (0, next()),
        b"<>" => (next(), next()),
        _ => (0, 0),
    };
    // Пару на сервере удалили: `track` говорит об этом словом, а сторона пуста.
    let is_gone = side.is_empty() && !track.is_empty();
    let upstream = Some(upstream).filter(|it| !it.is_empty() && !is_gone);
    let worktree = Some(worktree).filter(|it| !it.is_empty());

    Some(LocalBranch {
        name: name.to_owned(),
        upstream: upstream.and_then(reference_name).map(str::to_owned),
        ahead,
        behind,
        worktree: worktree.and_then(platform::os_str).map(PathBuf::from),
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
    /// Подкоманда git, которая начинает действие и прерывает его.
    pub(super) fn subcommand(self) -> &'static str {
        match self {
            Operation::Merge => "merge",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
            Operation::Rebase => "rebase",
            Operation::Am => "am",
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        infra::{process::LOCAL_TIMEOUT, util::TempDir},
        vcs::{commands, git, queries, test_repository::git_line, user_command::call},
    };

    #[test]
    fn branches_know_their_pairs_and_distance() {
        let output = "a\0origin/a\0<>\0впереди 2, позади 10\0/w\nx\0\nб\0\0\0\0\0\n\
                      c\0origin/c\0<\0behind 3\0\0\nd\0origin/d\0\0gone\0\0\ne\0origin/e\0=\0\0\0\n";
        let mut output = output.as_bytes().to_vec();
        output.extend_from_slice(b"\xff\0\0\0\0\0\n");
        let branches = local_branches(&output.into());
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
        assert_eq!(branches[0].worktree.as_deref(), Some(Path::new("/w\nx")));
        assert_eq!(branches[1].worktree, None);
    }

    /// Настоящий вывод git разбирается: ветка впереди своей пары, начатое слияние видно по файлам.
    #[test]
    fn real_repository_is_read() {
        let root = TempDir::new("repository");
        let run = |arguments: &[&str]| git_line(&root, arguments);
        let commit = |name: &str, text: &str| {
            std::fs::write(root.join("a"), text).unwrap();
            run(&["add", "-A"]);
            run(&["commit", "-q", "-m", name]);
        };
        let branches = || git::answer(&root, &queries::local_branches(), LOCAL_TIMEOUT).unwrap();
        run(&["init", "-q", "-b", "main"]);
        commit("раз", "1\n");
        run(&["checkout", "-q", "-b", "next", "--track", "main"]);
        commit("два \x1e", "2\n");
        let next = branches().into_iter().find(|branch| branch.name == "next");
        let next = next.unwrap();
        assert_eq!((next.upstream.as_deref(), next.ahead), (Some("main"), 1));
        assert!(next.worktree.is_some());
        run(&["tag", "--no-sign", "next"]);
        assert!(
            branches().iter().any(|branch| branch.name == "next"),
            "метка с именем ветки: {:?}",
            branches()
        );
        let last = queries::last_commits("refs/heads/main..refs/heads/next", 5);
        let log = git::answer(&root, &last, LOCAL_TIMEOUT).unwrap();
        let subjects: Vec<_> = log.iter().map(|commit| &*commit.subject).collect();
        assert_eq!(subjects, ["два \x1e"]);
        assert!(log[0].hash.starts_with(&log[0].short_hash) && log[0].time > 0);

        run(&["checkout", "-q", "main"]);
        commit("три", "3\n");
        let git_dir = root.join(".git");
        assert_eq!(operation(&git_dir, Path::exists), None);
        let merge = commands::merge("next", None).with_settings(&["user.name=t", "user.email=t@t"]);
        assert!(call(&root, &merge, LOCAL_TIMEOUT).is_err());
        assert_eq!(operation(&git_dir, Path::exists), Some(Operation::Merge));
        let abort = commands::abort(Operation::Merge);
        call(&root, &abort, LOCAL_TIMEOUT).unwrap();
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
