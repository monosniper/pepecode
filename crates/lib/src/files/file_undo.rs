//! Отмена действий с файлами на диске: переноса, копирования, переименования, создания, удаления в
//! корзину.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::files::{RestoreError, Trash, file_moves::Transfer};
use crate::infra::util::name;
use crate::text::{Phrase, UiText};

/// Что сделано с файлом или каталогом на диске.
#[derive(Debug)]
pub enum FileOpResult {
    /// Создан файл или каталог (`true`); третье поле - шаги отмены.
    Created(PathBuf, bool, Vec<UndoStep>),
    /// Места назначения переноса или копирования проверены.
    DestinationsChecked(Transfer),
    /// Пути перенесены или скопированы (`copy`): пары прежнего и нового пути, ошибки, шаги отмены.
    Transferred {
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        failed: Vec<String>,
        undo: Vec<UndoStep>,
    },
    /// Путь убран в корзину; второе поле - шаги отмены.
    Trashed(PathBuf, Vec<UndoStep>),
    /// Отмена или повтор выполнены.
    Undone(UndoOutcome),
}

/// Отпечаток файла или папки со всем содержимым: время последней правки, число путей, размер в
/// байтах.
pub type Fingerprint = (SystemTime, u64, u64);

/// Шаг отмены или повтора на диске. Выполненный шаг даёт обратный себе.
#[derive(Clone, Debug, PartialEq)]
pub enum UndoStep {
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// Убрать в корзину, если отпечаток пути всё ещё равен `mark`. Без `mark` неизвестно, менялся ли
    /// путь, и он остаётся.
    Trash {
        path: PathBuf,
        mark: Option<Fingerprint>,
    },
    /// Вернуть из корзины (`id` - метка в ней) на место `path`.
    Restore {
        path: PathBuf,
        id: std::ffi::OsString,
    },
}

/// Итог отмены (`is_undo`) или повтора: что изменилось на диске, обратные шаги, невыполненные шаги
/// и ошибка.
#[derive(Debug)]
pub struct UndoOutcome {
    pub what: String,
    pub is_undo: bool,
    pub effects: Vec<FileOpResult>,
    pub inverse: Vec<UndoStep>,
    pub remaining: Vec<UndoStep>,
    pub failed: Option<String>,
}

/// Действие, которое можно отменить: его название и шаги отмены по порядку.
#[derive(Clone, Debug)]
pub struct UndoRecord {
    pub what: String,
    pub steps: Vec<UndoStep>,
}

/// История действий с файлами.
#[derive(Debug, Default)]
pub struct FileUndoHistory {
    pub undo: Vec<UndoRecord>,
    pub redo: Vec<UndoRecord>,
    /// Отмена или повтор сейчас выполняются на диске.
    pub busy: bool,
}

impl FileUndoHistory {
    /// Записывает новое действие `what` с шагами отмены `steps`. Прежние отменённые действия
    /// повторить уже нельзя.
    pub fn record(&mut self, what: String, steps: Vec<UndoStep>) {
        if steps.is_empty() {
            return;
        }
        self.undo.push(UndoRecord { what, steps });
        self.redo.clear();
    }
}

/// Выполняет шаги записи по порядку до первой ошибки.
pub fn run(record: UndoRecord, is_undo: bool, trash: &dyn Trash) -> UndoOutcome {
    let mut outcome = UndoOutcome {
        what: record.what,
        is_undo,
        effects: Vec::new(),
        inverse: Vec::new(),
        remaining: Vec::new(),
        failed: None,
    };
    let mut steps = record.steps.into_iter();
    for step in steps.by_ref() {
        match run_step(&step, trash) {
            Ok((effect, inverse)) => {
                outcome.effects.push(effect);
                outcome.inverse.splice(0..0, inverse);
            }
            Err(reason) => {
                outcome.failed = Some(reason);
                outcome.remaining.push(step);
                break;
            }
        }
    }
    outcome.remaining.extend(steps);

    outcome
}

/// Выполняет шаг и возвращает, что изменилось на диске, и обратный шаг. Путь, который с тех пор
/// изменили или заняли, не трогает.
fn run_step(
    step: &UndoStep,
    trash: &dyn Trash,
) -> Result<(FileOpResult, Option<UndoStep>), String> {
    let exists = |path: &Path| path.symlink_metadata().is_ok();
    match step {
        UndoStep::Move { from, to } => {
            if !exists(from) {
                return Err(Phrase::NotInPlace(&name(from)).to_string());
            }
            if exists(to) {
                return Err(Phrase::PlaceTaken(&name(to)).to_string());
            }
            crate::files::file_moves::move_one(from, to).map_err(|error| error.message(from))?;
            let effect = FileOpResult::Transferred {
                copy: false,
                pairs: vec![(from.clone(), to.clone())],
                failed: Vec::new(),
                undo: Vec::new(),
            };
            let inverse = UndoStep::Move {
                from: to.clone(),
                to: from.clone(),
            };

            Ok((effect, Some(inverse)))
        }
        UndoStep::Trash {
            path,
            mark: saved_mark,
        } => {
            if !exists(path) {
                return Err(Phrase::Gone(&name(path)).to_string());
            }
            if saved_mark.is_none() || fingerprint(path) != *saved_mark {
                return Err(Phrase::ChangedSince(&name(path)).to_string());
            }
            let id = trash.trash(path)?;
            let inverse = id.map(|id| UndoStep::Restore {
                path: path.clone(),
                id,
            });

            Ok((FileOpResult::Trashed(path.clone(), Vec::new()), inverse))
        }
        UndoStep::Restore { path, id } => {
            if exists(path) {
                return Err(Phrase::PlaceTaken(&name(path)).to_string());
            }
            trash.restore(id).map_err(|error| match error {
                RestoreError::Missing => Phrase::NotInTrash(&name(path)).to_string(),
                RestoreError::Failed(reason) => format!("{}: {reason}", name(path)),
            })?;
            let inverse = UndoStep::Trash {
                path: path.clone(),
                mark: fingerprint(path),
            };

            Ok((
                FileOpResult::Created(path.clone(), path.is_dir(), Vec::new()),
                Some(inverse),
            ))
        }
    }
}

/// Отпечаток `path` со всем содержимым. По символическим ссылкам не ходит.
pub fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let metadata = path.symlink_metadata().ok()?;
    let mut total = (metadata.modified().ok()?, 1, metadata.len());
    if metadata.is_dir() {
        for entry in fs::read_dir(path).ok()? {
            let (time, count, bytes) = fingerprint(&entry.ok()?.path())?;
            total = (total.0.max(time), total.1 + count, total.2 + bytes);
        }
    }

    Some(total)
}

/// Название действия над парами путей для строки статуса.
pub fn describe(action: UiText, pairs: &[(PathBuf, PathBuf)]) -> String {
    match pairs {
        [(old_path, _)] => Phrase::Act {
            act: action,
            name: &name(old_path),
        }
        .to_string(),
        _ => Phrase::ActCount {
            act: action,
            count: pairs.len(),
        }
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::SystemTrash, infra::util::TempDir};

    #[test]
    fn run_keeps_the_steps_after_a_refusal() {
        let dir = TempDir::new("undo-run");
        fs::write(dir.join("a"), "a").unwrap();
        let step = |from: &str, to: &str| UndoStep::Move {
            from: dir.join(from),
            to: dir.join(to),
        };
        let record = UndoRecord {
            what: "перенос".into(),
            steps: vec![step("a", "b"), step("x", "y"), step("b", "c")],
        };
        let outcome = run(record, true, &SystemTrash);
        assert!(dir.join("b").exists());
        assert_eq!(outcome.inverse, vec![step("b", "a")]);
        assert_eq!(outcome.remaining, vec![step("x", "y"), step("b", "c")]);
        assert_eq!(outcome.failed.as_deref(), Some("x уже не на месте"));
    }

    #[test]
    fn path_without_a_fingerprint_is_not_trashed() {
        struct NoTrash;

        impl Trash for NoTrash {
            fn trash(&self, path: &Path) -> Result<Option<std::ffi::OsString>, String> {
                panic!("в корзину: {}", path.display())
            }

            fn restore(&self, _: &std::ffi::OsStr) -> Result<(), RestoreError> {
                Ok(())
            }
        }

        // Путь к самой глубокой папке длиннее предела системы, поэтому отпечатка у `closed` нет.
        let dir = TempDir::new("undo-unmarked");
        let deep_path = |root: &str| {
            let mut path = dir.join(root);
            path.extend(std::iter::repeat_n("папка".repeat(20), 15));

            path
        };
        fs::create_dir_all(deep_path("closed")).unwrap();
        fs::create_dir_all(deep_path("rest")).unwrap();
        fs::rename(dir.join("rest"), deep_path("closed").join("rest")).unwrap();
        assert_eq!(fingerprint(&dir.join("closed")), None);
        let record = UndoRecord {
            what: "копирование".into(),
            steps: vec![UndoStep::Trash {
                path: dir.join("closed"),
                mark: None,
            }],
        };
        let outcome = run(record, true, &NoTrash);
        assert_eq!(outcome.failed.as_deref(), Some("closed изменён с тех пор"));
        assert_eq!(outcome.remaining.len(), 1);
    }

    #[test]
    fn refusal_of_the_trash_is_told_as_it_is() {
        struct BrokenTrash(RestoreError);

        impl Trash for BrokenTrash {
            fn trash(&self, _: &Path) -> Result<Option<std::ffi::OsString>, String> {
                Ok(None)
            }

            fn restore(&self, _: &std::ffi::OsStr) -> Result<(), RestoreError> {
                Err(self.0.clone())
            }
        }

        for (error, message) in [
            (RestoreError::Missing, "a в корзине уже нет"),
            (RestoreError::Failed("диск полон".into()), "a: диск полон"),
        ] {
            let record = UndoRecord {
                what: "удаление".into(),
                steps: vec![UndoStep::Restore {
                    path: "/нет такого каталога/a".into(),
                    id: "1".into(),
                }],
            };
            let outcome = run(record, true, &BrokenTrash(error));
            assert_eq!(outcome.failed.as_deref(), Some(message));
        }
    }
}
