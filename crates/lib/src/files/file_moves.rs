//! Перенос и копирование файлов и папок: один путь для перетаскивания, вырезать/копировать/
//! вставить, пунктов меню и переименования. Занятые имена проверяются и разрешаются окошком,
//! работа с диском - в фоне.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use pepe_ui::draw::hits::{HitTarget, HitZone};

use crate::files::{
    Trash,
    file_undo::{UndoStep, fingerprint},
};
use crate::text::{Phrase, UiText, t};

/// Что делать с занятым или свободным местом назначения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CollisionPolicy {
    /// Место свободно (по проверке).
    Free,
    /// Место занято: спросить.
    Taken,
    /// Лечь под свободным именем копии ("имя копия.ext").
    Copy,
    /// Убрать занявшее в корзину и лечь на его место.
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

    /// Сколько занятых мест ещё не решено.
    pub fn unresolved_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| job.policy == CollisionPolicy::Taken)
            .count()
    }

    /// Ответ `take` о первом занятом месте; с `all` - и обо всех остальных.
    pub fn answer(&mut self, take: CollisionPolicy, all: bool) {
        let taken = self
            .jobs
            .iter_mut()
            .filter(|job| job.policy == CollisionPolicy::Taken);
        for job in taken.take(if all { usize::MAX } else { 1 }) {
            job.policy = take;
        }
    }
}

/// Куда лягут `from` при переносе или копировании (`copy`) в папку `dir`. Путь внутри другого
/// из `from` идёт вместе с ним; перенос туда, где путь уже лежит, ничего не делает, копия туда
/// же ложится под именем копии. `Err` - папку несут в неё саму или в её подпапку.
pub fn plan(from: &[PathBuf], dir: &Path, copy: bool) -> Result<Vec<TransferItem>, &'static str> {
    let tops = from.iter().filter(|path| {
        !from
            .iter()
            .any(|other| other != *path && path.starts_with(other))
    });
    let mut jobs = Vec::new();
    for path in tops {
        if dir.starts_with(path) {
            return Err(match copy {
                true => t(UiText::CannotCopyIntoItself),
                false => t(UiText::CannotMoveIntoItself),
            });
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        let to = dir.join(name);
        let take = match (to == *path, copy) {
            (true, false) => continue,
            (true, true) => CollisionPolicy::Copy,
            (false, _) => CollisionPolicy::Free,
        };
        jobs.push(TransferItem {
            from: path.clone(),
            to,
            policy: take,
        });
    }

    Ok(jobs)
}

/// Имя `number`-й копии файла или папки `name`: "имя копия.ext", "имя копия 2.ext".
pub(crate) fn copy_name(name: &str, dir: bool, number: usize) -> String {
    let stem = name
        .rfind('.')
        .filter(|&dot| dot > 0 && !dir)
        .unwrap_or(name.len());
    let (stem, ext) = name.split_at(stem);

    Phrase::CopyName { stem, ext, number }.to_string()
}

/// Первое свободное на диске имя копии для `to`.
fn free_copy(to: &Path, dir: bool) -> PathBuf {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|number| to.with_file_name(copy_name(&name, dir, number)))
        .find(|path| path.symlink_metadata().is_err())
        .expect("имена копий не кончаются")
}

/// Проверка мест назначения на диске: занятое помечается вопросом.
pub fn check(mut jobs: Vec<TransferItem>) -> Vec<TransferItem> {
    for job in &mut jobs {
        if job.policy == CollisionPolicy::Free && job.to.symlink_metadata().is_ok() {
            job.policy = CollisionPolicy::Taken;
        }
    }

    jobs
}

/// Копия `from` в `to` со всем содержимым; ссылка копируется ссылкой.
fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        return crate::platform::symlink(fs::read_link(from)?, to);
    }
    if !kind.is_dir() {
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_all(&entry.path(), &to.join(entry.file_name()))?;
    }

    Ok(())
}

/// Переносит `from` в `to`: переименованием, а между файловыми системами - копией и удалением.
pub(crate) fn move_one(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_all(from, to)?;
            match from.symlink_metadata()?.is_dir() {
                true => fs::remove_dir_all(from),
                false => fs::remove_file(from),
            }
        }
        done => done,
    }
}

/// Делает путь `job`; `Ok(None)` - пропущен, иначе - куда он лёг. Шаги отмены сделанного
/// дописываются в `undo` в обратном порядке.
pub fn transfer_one(
    job: &TransferItem,
    copy: bool,
    undo: &mut Vec<UndoStep>,
    bin: &dyn Trash,
) -> Result<Option<PathBuf>, String> {
    let dir = job.from.is_dir();
    // Занявшее место держит в себе переносимое: корзина унесла бы и его.
    if job.policy == CollisionPolicy::Replace && job.from.starts_with(&job.to) {
        return Err(Phrase::Exists(&crate::infra::util::name(&job.to)).to_string());
    }
    let to = match job.policy {
        CollisionPolicy::Skip | CollisionPolicy::Taken => return Ok(None),
        CollisionPolicy::Copy => free_copy(&job.to, dir),
        CollisionPolicy::Replace => {
            if let Some(id) = bin.trash(&job.to)? {
                undo.push(UndoStep::Restore {
                    path: job.to.clone(),
                    id,
                });
            }
            job.to.clone()
        }
        CollisionPolicy::Free => job.to.clone(),
    };
    // Место, занятое после проверки, не затирается.
    if to.symlink_metadata().is_ok() {
        return Err(Phrase::Exists(&crate::infra::util::name(&to)).to_string());
    }
    let done = match copy {
        true => copy_all(&job.from, &to),
        false => move_one(&job.from, &to),
    };
    done.map_err(|error| {
        let name = crate::infra::util::name(&job.from);
        match error.kind() {
            io::ErrorKind::PermissionDenied => Phrase::NoRights(&name).to_string(),
            _ => format!("{name}: {error}"),
        }
    })?;
    undo.push(match copy {
        true => UndoStep::Trash {
            path: to.clone(),
            mark: fingerprint(&to),
        },
        false => UndoStep::Move {
            from: to.clone(),
            to: job.from.clone(),
        },
    });

    Ok(Some(to))
}

/// Папка, в которую ляжет бросок над `hot` в части окна `zone`: папка строки (у файла - его
/// папка), над остальной панелью - корень проекта.
pub fn drop_dir(tree: &pepe_core::Tree, hot: HitTarget, zone: HitZone) -> Option<PathBuf> {
    match hot {
        HitTarget::Row(row) => {
            let node = tree.nodes().get(row)?;
            match node.dir {
                true => Some(node.path.clone()),
                false => node.path.parent().map(Path::to_owned),
            }
        }
        _ if zone == HitZone::Panel => Some(tree.root().to_owned()),
        _ => None,
    }
}

/// Бросок `paths` в папку `dir` что-то сделает.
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
        // Перенос туда же - ничего, копия туда же - под именем копии.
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
        let to: Vec<PathBuf> = jobs.unwrap().into_iter().map(|job| job.to).collect();
        assert_eq!(to, paths(&["/q/src", "/q/srcx"]));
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
        let job = |take| TransferItem {
            from: "/a".into(),
            to: "/b".into(),
            policy: take,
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
        let (src, dst) = (dir.join("src"), dir.join("dst"));
        fs::create_dir_all(src.join("inner")).unwrap();
        fs::write(src.join("inner/a.rs"), "a").unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join("a.rs"), "old").unwrap();
        // Копия папки со всем содержимым.
        let jobs = check(plan(std::slice::from_ref(&src), &dst, true).unwrap());
        assert_eq!(jobs[0].policy, CollisionPolicy::Free);
        assert_eq!(
            transfer_one(&jobs[0], true, &mut Vec::new(), &SystemTrash),
            Ok(Some(dst.join("src")))
        );
        assert_eq!(fs::read_to_string(dst.join("src/inner/a.rs")).unwrap(), "a");
        // Перенос на занятое место - вопрос; "оба оставить" - под именем копии.
        let from = src.join("inner/a.rs");
        let mut jobs = check(plan(std::slice::from_ref(&from), &dst, false).unwrap());
        assert_eq!(jobs[0].policy, CollisionPolicy::Taken);
        jobs[0].policy = CollisionPolicy::Copy;
        assert_eq!(
            transfer_one(&jobs[0], false, &mut Vec::new(), &SystemTrash),
            Ok(Some(dst.join("a копия.rs")))
        );
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(dst.join("a.rs")).unwrap(), "old");
        // Копия в ту же папку - следующее свободное имя копии.
        let jobs = check(plan(&[dst.join("a.rs")], &dst, true).unwrap());
        assert_eq!(
            transfer_one(&jobs[0], true, &mut Vec::new(), &SystemTrash),
            Ok(Some(dst.join("a копия 2.rs")))
        );
        // Пропущенное не трогается.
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
