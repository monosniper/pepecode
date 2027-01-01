//! Определяет состояния файлов в git, по которым красятся их имена: разбирает вывод
//! `git status --porcelain=v2 -z` и `git diff -z`.

use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_ui::git_status::GitStatus;

use super::{git_statuses::GitStatuses, output::GitOutput, path::RepoPath, submodules::Submodule};

/// Что git знает об одном изменённом пути.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusEntry {
    /// Путь от корня репозитория.
    pub path: RepoPath,
    /// Прежний путь переименованного.
    pub original: Option<RepoPath>,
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
    /// Те же состояния по путям, вместе с подмодулями: по ним красятся имена.
    pub by_path: Arc<GitStatuses>,
}

impl RepositoryStatus {
    pub fn new(toplevel: PathBuf, entries: Vec<StatusEntry>, submodules: Vec<Submodule>) -> Self {
        let of_entries = |statuses: GitStatuses, root: &Path, entries: &[StatusEntry]| {
            let entries = entries.iter().map(|entry| (&entry.path, entry.status()));

            statuses.with_repository(root, entries)
        };
        let own = of_entries(GitStatuses::default(), &toplevel, &entries);
        let by_path = submodules.iter().fold(own, |statuses, submodule| {
            of_entries(statuses, &submodule.root, submodule.entries())
        });

        RepositoryStatus {
            toplevel,
            entries: Arc::new(entries),
            submodules: Arc::new(submodules),
            by_path: Arc::new(by_path),
        }
    }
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

/// Разбирает вывод `git status --porcelain=v2 -z`. За записью о переименовании следует прежний путь,
/// а путь к директории целиком git кончает на `/`.
pub(super) fn entries(output: &GitOutput) -> Vec<StatusEntry> {
    let mut records = output.records();
    let mut entries = Vec::new();
    while let Some(record) = records.next() {
        // Число полей до пути: путь может содержать пробелы.
        let (staged, unstaged, field_count) = match record {
            [b'1', _, staged, unstaged, ..] => (letter(*staged), letter(*unstaged), 9),
            [b'2', _, staged, unstaged, ..] => (letter(*staged), letter(*unstaged), 10),
            [b'u', ..] => (None, Some(GitStatus::Conflict), 11),
            [b'?', ..] => (None, Some(GitStatus::Untracked), 2),
            [b'!', ..] => (None, Some(GitStatus::Ignored), 2),
            _ => continue,
        };
        let original = record.starts_with(b"2").then(|| records.next()).flatten();
        let mut fields = record.splitn(field_count, |&byte| byte == b' ');
        if let Some(path) = fields.nth(field_count - 1).and_then(RepoPath::from_git) {
            entries.push(StatusEntry {
                path,
                original: original.and_then(RepoPath::from_git),
                staged,
                unstaged,
                commits: submodule_commits(record),
            });
        }
    }

    entries
}

/// Коммиты подмодуля из записи `1` или `2`: виды в последнем коммите и в индексе и хеши там же.
/// `None` - запись не о подмодуле.
fn submodule_commits(record: &[u8]) -> Option<SubmoduleCommits> {
    if !record.starts_with(b"1 ") && !record.starts_with(b"2 ") {
        return None;
    }
    let mut fields = record.split(|&byte| byte == b' ').skip(3);
    let (head_mode, index_mode) = (fields.next()?, fields.next()?);
    if head_mode != SUBMODULE_MODE && index_mode != SUBMODULE_MODE {
        return None;
    }
    let mut hashes = fields.skip(1);
    let mut commit = |mode: &[u8]| {
        let hash = std::str::from_utf8(hashes.next()?).ok()?;

        (mode == SUBMODULE_MODE).then(|| hash.to_owned())
    };

    Some(SubmoduleCommits {
        head: commit(head_mode),
        index: commit(index_mode),
    })
}

/// Вид подмодуля в деревьях и индексе git.
pub(super) const SUBMODULE_MODE: &[u8] = b"160000";

fn letter(letter: u8) -> Option<GitStatus> {
    Some(match letter {
        b'.' => return None,
        b'A' => GitStatus::Added,
        b'D' => GitStatus::Deleted,
        b'R' | b'C' => GitStatus::Renamed,
        _ => GitStatus::Modified,
    })
}

/// Сколько строк добавлено и удалено в файле.
pub type LineTotals = (usize, usize);

/// Сколько строк добавлено и удалено в каждом файле, из вывода `git diff --numstat -z`. У двоичных
/// файлов чисел нет, у переименованных берётся новый путь.
pub(super) fn line_totals(output: &GitOutput) -> BTreeMap<RepoPath, LineTotals> {
    let mut records = output.records();
    let mut totals = BTreeMap::new();
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, |&byte| byte == b'\t');
        let (Some(added), Some(deleted), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // У переименования путь пуст, а за ним идут прежний и новый.
        let path = match path {
            b"" => records.nth(1),
            path => Some(path),
        };
        if let Some(path) = path.and_then(RepoPath::from_git) {
            totals.insert(path, (line_count(added), line_count(deleted)));
        }
    }

    totals
}

/// Число строк из `--numstat`; вместо него у двоичного файла черта.
pub(super) fn line_count(count: &[u8]) -> usize {
    let count = std::str::from_utf8(count).ok();

    count.and_then(|count| count.parse().ok()).unwrap_or(0)
}

/// Изменённый файл из вывода `git diff --name-status -z`.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChange {
    pub status: GitStatus,
    pub path: RepoPath,
    /// Прежний путь переименованного или скопированного.
    pub original: Option<RepoPath>,
}

/// Изменённые файлы из вывода `git diff --name-status -z`: у переименования и копии прежний путь
/// стоит перед новым.
pub(super) fn file_changes<'a>(mut parts: impl Iterator<Item = &'a [u8]>) -> Vec<FileChange> {
    let mut changes = Vec::new();
    while let (Some(letter), Some(first)) = (parts.next(), parts.next()) {
        let has_original = letter.starts_with(b"R") || letter.starts_with(b"C");
        let (original, path) = match has_original {
            true => (Some(first), parts.next()),
            false => (None, Some(first)),
        };
        if let Some(path) = path.and_then(RepoPath::from_git) {
            changes.push(FileChange {
                status: of_letter(letter),
                path,
                original: original.and_then(RepoPath::from_git),
            });
        }
    }

    changes
}

/// Состояние файла по букве `git diff --name-status`.
fn of_letter(letter: &[u8]) -> GitStatus {
    match letter.first() {
        Some(b'A') => GitStatus::Added,
        Some(b'D') => GitStatus::Deleted,
        Some(b'R' | b'C') => GitStatus::Renamed,
        Some(b'U') => GitStatus::Conflict,
        _ => GitStatus::Modified,
    }
}

/// В файле больше этого строки не считаются.
const MAX_COUNTED_SIZE: u64 = 4 << 20;

/// Сколько всего байт читается ради чисел строк: счёт повторяется при каждом обновлении изменений, а
/// в проекте бывает целая директория больших файлов.
const MAX_COUNTED_TOTAL: u64 = 64 << 20;

/// По стольким первым байтам узнаётся двоичный файл, как в git.
const EXAMINED_SIZE: u64 = 8000;

/// Сколько строк в каждом из файлов `paths` каталога `root`. У двоичных, огромных, пропавших и тех, до
/// которых не хватило `MAX_COUNTED_TOTAL`, - ноль.
pub fn line_counts(root: &Path, paths: &[RepoPath]) -> Vec<usize> {
    line_counts_within(root, paths, MAX_COUNTED_TOTAL)
}

/// То же, но читается не больше `limit` байт.
fn line_counts_within(root: &Path, paths: &[RepoPath], limit: u64) -> Vec<usize> {
    let mut remaining_size = limit;
    let mut count = |path: &RepoPath| {
        let Some(path) = path.on_disk(root) else {
            return 0;
        };
        // Вместо ссылки git хранит её путь, и строк файла, на который она ведёт, у неё нет.
        let is_link = std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink());
        if is_link {
            return 0;
        }
        let max_size = remaining_size.min(MAX_COUNTED_SIZE);
        let Ok(mut file) = crate::infra::util::open_regular(&path, max_size) else {
            return 0;
        };
        let (mut bytes, mut is_text) = (Vec::new(), true);
        for size in [EXAMINED_SIZE, MAX_COUNTED_SIZE] {
            let size = size.min(max_size - bytes.len() as u64);
            is_text &=
                (&mut file).take(size).read_to_end(&mut bytes).is_ok() && !bytes.contains(&0);
            if !is_text {
                break;
            }
        }
        remaining_size -= bytes.len() as u64;
        if !is_text {
            return 0;
        }
        let breaks = bytes.iter().filter(|&&byte| byte == b'\n').count();

        breaks + usize::from(bytes.last().is_some_and(|&byte| byte != b'\n'))
    };

    paths.iter().map(&mut count).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        infra::process::LOCAL_TIMEOUT,
        vcs::{
            git, queries,
            test_repository::{ODD_NAMES, OddRepository, git as run, odd_path, odd_paths},
        },
    };

    fn read(output: &str) -> Vec<StatusEntry> {
        entries(&output.as_bytes().to_vec().into())
    }

    #[test]
    fn submodule_brings_its_recorded_commits() {
        let record = |modes: &str, letters: &str| {
            read(&format!(
                "1 {letters} SC.. {modes} 160000 aaa bbb lib/s b\0"
            ))
            .remove(0)
        };
        let commits = |head: Option<&str>, index: Option<&str>| {
            Some(SubmoduleCommits {
                head: head.map(str::to_owned),
                index: index.map(str::to_owned),
            })
        };
        let shifted = record("160000 160000", "MM");
        assert_eq!(shifted.path, "lib/s b".into());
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
        let entries = read(&records.join("\0"));
        let statuses: Vec<_> = (entries.iter())
            .map(|entry| (entry.path.clone(), entry.status()))
            .collect();
        assert_eq!(entries[4].original, Some("old.rs".into()));
        assert!(entries.iter().all(|entry| entry.commits.is_none()));
        assert_eq!(
            statuses,
            [
                ("src/a b.rs".into(), GitStatus::Modified),
                ("new.rs".into(), GitStatus::Added),
                ("staged.rs".into(), GitStatus::Modified),
                ("gone.rs".into(), GitStatus::Deleted),
                ("moved.rs".into(), GitStatus::Renamed),
                ("both.rs".into(), GitStatus::Conflict),
                ("notes.txt".into(), GitStatus::Untracked),
                ("fresh".into(), GitStatus::Untracked),
                ("vendor".into(), GitStatus::Ignored),
            ]
        );
    }

    /// Файл, добавленный в индекс не целиком, известен с обеих сторон.
    #[test]
    fn index_and_working_copy_are_told_apart() {
        let hash = "0".repeat(40);
        let record = format!("1 MM N... 100644 100644 100644 {hash} {hash} a.rs");
        let [entry] = &read(&record)[..] else {
            panic!("одна запись");
        };
        assert!(entry.is_partial());
        let staged_only = format!("1 A. N... 000000 100644 100644 {hash} {hash} b.rs");
        assert!(!read(&staged_only)[0].is_partial());
    }

    #[test]
    fn lines_of_new_files_are_counted() {
        let root = crate::infra::util::TempDir::new("line-counts");
        std::fs::write(root.join("a"), "1\n2\n3").unwrap();
        std::fs::write(root.join("b"), "1\n\0\n").unwrap();
        std::fs::write(root.join("c"), "").unwrap();
        let paths = ["a", "b", "c", "нет"].map(RepoPath::from);
        assert_eq!(line_counts(&root, &paths), [3, 0, 0, 0]);
    }

    /// Чтение ограничено и для всех файлов вместе, а от двоичного читается только начало.
    #[test]
    fn counted_files_share_one_limit() {
        let root = crate::infra::util::TempDir::new("line-counts-limit");
        let size = 3 * EXAMINED_SIZE;
        let text = "1\n".repeat(size as usize / 2);
        let lines = size as usize / 2;
        std::fs::write(root.join("picture"), [b"\0", text.as_bytes()].concat()).unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(root.join(name), &text).unwrap();
        }
        std::fs::write(root.join("small"), "1\n").unwrap();
        let paths = ["picture", "a", "b", "c", "small"].map(RepoPath::from);
        let counts = |limit| line_counts_within(&root, &paths, limit);
        assert_eq!(counts(MAX_COUNTED_TOTAL), [0, lines, lines, lines, 1]);
        // Двоичный занял `EXAMINED_SIZE`, третий текст не поместился, а маленький файл - да.
        let limit = EXAMINED_SIZE + 2 * size + 10;
        assert_eq!(counts(limit), [0, lines, lines, 0, 1]);
        assert_eq!(counts(0), [0; 5]);
    }

    #[test]
    fn line_totals_know_binary_and_renamed_files() {
        let output = "14\t2\tsrc/a b.rs\0-\t-\tlogo.png\x001\t0\t\0old.rs\0new.rs\0";
        let totals = line_totals(&output.as_bytes().to_vec().into());
        assert_eq!(
            totals.into_iter().collect::<Vec<_>>(),
            [
                ("logo.png".into(), (0, 0)),
                ("new.rs".into(), (1, 0)),
                ("src/a b.rs".into(), (14, 2)),
            ]
        );
    }

    #[test]
    fn every_name_has_its_state() {
        let repository = OddRepository::new("status-odd");
        let status = || git::answer(&repository.root, &queries::status(), LOCAL_TIMEOUT).unwrap();
        assert_eq!(status(), []);
        repository.edit_all("правка");
        std::fs::create_dir(repository.root.join("new\n dir")).unwrap();
        std::fs::write(repository.root.join("new\n dir/x"), "").unwrap();
        let (new, changed): (Vec<_>, Vec<_>) =
            (status().into_iter()).partition(|entry| entry.unstaged == Some(GitStatus::Untracked));
        let paths: Vec<RepoPath> = changed.into_iter().map(|entry| entry.path).collect();
        assert_eq!(paths, odd_paths());
        assert_eq!(new[0].path, "new\n dir".into());
        let totals = queries::index_totals(false);
        let totals = git::answer(&repository.root, &totals, LOCAL_TIMEOUT).unwrap();
        assert_eq!(totals.len(), ODD_NAMES.len());
        assert!(totals.values().all(|lines| *lines == (1, 0)));
    }

    /// Прежний путь переименования в каждом виде вывода стоит на своём месте.
    #[test]
    fn rename_between_odd_names_is_a_pair_in_every_output() {
        let repository = OddRepository::new("status-rename");
        let root = &repository.root;
        run(root, &["mv", "--", "-n", "a\nb2"]);
        let pair = (odd_path(b"a\nb2"), Some(odd_path(b"-n")));
        let status = git::answer(root, &queries::status(), LOCAL_TIMEOUT).unwrap();
        assert_eq!((status[0].path.clone(), status[0].original.clone()), pair);
        assert_eq!(status.len(), 1);
        let totals = git::answer(root, &queries::index_totals(true), LOCAL_TIMEOUT).unwrap();
        assert_eq!(
            totals.into_iter().collect::<Vec<_>>(),
            [(pair.0.clone(), (0, 0))]
        );
        for format in ["--name-status", "--raw"] {
            let diff = ["diff", "--cached", "-M", "-z", format];
            let output: GitOutput = run(root, &diff).into();
            // У `--raw` перед буквой состояния стоят виды и хеши.
            let parts = output.records().map(|part| match part {
                [b':', ..] => part.rsplit(|&byte| byte == b' ').next().unwrap(),
                part => part,
            });
            let changes = file_changes(parts);
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].status, GitStatus::Renamed);
            assert_eq!((changes[0].path.clone(), changes[0].original.clone()), pair);
        }
    }
}
