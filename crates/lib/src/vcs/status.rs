//! Определяет состояния файлов в git, по которым красятся их имена: разбирает вывод
//! `git status --porcelain=v2 -z` и `git diff --name-status`.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_ui::git_status::GitStatus;

use super::submodules::Submodule;

/// Команда, которая спрашивает состояния файлов репозитория. Индекс она не блокирует: иначе git писал
/// бы в `.git` и будил слежку за ним.
pub const STATUS_COMMAND: [&str; 5] = [
    "--no-optional-locks",
    "status",
    "--porcelain=v2",
    "-z",
    "--ignored=matching",
];

/// Что git знает об одном изменённом пути.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusEntry {
    /// Путь от корня репозитория.
    pub path: String,
    /// Прежний путь переименованного.
    pub original: Option<String>,
    /// Состояние в индексе против последнего коммита.
    pub staged: Option<GitStatus>,
    /// Состояние рабочей копии против индекса; у новых, игнорируемых и конфликтов - только оно.
    pub unstaged: Option<GitStatus>,
    /// Записанные коммиты, если путь - подмодуль.
    pub commits: Option<SubmoduleCommits>,
}

/// Всё, что git знает о рабочей копии: состояния её файлов и подмодули вместе с вложенными.
#[derive(Clone, Debug, PartialEq)]
pub struct RepositoryStatus {
    /// Корень рабочей копии.
    pub toplevel: PathBuf,
    pub entries: Arc<Vec<StatusEntry>>,
    pub submodules: Arc<Vec<Submodule>>,
}

/// Коммиты подмодуля: в последнем коммите и в индексе основного репозитория. `None` - там его нет.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubmoduleCommits {
    pub head: Option<String>,
    pub index: Option<String>,
}

impl StatusEntry {
    /// Состояние, по которому красится имя.
    pub fn status(&self) -> GitStatus {
        match (self.staged, self.unstaged) {
            (Some(GitStatus::Added), _) => GitStatus::Added,
            (Some(GitStatus::Renamed), _) => GitStatus::Renamed,
            (Some(GitStatus::Deleted), _) | (_, Some(GitStatus::Deleted)) => GitStatus::Deleted,
            (staged, unstaged) => unstaged.or(staged).unwrap_or(GitStatus::Modified),
        }
    }

    /// В последнем коммите файла нет: он новый, добавлен в индекс или обещан ему (`git add -N`).
    pub fn is_new(&self) -> bool {
        self.staged == Some(GitStatus::Added)
            || matches!(self.unstaged, Some(GitStatus::Untracked | GitStatus::Added))
    }

    /// Файл в индексе, а в рабочей копии он правлен ещё раз.
    pub fn is_partial(&self) -> bool {
        self.staged.is_some() && self.unstaged.is_some()
    }
}

/// Разбирает вывод `git status --porcelain=v2 -z`. Записи разделены нулевым байтом; за записью
/// о переименовании следует прежний путь, а путь к директории целиком git кончает на `/`.
pub fn entries(output: &str) -> Vec<StatusEntry> {
    let mut records = output.split('\0');
    let mut entries = Vec::new();
    while let Some(record) = records.next() {
        // Число полей до пути: путь может содержать пробелы.
        let (staged, unstaged, field_count) = match record.as_bytes() {
            [b'1', _, staged, unstaged, ..] => (letter(*staged), letter(*unstaged), 9),
            [b'2', _, staged, unstaged, ..] => (letter(*staged), letter(*unstaged), 10),
            [b'u', ..] => (None, Some(GitStatus::Conflict), 11),
            [b'?', ..] => (None, Some(GitStatus::Untracked), 2),
            [b'!', ..] => (None, Some(GitStatus::Ignored), 2),
            _ => continue,
        };
        let original = record.starts_with('2').then(|| records.next()).flatten();
        let fields: Vec<&str> = record.splitn(field_count, ' ').collect();
        if let Some(path) = fields.get(field_count - 1) {
            entries.push(StatusEntry {
                path: path.trim_end_matches('/').to_owned(),
                original: original.map(str::to_owned),
                staged,
                unstaged,
                commits: submodule_commits(&fields),
            });
        }
    }

    entries
}

/// Коммиты подмодуля из полей записи `1` или `2`: виды в последнем коммите и в индексе и хеши там
/// же. `None` - запись не о подмодуле.
fn submodule_commits(fields: &[&str]) -> Option<SubmoduleCommits> {
    let [
        "1" | "2",
        _,
        _,
        head_mode,
        index_mode,
        _,
        head_hash,
        index_hash,
        ..,
    ] = fields
    else {
        return None;
    };
    let commit = |mode: &str, hash: &str| (mode == SUBMODULE_MODE).then(|| hash.to_owned());
    let commits = SubmoduleCommits {
        head: commit(head_mode, head_hash),
        index: commit(index_mode, index_hash),
    };

    (commits != SubmoduleCommits::default()).then_some(commits)
}

/// Вид подмодуля в деревьях и индексе git.
const SUBMODULE_MODE: &str = "160000";

fn letter(letter: u8) -> Option<GitStatus> {
    Some(match letter {
        b'.' => return None,
        b'A' => GitStatus::Added,
        b'D' => GitStatus::Deleted,
        b'R' | b'C' => GitStatus::Renamed,
        _ => GitStatus::Modified,
    })
}

/// Состояния путей для цвета имён; `repository_root` - корень репозитория.
pub fn name_statuses(
    repository_root: &Path,
    entries: &[StatusEntry],
) -> impl Iterator<Item = (PathBuf, GitStatus)> {
    (entries.iter()).map(|entry| (repository_root.join(&entry.path), entry.status()))
}

/// Сколько строк добавлено и удалено в каждом файле, из вывода `git diff --numstat -z`: путь от
/// корня репозитория и числа. У двоичных файлов чисел нет, у переименованных берётся новый путь.
pub fn line_totals(output: &str) -> Vec<(&str, (usize, usize))> {
    let mut records = output.split('\0');
    let mut totals = Vec::new();
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // У переименования путь пуст, а за ним идут прежний и новый.
        let path = match path {
            "" => {
                records.next();
                let Some(path) = records.next() else { break };

                path
            }
            path => path,
        };
        let count = |count: &str| count.parse().unwrap_or(0);
        totals.push((path, (count(added), count(deleted))));
    }

    totals
}

/// Состояние файла по букве `git diff --name-status`.
pub fn of_letter(letter: &str) -> GitStatus {
    match letter.as_bytes().first() {
        Some(b'A') => GitStatus::Added,
        Some(b'D') => GitStatus::Deleted,
        Some(b'R' | b'C') => GitStatus::Renamed,
        Some(b'U') => GitStatus::Conflict,
        _ => GitStatus::Modified,
    }
}

/// В файле больше этого строки не считаются.
const MAX_COUNTED_SIZE: u64 = 4 << 20;

/// Сколько строк в каждом из файлов `paths` каталога `root`. У двоичных, огромных и пропавших -
/// ноль.
pub fn line_counts(root: &Path, paths: &[PathBuf]) -> Vec<usize> {
    let count = |path: &PathBuf| {
        let path = root.join(path);
        // Вместо ссылки git хранит её путь, и строк файла, на который она ведёт, у неё нет.
        let is_link = std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink());
        let bytes = (!is_link)
            .then(|| crate::infra::util::read_regular(&path, MAX_COUNTED_SIZE).ok())
            .flatten()
            .filter(|bytes| !bytes.contains(&0))
            .unwrap_or_default();
        let breaks = bytes.iter().filter(|&&byte| byte == b'\n').count();

        breaks + usize::from(bytes.last().is_some_and(|&byte| byte != b'\n'))
    };

    paths.iter().map(count).collect()
}

#[cfg(test)]
mod tests {
    use crate::infra::process::LOCAL_TIMEOUT;
    use crate::vcs::git;

    use super::*;

    #[test]
    fn submodule_brings_its_recorded_commits() {
        let record = |modes: &str, letters: &str| {
            let output = format!("1 {letters} SC.. {modes} 160000 aaa bbb lib/s b\0");

            entries(&output).remove(0)
        };
        let commits = |head: Option<&str>, index: Option<&str>| {
            Some(SubmoduleCommits {
                head: head.map(str::to_owned),
                index: index.map(str::to_owned),
            })
        };
        let shifted = record("160000 160000", "MM");
        assert_eq!(shifted.path, "lib/s b");
        assert_eq!(shifted.commits, commits(Some("aaa"), Some("bbb")));
        assert_eq!(
            record("000000 160000", "A.").commits,
            commits(None, Some("bbb"))
        );
    }

    #[test]
    fn porcelain_v2_gives_every_status_with_spaces_renames_and_whole_folders() {
        let hash = "0".repeat(40);
        let ordinary_record = |status_letters: &str, path: &str| {
            format!("1 {status_letters} N... 100644 100644 100644 {hash} {hash} {path}")
        };
        let records = [
            "/r".to_owned(),
            ordinary_record(".M", "src/a b.rs"),
            ordinary_record("A.", "new.rs"),
            ordinary_record("M.", "staged.rs"),
            ordinary_record(".D", "gone.rs"),
            format!("2 R. N... 100644 100644 100644 {hash} {hash} R100 moved.rs"),
            "old.rs".to_owned(),
            format!("u UU N... 100644 100644 100644 100644 {hash} {hash} {hash} both.rs"),
            "? notes.txt".to_owned(),
            "? fresh/".to_owned(),
            "! vendor/".to_owned(),
            String::new(),
        ];
        let entries = entries(&records[1..].join("\0"));
        let statuses: Vec<_> = name_statuses(Path::new(&records[0]), &entries).collect();
        let path = |name: &str| Path::new("/r").join(name);
        assert_eq!(entries[4].original.as_deref(), Some("old.rs"));
        assert!(entries.iter().all(|entry| entry.commits.is_none()));
        assert_eq!(
            statuses,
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
    }

    /// Файл, добавленный в индекс не целиком, известен с обеих сторон.
    #[test]
    fn index_and_working_copy_are_told_apart() {
        let hash = "0".repeat(40);
        let record = format!("1 MM N... 100644 100644 100644 {hash} {hash} a.rs");
        let [entry] = &entries(&record)[..] else {
            panic!("одна запись");
        };
        assert!(entry.is_partial());
        let staged_only = format!("1 A. N... 000000 100644 100644 {hash} {hash} b.rs");
        assert!(!entries(&staged_only)[0].is_partial());
    }

    #[test]
    fn lines_of_new_files_are_counted() {
        let root = crate::infra::util::TempDir::new("line-counts");
        std::fs::write(root.join("a"), "1\n2\n3").unwrap();
        std::fs::write(root.join("b"), "1\n\0\n").unwrap();
        std::fs::write(root.join("c"), "").unwrap();
        let paths = ["a", "b", "c", "нет"].map(PathBuf::from);
        assert_eq!(line_counts(&root, &paths), [3, 0, 0, 0]);
    }

    #[test]
    fn line_totals_know_binary_and_renamed_files() {
        let output = "14\t2\tsrc/a b.rs\0-\t-\tlogo.png\x001\t0\t\0old.rs\0new.rs\0";
        assert_eq!(
            line_totals(output),
            [
                ("src/a b.rs", (14, 2)),
                ("logo.png", (0, 0)),
                ("new.rs", (1, 0))
            ]
        );
    }

    #[test]
    fn real_git_status_lists_the_working_tree() {
        let root = crate::infra::util::TempDir::new("status");
        let run = |arguments: &[&str]| git::run(&root, arguments, LOCAL_TIMEOUT).unwrap();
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
        let repository_root = run(&["rev-parse", "--show-toplevel"]);
        let output = run(&STATUS_COMMAND);
        let repository_root = PathBuf::from(repository_root.trim_end());
        let mut statuses: Vec<_> = name_statuses(&repository_root, &entries(&output)).collect();
        statuses.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            statuses,
            [
                (repository_root.join("kept.rs"), GitStatus::Modified),
                (repository_root.join("new.rs"), GitStatus::Untracked),
                (repository_root.join("skip"), GitStatus::Ignored),
            ]
        );
    }
}
