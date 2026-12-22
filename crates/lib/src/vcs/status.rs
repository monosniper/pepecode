//! Состояния файлов в git для цвета имён: разбор вывода `git status --porcelain=v2 -z` и
//! `git diff --name-status`.

use std::path::{Path, PathBuf};

use pepe_ui::git_status::GitStatus;

/// Состояния файлов каталога; без блокировки индекса: вопрос не пишет в `.git` и не будит
/// слежку за ним.
pub const STATUS_COMMAND: [&str; 6] = [
    "--no-optional-locks",
    "status",
    "--porcelain=v2",
    "-z",
    "--ignored=matching",
    ".",
];

/// Разбирает ответ: корень репозитория, нулевой байт, вывод `git status --porcelain=v2 -z`
/// (записи через нулевой байт, у переименования следом - прежний путь; папку целиком git
/// пишет с `/` в конце).
pub fn parse(answer: &str) -> Vec<(PathBuf, GitStatus)> {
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
        let top = run(&["rev-parse", "--show-toplevel"]);
        let listed = run(&STATUS_COMMAND);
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
