//! Недописанное обновление ветки. Перемотку `git merge --ff-only` прервали: часть файлов рабочей
//! копии уже новая, а ветка и индекс прежние. Для git это правки пользователя, и повторить
//! перемотку он отказывается.

use pepe_core::visible_path;
use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path};

use crate::{
    infra::failure::Failure,
    platform::running_commands,
    text::{Phrase, UiText, shown},
    vcs::git,
};

/// Аргументы команды, которая сравнивает деревья `old` и `new`; вывод разбирает `tree_changes`.
pub fn tree_changes_command<'a>(old: &'a str, new: &'a str) -> [&'a str; 8] {
    [
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--no-renames",
        "--no-abbrev",
        old,
        new,
    ]
}

/// Файл в дереве git: права и хеш содержимого.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeFile {
    pub mode: String,
    pub hash: String,
}

/// Файлы, которые различаются в двух деревьях, и каковы они в новом; `None` - там файла нет.
pub type TreeChanges = BTreeMap<String, Option<TreeFile>>;

/// Права, которыми git обозначает отсутствие файла.
const NO_FILE: &str = "000000";

pub fn tree_changes(output: &str) -> TreeChanges {
    let mut fields = output.split_terminator('\0');
    let mut changes = TreeChanges::new();
    while let (Some(versions), Some(path)) = (fields.next(), fields.next()) {
        let mut versions = versions.split(' ');
        let (Some(mode), Some(hash)) = (versions.nth(1), versions.nth(1)) else {
            continue;
        };
        let file = (mode != NO_FILE).then(|| TreeFile {
            mode: mode.to_owned(),
            hash: hash.to_owned(),
        });
        changes.insert(path.to_owned(), file);
    }

    changes
}

/// Как далеко зашла запись файлов нового коммита.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateProgress {
    /// Файлы, которые уже такие, как в новом коммите.
    pub written: Vec<String>,
    /// Файлы, на которых запись оборвалась: прежний удалён, а новый не записан или записан не до
    /// конца. Своего содержимого в них нет.
    pub cut_off: Vec<String>,
    /// Файлы, которые меняет обновление, но в них не прежняя и не новая версия.
    pub foreign: Vec<String>,
    /// Сколько файлов изменено помимо обновления: оно их не касается.
    pub untouched_count: usize,
    /// Сколько файлов меняет обновление.
    pub total: usize,
}

/// Сравнивает рабочую копию с новым коммитом. `copy` и `target` - отличия рабочей копии и нового
/// коммита от прежнего; `is_start_of` отвечает, начало ли первое содержимое (хеш) второго.
pub fn progress(
    copy: &TreeChanges,
    target: &TreeChanges,
    is_start_of: impl Fn(&str, &str) -> bool,
) -> UpdateProgress {
    let mut progress = UpdateProgress {
        total: target.len(),
        ..UpdateProgress::default()
    };
    for (path, file) in copy {
        let Some(target_file) = target.get(path) else {
            progress.untouched_count += 1;
            continue;
        };
        let paths = match (file, target_file) {
            _ if file == target_file => &mut progress.written,
            (None, Some(_)) => &mut progress.cut_off,
            (Some(file), Some(target_file)) if is_start_of(&file.hash, &target_file.hash) => {
                &mut progress.cut_off
            }
            _ => &mut progress.foreign,
        };
        paths.push(path.clone());
    }

    progress
}

/// Команды git, которые живут долго и индекса не меняют.
const BACKGROUND_COMMANDS: [&str; 2] = ["cat-file", "fsmonitor--daemon"];

/// Убирает замок индекса, который оставил убитый git. Ошибка - в рабочей копии `toplevel` ещё
/// работает другая команда git, и замок может быть её.
pub fn release_index(toplevel: &Path, git_dir: &Path) -> Result<(), Failure> {
    let lock = git_dir.join("index.lock");
    if lock.symlink_metadata().is_err() {
        return Ok(());
    }
    let is_background = |command: &Vec<String>| {
        // Первое слово - сама программа.
        let arguments = command.get(1..).unwrap_or_default();
        let name = arguments.get(git::command_index(arguments));

        name.is_some_and(|name| BACKGROUND_COMMANDS.contains(&name.as_str()))
    };
    let is_abandoned = running_commands("git", toplevel)
        .is_some_and(|commands| commands.iter().all(is_background));
    if !is_abandoned {
        return Err(UiText::GitStillRunning.into());
    }
    match fs::remove_file(&lock) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(Failure::from(error).of(Phrase::ShownPath(shown(visible_path(&lock)))))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::infra::util::TempDir;

    /// Замок убитой команды убирается, а пока git в рабочей копии работает - нет. Служебный
    /// процесс чтения объектов замков не держит.
    #[test]
    fn only_an_abandoned_index_lock_is_removed() {
        let root = TempDir::new("index-lock");
        let git = |arguments: &[&str]| {
            let mut command = Command::new("git");
            command
                .args(arguments)
                .current_dir(&*root)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null());

            command.spawn().unwrap()
        };
        git(&["init", "-q"]).wait().unwrap();
        let git_dir = root.join(".git");
        assert_eq!(release_index(&root, &git_dir), Ok(()), "замка нет");
        let lock = git_dir.join("index.lock");
        fs::write(&lock, "").unwrap();
        let mut hashing = git(&["hash-object", "--stdin"]);
        // Система называет программу процесса, как только он её запустил.
        while running_commands("git", &root).unwrap().is_empty() {
            std::thread::yield_now();
        }
        let refusal = UiText::GitStillRunning;
        assert_eq!(release_index(&root, &git_dir), Err(refusal.into()));
        assert!(lock.exists());
        drop(hashing.stdin.take());
        hashing.wait().unwrap();
        let mut reading = git(&["cat-file", "--batch"]);
        while running_commands("git", &root).unwrap().is_empty() {
            std::thread::yield_now();
        }
        assert_eq!(release_index(&root, &git_dir), Ok(()));
        assert!(!lock.exists());
        drop(reading.stdin.take());
        reading.wait().unwrap();
    }

    fn changes(files: &[(&str, &str)]) -> TreeChanges {
        let file = |hash: &str| TreeFile {
            mode: "100644".into(),
            hash: hash.into(),
        };
        let files = files.iter().map(|&(path, hash)| {
            let file = (!hash.is_empty()).then(|| file(hash));

            (path.to_owned(), file)
        });

        files.collect()
    }

    #[test]
    fn raw_difference_is_read_with_deleted_files() {
        let (old, new, none) = ("a".repeat(40), "b".repeat(40), "0".repeat(40));
        let output = format!(
            ":100644 100755 {old} {new} M\0один два.txt\0:100644 000000 {old} {none} D\0нет\0"
        );
        let changed = TreeFile {
            mode: "100755".into(),
            hash: new,
        };
        let expected = [
            ("один два.txt".to_owned(), Some(changed)),
            ("нет".to_owned(), None),
        ];
        assert_eq!(tree_changes(&output), expected.into());
        assert_eq!(tree_changes(""), TreeChanges::new());
    }

    #[test]
    fn files_are_told_apart_by_the_version_they_hold() {
        let target = changes(&[
            ("новый", "n1"),
            ("удалённый", ""),
            ("пропавший", "n2"),
            ("начатый", "n3"),
            ("правленый", "n4"),
            ("правленый, а в новом удалённый", ""),
            ("нетронутый", "n5"),
        ]);
        let copy = changes(&[
            ("новый", "n1"),
            ("удалённый", ""),
            ("пропавший", ""),
            ("начатый", "начало n3"),
            ("правленый", "своё"),
            ("правленый, а в новом удалённый", "своё"),
            ("посторонний", "своё"),
        ]);
        let is_start_of = |start: &str, whole: &str| start == format!("начало {whole}");
        let expected = UpdateProgress {
            written: vec!["новый".into(), "удалённый".into()],
            cut_off: vec!["начатый".into(), "пропавший".into()],
            foreign: vec!["правленый".into(), "правленый, а в новом удалённый".into()],
            untouched_count: 1,
            total: 7,
        };
        assert_eq!(progress(&copy, &target, is_start_of), expected);
    }
}
