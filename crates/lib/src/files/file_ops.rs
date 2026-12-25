//! Действия с файлами и каталогами на диске: чтение каталога, создание, переименование, корзина,
//! перенос; проверка введённого имени и тексты ошибок.

use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use pepe_core::DiskEntry;

use crate::{
    files::{
        Trash,
        file_moves::{CollisionPolicy, Transfer, TransferItem, is_taken, transfer_one},
        file_undo::{FileOpResult, UndoStep, describe, fingerprint},
    },
    infra::util::name,
    text::{Phrase, UiText, t},
};

pub fn read(dir: &Path) -> io::Result<Vec<DiskEntry>> {
    fs::read_dir(dir)?
        .map(|entry| {
            let entry = entry?;

            Ok(DiskEntry {
                name: entry.file_name(),
                // Ссылка на каталог в дереве раскрывается, как сам каталог.
                dir: entry.path().is_dir(),
            })
        })
        .collect()
}

/// Имя из строки ввода без косой черты в конце. Косая черта допустима, только если `allows_nested`;
/// пустые части, `.` и `..` не допустимы никогда. `None` - имя не годится.
pub fn valid_name(input: &str, allows_nested: bool) -> Option<&str> {
    let name = input
        .strip_suffix('/')
        .filter(|_| allows_nested)
        .unwrap_or(input);
    let parts = || name.split('/');
    let is_plain = parts().all(|part| !part.is_empty() && part != "." && part != "..");

    (is_plain && (allows_nested || parts().count() == 1)).then_some(name)
}

/// Номер символа, на котором кончается имя без расширения; у директории и имени без точки - конец имени.
pub fn stem(name: &str, is_dir: bool) -> usize {
    let count = name.chars().count();
    match name.rfind('.').filter(|&dot| dot > 0 && !is_dir) {
        Some(dot) => name[..dot].chars().count(),
        None => count,
    }
}

/// Текст под полем имени, когда создать или переименовать в `path` не удалось.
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

/// Название действия `action` над `path` для отмены и строки статуса.
pub fn act(action: UiText, path: &Path) -> String {
    Phrase::Act {
        act: action,
        name: &name(path),
    }
    .to_string()
}

/// Название переноса, переименования или копирования (`copy`) пар `pairs`.
pub fn transferred_what(copy: bool, pairs: &[(PathBuf, PathBuf)]) -> String {
    match (copy, pairs) {
        (true, _) => describe(UiText::ActCopying, pairs),
        (false, [(old_path, new_path)]) if old_path.parent() == new_path.parent() => {
            describe(UiText::ActRenaming, pairs)
        }
        (false, _) => describe(UiText::ActMoving, pairs),
    }
}

/// Создаёт файл или директорию (`is_dir`) `path` вместе с недостающими каталогами. Если место занято,
/// возвращает ошибку.
pub fn create(path: PathBuf, is_dir: bool) -> Result<FileOpResult, String> {
    let top_created = (path.ancestors())
        .take_while(|path| path.symlink_metadata().is_err())
        .last()
        .unwrap_or(&path)
        .to_owned();
    let created = match is_dir {
        // Существующая директория тоже занимает место.
        true if path.symlink_metadata().is_ok() => Err(io::ErrorKind::AlreadyExists.into()),
        true => fs::create_dir_all(&path),
        false => (path.parent().map_or(Ok(()), fs::create_dir_all))
            .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&path))
            .map(|_| ()),
    };
    let created = created.map(|()| {
        let mark = fingerprint(&top_created);
        FileOpResult::Created(
            path.clone(),
            is_dir,
            vec![UndoStep::Trash {
                path: top_created.clone(),
                mark,
            }],
        )
    });

    created.map_err(|error| {
        // Каталоги, созданные ради несостоявшегося файла, не остаются; нижних могло и не быть.
        (path.ancestors().skip(1))
            .take_while(|dir| dir.starts_with(&top_created))
            .for_each(|dir| _ = fs::remove_dir(dir));

        refusal(&path, &error)
    })
}

/// Готовит переименование `old_path` в `new_path` как перенос в ту же директорию. Если имя занято,
/// возвращает ошибку.
pub fn rename_path(old_path: PathBuf, new_path: PathBuf) -> Result<FileOpResult, String> {
    if is_taken(&old_path, &new_path) {
        return Err(refusal(&new_path, &io::ErrorKind::AlreadyExists.into()));
    }
    let jobs = vec![TransferItem {
        from: old_path,
        to: new_path,
        policy: CollisionPolicy::Free,
    }];

    Ok(FileOpResult::DestinationsChecked(Transfer {
        copy: false,
        jobs,
    }))
}

/// Убирает `path` в корзину. Если вернуть его оттуда редактор не сможет, итог говорит об этом.
pub fn trash(path: PathBuf, trash: &dyn Trash) -> Result<FileOpResult, String> {
    trash.trash(&path).map(|id| {
        let notice = (id.is_none()).then(|| Phrase::NoTrashUndo(&name(&path)).to_string());
        let undo_step = id.map(|id| UndoStep::Restore {
            path: path.clone(),
            id,
        });
        FileOpResult::Trashed {
            path,
            undo: undo_step.into_iter().collect(),
            notice,
        }
    })
}

/// Переносит или копирует пути `transfer`; шаги отмены возвращает в обратном порядке.
pub fn transfer_paths(transfer: Transfer, trash: &dyn Trash) -> FileOpResult {
    let Transfer { copy, jobs } = transfer;
    let (mut pairs, mut errors, mut undo) = (Vec::new(), Vec::new(), Vec::new());
    for job in &jobs {
        match transfer_one(job, copy, &mut undo, trash) {
            Ok(Some(destination)) => pairs.push((job.from.clone(), destination)),
            Ok(None) => {}
            Err(error) => errors.push(error),
        }
    }
    undo.reverse();

    FileOpResult::Transferred {
        copy,
        pairs,
        failed: errors,
        undo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::util::TempDir;

    #[test]
    fn failed_creation_leaves_no_folders_of_its_own() {
        let dir = TempDir::new("create-failed");
        let long_name = "x".repeat(300);
        for is_dir in [false, true] {
            assert!(create(dir.join("a/b/").join(&long_name), is_dir).is_err());
            assert!(!dir.join("a").exists());
        }
        // До нижних каталогов дело не дошло: верхний всё равно убран.
        let deep = dir.join("a").join(&long_name).join("b/c");
        assert!(create(deep, true).is_err());
        assert!(!dir.join("a").exists());
        // Каталог, который уже был, остаётся, хотя и пуст.
        fs::create_dir(dir.join("a")).unwrap();
        assert!(create(dir.join("a/b").join(&long_name), false).is_err());
        assert_eq!(fs::read_dir(dir.join("a")).unwrap().count(), 0);
        assert!(create(dir.join("a"), false).is_err());
        assert!(dir.join("a").exists());
    }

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
