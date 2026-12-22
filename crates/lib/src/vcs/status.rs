//! Определяет состояния файлов в git, по которым красятся их имена: разбирает вывод
//! `git status --porcelain=v2 -z` и `git diff --name-status`.

use std::path::{Path, PathBuf};

use pepe_ui::git_status::GitStatus;

/// Команда, которая спрашивает состояния файлов каталога. Индекс она не блокирует: иначе git писал
/// бы в `.git` и будил слежку за ним.
pub const STATUS_COMMAND: [&str; 6] = [
    "--no-optional-locks",
    "status",
    "--porcelain=v2",
    "-z",
    "--ignored=matching",
    ".",
];

/// Разбирает ответ, в котором стоят корень репозитория, нулевой байт и вывод
/// `git status --porcelain=v2 -z`. Записи вывода разделены нулевым байтом; за записью
/// о переименовании следует прежний путь, а путь к папке целиком git кончает на `/`.
pub fn parse(answer: &str) -> Vec<(PathBuf, GitStatus)> {
    let mut records = answer.split('\0');
    let Some(repository_root) = records
        .next()
        .filter(|repository_root| !repository_root.is_empty())
    else {
        return Vec::new();
    };
    let mut statuses = Vec::new();
    while let Some(record) = records.next() {
        // Число полей до пути: путь может содержать пробелы.
        let (status, field_count) = match record.as_bytes() {
            [b'1', _, staged, unstaged, ..] => {
                let status = match (staged, unstaged) {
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
        if let Some(path) = record.splitn(field_count, ' ').nth(field_count - 1) {
            statuses.push((
                Path::new(repository_root).join(path.trim_end_matches('/')),
                status,
            ));
        }
    }

    statuses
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

#[cfg(test)]
mod tests {
    use crate::infra::process::LOCAL_TIMEOUT;
    use crate::vcs::git;

    use super::*;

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
        let statuses = parse(&records.join("\0"));
        let path = |name: &str| Path::new("/r").join(name);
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
        assert!(parse("").is_empty());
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
        let mut statuses = parse(&format!("{}\0{output}", repository_root.trim_end()));
        statuses.sort_by(|a, b| a.0.cmp(&b.0));
        let repository_root = PathBuf::from(repository_root.trim_end());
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
