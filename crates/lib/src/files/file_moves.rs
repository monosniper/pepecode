//! Перенос и копирование файлов и папок, общие для перетаскивания, команд "вырезать", "копировать",
//! "вставить" и переименования. О занятых именах спрашивает окошко, с диском работает фоновый
//! поток.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::files::{
    Trash,
    file_undo::{UndoStep, fingerprint},
};
use crate::text::{Phrase, UiText, t};

/// Что делать с занятым или свободным местом назначения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CollisionPolicy {
    /// Проверка показала, что место свободно.
    Free,
    /// Место занято, нужно спросить пользователя.
    Taken,
    /// Записать под свободным именем копии ("имя копия.ext").
    Copy,
    /// Убрать занявший место файл в корзину и записать на его место.
    Replace,
    Skip,
}

/// Один путь: откуда, куда и что делать с местом назначения.
#[derive(Clone, Debug, PartialEq)]
pub struct TransferItem {
    pub from: PathBuf,
    pub to: PathBuf,
    pub policy: CollisionPolicy,
}

/// Перенос или копирование путей.
#[derive(Debug)]
pub struct Transfer {
    pub copy: bool,
    pub jobs: Vec<TransferItem>,
}

impl Transfer {
    /// Первый путь, о занятом месте которого надо спросить.
    pub fn first_collision(&self) -> Option<usize> {
        self.jobs
            .iter()
            .position(|job| job.policy == CollisionPolicy::Taken)
    }

    /// О скольких занятых местах ещё не принято решение.
    pub fn unresolved_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| job.policy == CollisionPolicy::Taken)
            .count()
    }

    /// Записывает ответ `policy` о первом занятом месте, а с `for_all` - и обо всех остальных.
    pub fn answer(&mut self, policy: CollisionPolicy, for_all: bool) {
        let collisions = self
            .jobs
            .iter_mut()
            .filter(|job| job.policy == CollisionPolicy::Taken);
        for job in collisions.take(if for_all { usize::MAX } else { 1 }) {
            job.policy = policy;
        }
    }
}

/// Места назначения для `paths` при переносе или копировании (`copy`) в папку `dir`. Путь внутри
/// другого из `paths` идёт вместе с ним. Перенос в ту же папку пропускается, а копия в той же папке
/// получает имя копии. `Err` - папку пытаются положить в неё саму или в её подпапку.
pub fn plan(paths: &[PathBuf], dir: &Path, copy: bool) -> Result<Vec<TransferItem>, &'static str> {
    let top_paths = paths.iter().filter(|path| {
        !paths
            .iter()
            .any(|other| other != *path && path.starts_with(other))
    });
    let mut jobs = Vec::new();
    for path in top_paths {
        if dir.starts_with(path) {
            return Err(match copy {
                true => t(UiText::CannotCopyIntoItself),
                false => t(UiText::CannotMoveIntoItself),
            });
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        let destination = dir.join(name);
        let policy = match (destination == *path, copy) {
            (true, false) => continue,
            (true, true) => CollisionPolicy::Copy,
            (false, _) => CollisionPolicy::Free,
        };
        jobs.push(TransferItem {
            from: path.clone(),
            to: destination,
            policy,
        });
    }

    Ok(jobs)
}

/// Имя `number`-й копии файла или папки `name`: "имя копия.ext", "имя копия 2.ext".
pub(crate) fn copy_name(name: &str, is_dir: bool, number: usize) -> String {
    let stem_end = name
        .rfind('.')
        .filter(|&dot| dot > 0 && !is_dir)
        .unwrap_or(name.len());
    let (stem, ext) = name.split_at(stem_end);

    Phrase::CopyName { stem, ext, number }.to_string()
}

/// Первое свободное на диске имя копии для `destination`.
fn free_copy(destination: &Path, is_dir: bool) -> PathBuf {
    let name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    (1..)
        .map(|number| destination.with_file_name(copy_name(&name, is_dir, number)))
        .find(|path| path.symlink_metadata().is_err())
        .expect("имена копий не кончаются")
}

/// Проверяет места назначения на диске: о занятом нужно будет спросить.
pub fn check(mut jobs: Vec<TransferItem>) -> Vec<TransferItem> {
    for job in &mut jobs {
        if job.policy == CollisionPolicy::Free && job.to.symlink_metadata().is_ok() {
            job.policy = CollisionPolicy::Taken;
        }
    }

    jobs
}

/// Копирует `from` в `to` со всем содержимым; ссылка копируется ссылкой.
fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    let file_type = from.symlink_metadata()?.file_type();
    if file_type.is_symlink() {
        return crate::platform::symlink(fs::read_link(from)?, to);
    }
    if !file_type.is_dir() {
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_all(&entry.path(), &to.join(entry.file_name()))?;
    }

    Ok(())
}

/// Переносит `from` в `to` переименованием, а между файловыми системами - копированием и удалением.
pub(crate) fn move_one(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_all(from, to)?;
            match from.symlink_metadata()?.is_dir() {
                true => fs::remove_dir_all(from),
                false => fs::remove_file(from),
            }
        }
        result => result,
    }
}

/// Переносит или копирует путь `job` и возвращает его новое место; `Ok(None)` - путь пропущен. Шаги
/// отмены дописываются в `undo` в обратном порядке.
pub fn transfer_one(
    job: &TransferItem,
    copy: bool,
    undo: &mut Vec<UndoStep>,
    trash: &dyn Trash,
) -> Result<Option<PathBuf>, String> {
    let is_dir = job.from.is_dir();
    // Переносимое лежит внутри того, что занимает место: вместе с ним оно ушло бы в корзину.
    if job.policy == CollisionPolicy::Replace && job.from.starts_with(&job.to) {
        return Err(Phrase::Exists(&crate::infra::util::name(&job.to)).to_string());
    }
    let destination = match job.policy {
        CollisionPolicy::Skip | CollisionPolicy::Taken => return Ok(None),
        CollisionPolicy::Copy => free_copy(&job.to, is_dir),
        CollisionPolicy::Replace => {
            if let Some(id) = trash.trash(&job.to)? {
                undo.push(UndoStep::Restore {
                    path: job.to.clone(),
                    id,
                });
            }
            job.to.clone()
        }
        CollisionPolicy::Free => job.to.clone(),
    };
    // Место могли занять уже после проверки: затирать его нельзя.
    if destination.symlink_metadata().is_ok() {
        return Err(Phrase::Exists(&crate::infra::util::name(&destination)).to_string());
    }
    let result = match copy {
        true => copy_all(&job.from, &destination),
        false => move_one(&job.from, &destination),
    };
    result.map_err(|error| {
        let name = crate::infra::util::name(&job.from);
        match error.kind() {
            io::ErrorKind::PermissionDenied => Phrase::NoRights(&name).to_string(),
            _ => format!("{name}: {error}"),
        }
    })?;
    undo.push(match copy {
        true => UndoStep::Trash {
            path: destination.clone(),
            mark: fingerprint(&destination),
        },
        false => UndoStep::Move {
            from: destination.clone(),
            to: job.from.clone(),
        },
    });

    Ok(Some(destination))
}

/// Папка, в которую попадёт перетаскиваемое: папка строки `row` (для файла - его папка), а над
/// остальной панелью (`is_over_panel`) - корень проекта.
pub fn drop_dir(
    tree: &pepe_core::Tree,
    row: Option<usize>,
    is_over_panel: bool,
) -> Option<PathBuf> {
    match row {
        Some(row) => {
            let node = tree.nodes().get(row)?;
            match node.dir {
                true => Some(node.path.clone()),
                false => node.path.parent().map(Path::to_owned),
            }
        }
        None if is_over_panel => Some(tree.root().to_owned()),
        None => None,
    }
}

/// Изменит ли что-нибудь перетаскивание `paths` в папку `dir`.
pub fn can_drop(paths: &[PathBuf], dir: &Path, copy: bool) -> bool {
    plan(paths, dir, copy).is_ok_and(|jobs| !jobs.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::SystemTrash, infra::util::TempDir};

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn plan_refuses_a_folder_into_itself_and_skips_what_is_already_there() {
        let into_self = plan(&paths(&["/p/src"]), Path::new("/p/src/app"), false);
        assert_eq!(into_self, Err("папку нельзя перенести в неё саму"));
        assert!(plan(&paths(&["/p/src"]), Path::new("/p/src"), true).is_err());
        // Перенос в ту же папку ничего не делает, а копия в ней получает имя копии.
        assert_eq!(
            plan(&paths(&["/p/a.rs"]), Path::new("/p"), false),
            Ok(vec![])
        );
        let copied = plan(&paths(&["/p/a.rs"]), Path::new("/p"), true).unwrap();
        assert_eq!(copied[0].policy, CollisionPolicy::Copy);
        // Путь внутри другого выделенного идёт вместе с ним; похожее имя - не внутри.
        let jobs = plan(
            &paths(&["/p/src", "/p/src/a.rs", "/p/srcx"]),
            Path::new("/q"),
            false,
        );
        let destinations: Vec<PathBuf> = jobs.unwrap().into_iter().map(|job| job.to).collect();
        assert_eq!(destinations, paths(&["/q/src", "/q/srcx"]));
    }

    #[test]
    fn copy_names_go_before_the_extension() {
        assert_eq!(copy_name("a.rs", false, 1), "a копия.rs");
        assert_eq!(copy_name("a.tar.gz", false, 2), "a.tar копия 2.gz");
        assert_eq!(copy_name(".env", false, 1), ".env копия");
        assert_eq!(copy_name("v1.2", true, 3), "v1.2 копия 3");
    }

    #[test]
    fn answers_go_to_one_or_all_taken_places() {
        let job = |policy| TransferItem {
            from: "/a".into(),
            to: "/b".into(),
            policy,
        };
        let mut transfer = Transfer {
            copy: false,
            jobs: vec![
                job(CollisionPolicy::Free),
                job(CollisionPolicy::Taken),
                job(CollisionPolicy::Taken),
            ],
        };
        assert_eq!(
            (transfer.first_collision(), transfer.unresolved_count()),
            (Some(1), 2)
        );
        transfer.answer(CollisionPolicy::Skip, false);
        assert_eq!(
            (transfer.first_collision(), transfer.unresolved_count()),
            (Some(2), 1)
        );
        transfer.answer(CollisionPolicy::Replace, true);
        assert_eq!(transfer.first_collision(), None);
        assert_eq!(transfer.jobs[2].policy, CollisionPolicy::Replace);
    }

    #[test]
    fn disk_work_moves_copies_and_keeps_both() {
        let dir = TempDir::new("moves");
        let (source, destination) = (dir.join("src"), dir.join("dst"));
        fs::create_dir_all(source.join("inner")).unwrap();
        fs::write(source.join("inner/a.rs"), "a").unwrap();
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("a.rs"), "old").unwrap();
        // Копия папки со всем содержимым.
        let jobs = check(plan(std::slice::from_ref(&source), &destination, true).unwrap());
        assert_eq!(jobs[0].policy, CollisionPolicy::Free);
        assert_eq!(
            transfer_one(&jobs[0], true, &mut Vec::new(), &SystemTrash),
            Ok(Some(destination.join("src")))
        );
        assert_eq!(
            fs::read_to_string(destination.join("src/inner/a.rs")).unwrap(),
            "a"
        );
        // О переносе на занятое место спрашивают; ответ "оставить оба" даёт имя копии.
        let moved_file = source.join("inner/a.rs");
        let mut jobs = check(plan(std::slice::from_ref(&moved_file), &destination, false).unwrap());
        assert_eq!(jobs[0].policy, CollisionPolicy::Taken);
        jobs[0].policy = CollisionPolicy::Copy;
        assert_eq!(
            transfer_one(&jobs[0], false, &mut Vec::new(), &SystemTrash),
            Ok(Some(destination.join("a копия.rs")))
        );
        assert!(!moved_file.exists());
        assert_eq!(fs::read_to_string(destination.join("a.rs")).unwrap(), "old");
        // Следующая копия в ту же папку получает следующее свободное имя.
        let jobs = check(plan(&[destination.join("a.rs")], &destination, true).unwrap());
        assert_eq!(
            transfer_one(&jobs[0], true, &mut Vec::new(), &SystemTrash),
            Ok(Some(destination.join("a копия 2.rs")))
        );
        // Пропущенный путь не трогается.
        jobs.iter()
            .for_each(|job| assert_ne!(job.policy, CollisionPolicy::Skip));
        let skipped = TransferItem {
            policy: CollisionPolicy::Skip,
            ..jobs[0].clone()
        };
        assert_eq!(
            transfer_one(&skipped, true, &mut Vec::new(), &SystemTrash),
            Ok(None)
        );
    }
}
