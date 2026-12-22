//! Действия с файлами и каталогами на диске: чтение каталога, создание, переименование, корзина,
//! перенос; имя из поля ввода и слова отказов.

use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use pepe_core::DiskEntry;

use crate::{
    files::{
        Trash,
        file_moves::{CollisionPolicy, Transfer, TransferItem, transfer_one},
        file_undo::{FileOpResult, UndoStep, describe, fingerprint},
    },
    infra::util::name,
    text::{Phrase, UiText, t},
};

/// Содержимое каталога `dir`.
pub fn read(dir: &Path) -> io::Result<Vec<DiskEntry>> {
    fs::read_dir(dir)?
        .map(|entry| {
            let entry = entry?;

            Ok(DiskEntry {
                name: entry.file_name(),
                // Ссылка на каталог раскрывается как каталог.
                dir: entry.path().is_dir(),
            })
        })
        .collect()
}

/// Имя из строки ввода: без пустых частей, без `.` и `..`; косая черта внутри имени и в конце
/// допустима, только если `nested`. `None` - имя не годится.
pub fn valid_name(typed: &str, nested: bool) -> Option<&str> {
    let name = typed.strip_suffix('/').filter(|_| nested).unwrap_or(typed);
    let parts = || name.split('/');
    let plain = parts().all(|part| !part.is_empty() && part != "." && part != "..");

    (plain && (nested || parts().count() == 1)).then_some(name)
}

/// Конец имени без расширения (номер символа); у папки и имени без точки - конец имени.
pub fn stem(name: &str, dir: bool) -> usize {
    let count = name.chars().count();
    match name.rfind('.').filter(|&dot| dot > 0 && !dir) {
        Some(dot) => name[..dot].chars().count(),
        None => count,
    }
}

/// Отказ создать или переименовать в `path` для строки под полем имени.
pub fn refusal(path: &Path, error: &io::Error) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into());
    match error.kind() {
        io::ErrorKind::AlreadyExists => Phrase::Exists(&name).to_string(),
        io::ErrorKind::PermissionDenied => t(UiText::NoWriteRights).into(),
        _ => error.to_string(),
    }
}

/// Название действия `act` над путём `path` для отмены и строки статуса.
pub fn act(act: UiText, path: &Path) -> String {
    Phrase::Act {
        act,
        name: &name(path),
    }
    .to_string()
}

/// Название переноса, переименования или копирования (`copy`) пар `pairs`.
pub fn transferred_what(copy: bool, pairs: &[(PathBuf, PathBuf)]) -> String {
    match (copy, pairs) {
        (true, _) => describe(UiText::ActCopying, pairs),
        (false, [(old, new)]) if old.parent() == new.parent() => {
            describe(UiText::ActRenaming, pairs)
        }
        (false, _) => describe(UiText::ActMoving, pairs),
    }
}

/// Создаёт файл или папку (`dir`) `path` с недостающими каталогами над ним; занятое место -
/// отказ.
pub fn create(path: PathBuf, dir: bool) -> Result<FileOpResult, String> {
    let top = (path.ancestors())
        .take_while(|path| path.symlink_metadata().is_err())
        .last()
        .unwrap_or(&path)
        .to_owned();
    let made = match dir {
        // Папка на месте существующей - тоже занятое место.
        true if path.symlink_metadata().is_ok() => Err(io::ErrorKind::AlreadyExists.into()),
        true => fs::create_dir_all(&path),
        false => (path.parent().map_or(Ok(()), fs::create_dir_all))
            .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&path))
            .map(|_| ()),
    };
    let made = made.map(|()| {
        let mark = fingerprint(&top);
        FileOpResult::Created(path.clone(), dir, vec![UndoStep::Trash { path: top, mark }])
    });

    made.map_err(|error| refusal(&path, &error))
}

/// Переименование `old` в `new` - перенос в ту же папку; занятое имя - отказ.
pub fn rename_path(old: PathBuf, new: PathBuf) -> Result<FileOpResult, String> {
    if new.symlink_metadata().is_ok() {
        return Err(refusal(&new, &io::ErrorKind::AlreadyExists.into()));
    }
    let jobs = vec![TransferItem {
        from: old,
        to: new,
        policy: CollisionPolicy::Free,
    }];

    Ok(FileOpResult::DestinationsChecked(Transfer {
        copy: false,
        jobs,
    }))
}

/// Убирает `path` в корзину.
pub fn trash(path: PathBuf, bin: &dyn Trash) -> Result<FileOpResult, String> {
    bin.trash(&path).map(|id| {
        let undo = id.map(|id| UndoStep::Restore {
            path: path.clone(),
            id,
        });
        FileOpResult::Trashed(path, undo.into_iter().collect())
    })
}

/// Переносит или копирует пути `transfer`; шаги отмены - в обратном порядке.
pub fn transfer_paths(transfer: Transfer, bin: &dyn Trash) -> FileOpResult {
    let Transfer { copy, jobs } = transfer;
    let (mut pairs, mut failed, mut undo) = (Vec::new(), Vec::new(), Vec::new());
    for job in &jobs {
        match transfer_one(job, copy, &mut undo, bin) {
            Ok(Some(to)) => pairs.push((job.from.clone(), to)),
            Ok(None) => {}
            Err(error) => failed.push(error),
        }
    }
    undo.reverse();

    FileOpResult::Transferred {
        copy,
        pairs,
        failed,
        undo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_name_stays_inside_its_directory() {
        assert_eq!(valid_name("a.rs", false), Some("a.rs"));
        assert_eq!(valid_name("dir/a.rs", true), Some("dir/a.rs"));
        assert_eq!(valid_name("dir/", true), Some("dir"));
        assert_eq!(valid_name("dir/a.rs", false), None);
        assert_eq!(valid_name("dir/", false), None);
        assert_eq!(valid_name("", true), None);
        assert_eq!(valid_name("/", true), None);
        assert_eq!(valid_name("../a", true), None);
        assert_eq!(valid_name("a//b", true), None);
        assert_eq!(valid_name("/etc/passwd", true), None);
        assert_eq!(valid_name(".", false), None);
    }
}
