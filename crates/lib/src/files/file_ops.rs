//! Действия с файлами и каталогами на диске: чтение каталога, создание, переименование, корзина,
//! перенос; проверка введённого имени и тексты ошибок.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use pepe_core::DiskEntry;

use crate::{
    files::{
        Trash,
        file_moves::{
            CollisionPolicy, Transfer, TransferItem, TransferredPath, is_taken, transfer_one,
        },
        file_undo::{FileOpResult, UndoStep, describe, fingerprint, label_restores},
    },
    infra::{failure::Failure, util::name},
    text::{Phrase, UiText, Wording, shown},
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

/// Номер символа, на котором кончается имя без расширения; у директории и имени без точки - конец
/// имени.
pub fn stem(name: &str, is_dir: bool) -> usize {
    let count = name.chars().count();
    match name.rfind('.').filter(|&dot| dot > 0 && !is_dir) {
        Some(dot) => name[..dot].chars().count(),
        None => count,
    }
}

/// Текст под полем имени, когда создать или переименовать в `path` не удалось.
pub fn refusal(path: &Path, error: io::Error) -> Failure {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into());
    match error.kind() {
        io::ErrorKind::AlreadyExists => Phrase::Exists(shown(name)).into(),
        io::ErrorKind::PermissionDenied => UiText::NoWriteRights.into(),
        _ => error.into(),
    }
}

/// Название действия `action` над `path` для отмены и строки статуса.
pub fn act(action: UiText, path: &Path) -> Wording {
    Phrase::Act {
        act: action,
        name: name(path).into(),
    }
    .into()
}

/// Название переноса, переименования или копирования (`copy`) пар `pairs`.
pub fn transferred_what(copy: bool, pairs: &[(PathBuf, PathBuf)]) -> Wording {
    match (copy, pairs) {
        (true, _) => describe(UiText::ActCopying, pairs),
        (false, [(old_path, new_path)]) if old_path.parent() == new_path.parent() => {
            describe(UiText::ActRenaming, pairs)
        }
        (false, _) => describe(UiText::ActMoving, pairs),
    }
}

/// Создаёт директорию `path` вместе с недостающими каталогами. Если место занято, возвращает
/// ошибку.
pub fn create_folder(path: PathBuf) -> Result<FileOpResult, Failure> {
    let top_created = (path.ancestors())
        .take_while(|path| path.symlink_metadata().is_err())
        .last()
        .unwrap_or(&path)
        .to_owned();
    let creation_result = match path.symlink_metadata() {
        // Существующая директория тоже занимает место.
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(_) => fs::create_dir_all(&path),
    };
    let creation_result = creation_result.map(|()| {
        let mark = fingerprint(&top_created);
        FileOpResult::Created(
            path.clone(),
            true,
            vec![UndoStep::Trash {
                path: top_created.clone(),
                mark,
            }],
        )
    });

    creation_result.map_err(|error| {
        // Каталоги, созданные ради несостоявшейся директории, не остаются; нижних могло и не быть.
        (path.ancestors().skip(1))
            .take_while(|dir| dir.starts_with(&top_created))
            .for_each(|dir| _ = fs::remove_dir(dir));

        refusal(&path, error)
    })
}

/// Готовит переименование `old_path` в `new_path` как перенос в ту же директорию. Если имя занято,
/// возвращает ошибку.
pub fn rename_path(old_path: PathBuf, new_path: PathBuf) -> Result<Transfer, Failure> {
    if is_taken(&old_path, &new_path) {
        return Err(refusal(&new_path, io::ErrorKind::AlreadyExists.into()));
    }
    let jobs = vec![TransferItem {
        from: old_path,
        to: new_path,
        policy: CollisionPolicy::Free,
    }];

    Ok(Transfer { copy: false, jobs })
}

/// Название удаления путей `paths`.
pub fn trashed_what(paths: &[PathBuf]) -> Wording {
    match paths {
        [path] => act(UiText::ActDeleting, path),
        _ => Phrase::ActCount {
            act: UiText::ActDeleting,
            count: paths.len(),
        }
        .into(),
    }
}

/// Убирает `paths` в корзину. Если вернуть какой-то оттуда редактор не сможет, итог говорит об
/// этом. Ошибка - не убран ни один.
pub fn trash(paths: Vec<PathBuf>, trash: &dyn Trash) -> Result<FileOpResult, Failure> {
    let (mut trashed_paths, mut errors, mut undo) = (Vec::new(), Vec::new(), Vec::new());
    let mut notice = None;
    for path in paths {
        match trash.discard(&path) {
            Ok(()) => trashed_paths.push(path),
            Err(error) => errors.push(error),
        }
    }
    if trashed_paths.is_empty() {
        return Err(Failure::several(&errors));
    }
    for (path, label) in trashed_paths.iter().zip(trash.labels(&trashed_paths)) {
        match label {
            Some(id) => undo.push(UndoStep::Restore {
                path: path.clone(),
                id,
            }),
            None => {
                let message = || Phrase::NoTrashUndo(shown(name(path)));
                notice.get_or_insert_with(message);
            }
        }
    }

    Ok(FileOpResult::Trashed {
        paths: trashed_paths,
        errors,
        undo,
        notice,
    })
}

/// Переносит или копирует пути `transfer`; шаги отмены возвращает в обратном порядке.
pub fn transfer_paths(transfer: Transfer, trash: &dyn Trash) -> FileOpResult {
    let copy = transfer.copy;

    transfer_each(transfer, trash, |job, undo| {
        transfer_one(job, copy, undo, trash)
    })
}

/// `transfer_paths`, который каждый путь переносит функцией `transfer_path`.
fn transfer_each(
    transfer: Transfer,
    trash: &dyn Trash,
    transfer_path: impl Fn(
        &TransferItem,
        &mut Vec<UndoStep>,
    ) -> Result<Option<TransferredPath>, Failure>,
) -> FileOpResult {
    let Transfer { copy, jobs } = transfer;
    let (mut pairs, mut errors, mut undo) = (Vec::new(), Vec::new(), Vec::new());
    for job in &jobs {
        match transfer_path(job, &mut undo) {
            Ok(Some(transferred)) => {
                pairs.push((job.from.clone(), transferred.destination));
                errors.extend(transferred.remains);
            }
            Ok(None) => {}
            Err(error) => errors.push(error),
        }
    }
    label_restores(&mut undo, trash);
    undo.reverse();

    FileOpResult::Transferred {
        copy,
        pairs,
        errors,
        undo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        files::tests::{CountingTrash, NoTrash},
        infra::util::TempDir,
    };

    /// Сколько бы файлов ни заменила копия, список корзины ради их меток читается один раз.
    #[test]
    fn trash_is_listed_once_for_all_replaced_files() {
        let dir = TempDir::new("replaced");
        let job = |name: &str| {
            let (from, to) = (dir.join(name), dir.join(format!("new-{name}")));
            fs::write(&from, "new").unwrap();
            fs::write(&to, "old").unwrap();

            TransferItem {
                from,
                to,
                policy: CollisionPolicy::Replace,
            }
        };
        let transfer = Transfer {
            copy: true,
            jobs: vec![job("a"), job("b")],
        };
        let trash = CountingTrash::default();
        let result = transfer_paths(transfer, &trash);
        let FileOpResult::Transferred { errors, undo, .. } = result else {
            panic!("не копирование");
        };
        assert_eq!(errors, []);
        assert_eq!(trash.list_count.get(), 1);
        let restored: Vec<_> = (undo.into_iter())
            .filter_map(|step| match step {
                UndoStep::Restore { path, id } => Some((path, id)),
                _ => None,
            })
            .collect();
        let place = |name: &str| (dir.join(name), dir.join(name).into());
        assert_eq!(restored, [place("new-b"), place("new-a")]);
    }

    /// Прежнее место не очищено, но на новом путь лежит целиком: об ошибке сказано, а вкладки
    /// переезжают.
    #[test]
    fn path_whose_source_remains_is_moved_and_told_about() {
        let job = |name: &str| TransferItem {
            from: name.into(),
            to: format!("new/{name}").into(),
            policy: CollisionPolicy::Free,
        };
        let transfer = Transfer {
            copy: false,
            jobs: vec![job("a"), job("b")],
        };
        let result = transfer_each(transfer, &NoTrash, |job, _| {
            Ok(Some(TransferredPath {
                destination: job.to.clone(),
                remains: job.from.ends_with("a").then(|| UiText::NoDiskSpace.into()),
            }))
        });
        let FileOpResult::Transferred { pairs, errors, .. } = result else {
            panic!("не перенос");
        };
        let pair = |name: &str| (name.into(), format!("new/{name}").into());
        assert_eq!(pairs, [pair("a"), pair("b")]);
        assert_eq!(errors, [Failure::from(UiText::NoDiskSpace)]);
    }

    #[test]
    fn trash_is_listed_once_for_all_paths() {
        let trash_bin = CountingTrash::default();
        let result = trash(
            ["a", "full", "c", "d"].map(PathBuf::from).into(),
            &trash_bin,
        );
        let FileOpResult::Trashed {
            paths,
            errors,
            undo,
            notice,
        } = result.unwrap()
        else {
            panic!("не удаление");
        };
        assert_eq!(trash_bin.list_count.get(), 1);
        assert_eq!(paths, ["a", "c", "d"].map(PathBuf::from));
        assert_eq!(errors, [Failure::from(UiText::NoDiskSpace)]);
        let restored = |name: &str| UndoStep::Restore {
            path: name.into(),
            id: name.into(),
        };
        assert_eq!(undo, [restored("a"), restored("d")]);
        assert_eq!(notice, Some(Phrase::NoTrashUndo("c".into())));
    }

    #[test]
    fn failed_creation_leaves_no_folders_of_its_own() {
        let dir = TempDir::new("create-failed");
        let long_name = "x".repeat(300);
        assert!(create_folder(dir.join("a/b/").join(&long_name)).is_err());
        assert!(!dir.join("a").exists());
        // До нижних каталогов дело не дошло: верхний всё равно убран.
        let deep = dir.join("a").join(&long_name).join("b/c");
        assert!(create_folder(deep).is_err());
        assert!(!dir.join("a").exists());
        // Каталог, который уже был, остаётся, хотя и пуст.
        fs::create_dir(dir.join("a")).unwrap();
        assert!(create_folder(dir.join("a/b").join(&long_name)).is_err());
        assert_eq!(fs::read_dir(dir.join("a")).unwrap().count(), 0);
        assert!(create_folder(dir.join("a")).is_err());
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
