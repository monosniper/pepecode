//! Отмена действий с файлами на диске: переноса, копирования, переименования, создания, удаления в
//! корзину.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::{
    files::{
        RestoreError, Restorer, Trash,
        file_moves::{MoveError, is_taken, move_one},
    },
    infra::{failure::Failure, panics, util::name},
    text::{Phrase, UiText, Wording},
};

/// Что сделано с файлом или каталогом на диске.
#[derive(Debug)]
pub enum FileOpResult {
    /// Создан файл или каталог (`true`); третье поле - шаги отмены.
    Created(PathBuf, bool, Vec<UndoStep>),
    /// Пути перенесены или скопированы (`copy`): пары прежнего и нового пути, ошибки, шаги отмены.
    /// Пара бывает и с ошибкой: на новом месте путь целиком, а прежнее очищено не до конца.
    Transferred {
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        errors: Vec<Failure>,
        undo: Vec<UndoStep>,
    },
    /// Пути убраны в корзину: ошибки остальных, шаги отмены и что ещё сказать пользователю.
    Trashed {
        paths: Vec<PathBuf>,
        errors: Vec<Failure>,
        undo: Vec<UndoStep>,
        notice: Option<Phrase>,
    },
    /// Отмена или повтор выполнены.
    Undone(UndoOutcome),
}

/// Отпечаток файла или директории со всем содержимым: время последней правки, число путей, размер в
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

impl UndoStep {
    /// Возврат только что убранного `path`. Метку ему даёт `label_restores`.
    pub(super) fn unlabelled_restore(path: &Path) -> Self {
        Self::Restore {
            path: path.to_owned(),
            id: std::ffi::OsString::new(),
        }
    }
}

/// Даёт метки корзины возвратам среди шагов `steps` одного действия: корзина читается один раз на
/// всё действие. Возврат, метки которому нет, пропадает.
pub(super) fn label_restores(steps: &mut Vec<UndoStep>, trash: &dyn Trash) {
    let restored_path = |step: &UndoStep| match step {
        UndoStep::Restore { path, .. } => Some(path.clone()),
        _ => None,
    };
    let paths: Vec<PathBuf> = steps.iter().filter_map(restored_path).collect();
    if paths.is_empty() {
        return;
    }
    let mut labels = trash.labels(&paths).into_iter();
    steps.retain_mut(|step| match step {
        UndoStep::Restore { id, .. } => {
            let label = labels.next().flatten();

            label.map(|label| *id = label).is_some()
        }
        _ => true,
    });
}

/// Итог отмены (`is_undo`) или повтора: что изменилось на диске, обратные шаги, невыполненные шаги
/// и ошибка.
#[derive(Debug)]
pub struct UndoOutcome {
    pub operation_name: Wording,
    pub is_undo: bool,
    pub effects: Vec<FileOpResult>,
    pub inverse_steps: Vec<UndoStep>,
    pub remaining_steps: Vec<UndoStep>,
    pub error: Option<Failure>,
}

/// Действие, которое можно отменить: его название и шаги отмены по порядку.
#[derive(Clone, Debug)]
pub struct UndoRecord {
    pub operation_name: Wording,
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
    /// Записывает новое действие `operation_name` с шагами отмены `steps`. Прежние отменённые
    /// действия повторить уже нельзя.
    pub fn record(&mut self, operation_name: Wording, steps: Vec<UndoStep>) {
        if steps.is_empty() {
            return;
        }
        self.undo.push(UndoRecord {
            operation_name,
            steps,
        });
        self.redo.clear();
    }
}

/// Выполняет шаги записи по порядку до первой ошибки. Шаг, который не выполнить уже никогда, в
/// невыполненные не попадает: иначе он закрыл бы собой прежние записи истории.
pub fn run(record: UndoRecord, is_undo: bool, trash: &dyn Trash) -> UndoOutcome {
    run_with(record, is_undo, trash, &move_one)
}

/// Переносит путь с одного места на другое.
type MoveFn<'a> = &'a dyn Fn(&Path, &Path) -> Result<(), MoveError>;

/// `run`, который переносит пути функцией `move_path`.
fn run_with(
    record: UndoRecord,
    is_undo: bool,
    trash: &dyn Trash,
    move_path: MoveFn,
) -> UndoOutcome {
    let mut outcome = UndoOutcome {
        operation_name: record.operation_name,
        is_undo,
        effects: Vec::new(),
        inverse_steps: Vec::new(),
        remaining_steps: Vec::new(),
        error: None,
    };
    let mut steps = record.steps.into_iter();
    let restore = trash.restorer();
    for step in steps.by_ref() {
        // Паника одного шага не теряет сделанного до него.
        let result = panics::catch(|| run_step(&step, (trash, &restore), move_path));
        match result.unwrap_or_else(|| Err(StepRefusal::for_now(UiText::InternalError))) {
            Ok(result) => {
                outcome.effects.push(result.effect);
                outcome.inverse_steps.splice(0..0, result.inverse_step);
                if result.error.is_some() {
                    outcome.error = result.error;
                    break;
                }
            }
            Err(StepRefusal { reason, is_final }) => {
                outcome.error = Some(reason);
                if !is_final {
                    outcome.remaining_steps.push(step);
                }
                break;
            }
        }
    }
    outcome.remaining_steps.extend(steps);
    label_restores(&mut outcome.inverse_steps, trash);

    outcome
}

/// Итог шага, который изменил диск.
struct StepResult {
    effect: FileOpResult,
    inverse_step: Option<UndoStep>,
    /// Что в шаге не удалось.
    error: Option<Failure>,
}

/// Почему шаг не выполнен; на диске ничего не изменилось.
struct StepRefusal {
    reason: Failure,
    /// Шаг не выполнить и позже: держать его в истории незачем.
    is_final: bool,
}

impl StepRefusal {
    fn for_now(reason: impl Into<Failure>) -> Self {
        StepRefusal {
            reason: reason.into(),
            is_final: false,
        }
    }

    fn forever(reason: impl Into<Failure>) -> Self {
        StepRefusal {
            reason: reason.into(),
            is_final: true,
        }
    }
}

/// Выполняет шаг. Путь, который с тех пор изменили или
/// заняли, не трогает.
fn run_step(
    step: &UndoStep,
    (trash, restore): (&dyn Trash, &Restorer),
    move_path: MoveFn,
) -> Result<StepResult, StepRefusal> {
    let exists = |path: &Path| path.symlink_metadata().is_ok();
    match step {
        UndoStep::Move { from, to } => {
            if !exists(from) {
                return Err(StepRefusal::for_now(Phrase::NotInPlace(name(from).into())));
            }
            if is_taken(from, to) {
                return Err(StepRefusal::for_now(Phrase::PlaceTaken(name(to).into())));
            }
            let error = match move_path(from, to) {
                Ok(()) => None,
                Err(error @ MoveError::SourceRemains(_)) => Some(error.failure(from)),
                Err(error) => return Err(StepRefusal::for_now(error.failure(from))),
            };
            let effect = FileOpResult::Transferred {
                copy: false,
                pairs: vec![(from.clone(), to.clone())],
                errors: Vec::new(),
                undo: Vec::new(),
            };
            // Путь уже на прежнем месте целиком: от нового осталось только убрать остатки.
            let inverse_step = match error {
                None => UndoStep::Move {
                    from: to.clone(),
                    to: from.clone(),
                },
                Some(_) => UndoStep::Trash {
                    path: from.clone(),
                    mark: fingerprint(from),
                },
            };

            Ok(StepResult {
                effect,
                inverse_step: Some(inverse_step),
                error,
            })
        }
        UndoStep::Trash {
            path,
            mark: saved_mark,
        } => {
            if !exists(path) {
                return Err(StepRefusal::forever(Phrase::Gone(name(path).into())));
            }
            if saved_mark.is_none() || fingerprint(path) != *saved_mark {
                return Err(StepRefusal::forever(Phrase::ChangedSince(
                    name(path).into(),
                )));
            }
            trash.discard(path).map_err(StepRefusal::for_now)?;

            Ok(StepResult {
                effect: FileOpResult::Trashed {
                    paths: vec![path.clone()],
                    errors: Vec::new(),
                    undo: Vec::new(),
                    notice: None,
                },
                inverse_step: Some(UndoStep::unlabelled_restore(path)),
                error: None,
            })
        }
        UndoStep::Restore { path, id } => {
            if exists(path) {
                return Err(StepRefusal::for_now(Phrase::PlaceTaken(name(path).into())));
            }
            restore(id).map_err(|error| match error {
                RestoreError::Missing => {
                    StepRefusal::forever(Phrase::NotInTrash(name(path).into()))
                }
                RestoreError::Failed(reason) => {
                    StepRefusal::for_now(reason.of(Phrase::NotRestored(name(path).into())))
                }
            })?;
            let inverse_step = UndoStep::Trash {
                path: path.clone(),
                mark: fingerprint(path),
            };

            Ok(StepResult {
                effect: FileOpResult::Created(path.clone(), path.is_dir(), Vec::new()),
                inverse_step: Some(inverse_step),
                error: None,
            })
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
pub fn describe(action: UiText, pairs: &[(PathBuf, PathBuf)]) -> Wording {
    match pairs {
        [(old_path, _)] => Phrase::Act {
            act: action,
            name: name(old_path).into(),
        }
        .into(),
        _ => Phrase::ActCount {
            act: action,
            count: pairs.len(),
        }
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::tests::NoTrash, infra::util::TempDir};

    #[test]
    fn run_keeps_the_steps_after_a_refusal() {
        let dir = TempDir::new("undo-run");
        fs::write(dir.join("a"), "a").unwrap();
        let step = |from: &str, to: &str| UndoStep::Move {
            from: dir.join(from),
            to: dir.join(to),
        };
        let record = UndoRecord {
            operation_name: UiText::ActMoving.into(),
            steps: vec![step("a", "b"), step("x", "y"), step("b", "c")],
        };
        let outcome = run(record, true, &NoTrash);
        assert!(dir.join("b").exists());
        assert_eq!(outcome.inverse_steps, vec![step("b", "a")]);
        assert_eq!(
            outcome.remaining_steps,
            vec![step("x", "y"), step("b", "c")]
        );
        assert_eq!(outcome.error.unwrap().to_string(), "x уже не на месте");
    }

    /// Корзина читается один раз на всю отмену, сколько бы файлов ни возвращалось.
    #[test]
    fn trash_is_read_once_for_all_restored_files() {
        struct CountingTrash(std::cell::Cell<usize>);

        impl Trash for CountingTrash {
            fn discard(&self, _: &Path) -> Result<(), Failure> {
                Ok(())
            }

            fn labels(&self, paths: &[PathBuf]) -> Vec<Option<std::ffi::OsString>> {
                vec![None; paths.len()]
            }

            fn restorer(&self) -> Restorer<'_> {
                self.0.update(|count| count + 1);

                Box::new(|_| Ok(()))
            }
        }

        let steps = (0..3).map(|number| UndoStep::Restore {
            path: format!("/нет такого каталога/{number}").into(),
            id: number.to_string().into(),
        });
        let record = UndoRecord {
            operation_name: UiText::ActDeleting.into(),
            steps: steps.collect(),
        };
        let trash = CountingTrash(std::cell::Cell::new(0));
        assert_eq!(run(record, true, &trash).effects.len(), 3);
        assert_eq!(trash.0.get(), 1);
    }

    /// Сколько бы файлов отмена ни убрала, список корзины ради их меток читается один раз.
    #[test]
    fn trash_is_listed_once_for_all_discarded_files() {
        let dir = TempDir::new("undo-discarded");
        let paths = ["a", "b", "c"].map(|name| dir.join(name));
        let steps = (paths.iter()).map(|path| {
            fs::write(path, "x").unwrap();

            UndoStep::Trash {
                path: path.clone(),
                mark: fingerprint(path),
            }
        });
        let record = UndoRecord {
            operation_name: UiText::ActCreating.into(),
            steps: steps.collect(),
        };
        let trash = crate::files::tests::CountingTrash::default();
        let outcome = run(record, true, &trash);
        assert_eq!(outcome.effects.len(), 3);
        // У `c` метки нет: вернуть его нечем.
        let restore = |path: &PathBuf| UndoStep::Restore {
            path: path.clone(),
            id: path.clone().into(),
        };
        assert_eq!(
            outcome.inverse_steps,
            [restore(&paths[1]), restore(&paths[0])]
        );
        assert_eq!(trash.list_count.get(), 1);
    }

    /// Перенос между дисками: копия уже на прежнем месте, а новое удалено не до конца.
    #[test]
    fn remains_of_a_moved_path_are_a_step_of_their_own() {
        let dir = TempDir::new("undo-remains");
        fs::write(dir.join("b"), "x").unwrap();
        let record = UndoRecord {
            operation_name: UiText::ActMoving.into(),
            steps: vec![UndoStep::Move {
                from: dir.join("b"),
                to: dir.join("a"),
            }],
        };
        let outcome = run_with(record, true, &NoTrash, &|from, to| {
            fs::copy(from, to).unwrap();

            Err(MoveError::SourceRemains(std::io::Error::other("занят")))
        });
        assert!(outcome.error.unwrap().full_text().contains("занят"));
        assert_eq!(outcome.remaining_steps, []);
        assert!(matches!(
            &outcome.effects[..],
            [FileOpResult::Transferred { pairs, .. }] if pairs == &[(dir.join("b"), dir.join("a"))]
        ));
        let leftover_step = UndoStep::Trash {
            path: dir.join("b"),
            mark: fingerprint(&dir.join("b")),
        };
        assert_eq!(outcome.inverse_steps, [leftover_step]);
    }

    #[test]
    fn path_without_a_fingerprint_is_not_trashed() {
        // Путь к самой глубокой директории длиннее предела системы, поэтому отпечатка у `closed` нет.
        let dir = TempDir::new("undo-unmarked");
        let deep_path = |root: &str| {
            let mut path = dir.join(root);
            path.extend(std::iter::repeat_n("директория".repeat(10), 15));

            path
        };
        fs::create_dir_all(deep_path("closed")).unwrap();
        fs::create_dir_all(deep_path("rest")).unwrap();
        fs::rename(dir.join("rest"), deep_path("closed").join("rest")).unwrap();
        assert_eq!(fingerprint(&dir.join("closed")), None);
        let record = UndoRecord {
            operation_name: UiText::ActCopying.into(),
            steps: vec![UndoStep::Trash {
                path: dir.join("closed"),
                mark: None,
            }],
        };
        let outcome = run(record, true, &NoTrash);
        assert_eq!(
            outcome.error.unwrap().to_string(),
            "closed изменён с тех пор"
        );
        assert_eq!(outcome.remaining_steps, [], "отпечаток уже не совпадёт");
    }

    /// Шаг, который уже не выполнить, из записи уходит, а остальные ждут следующей отмены.
    #[test]
    fn hopeless_step_does_not_block_the_rest() {
        let dir = TempDir::new("undo-hopeless");
        fs::write(dir.join("a"), "a").unwrap();
        fs::write(dir.join("b"), "b").unwrap();
        let trash_step = |name: &str| UndoStep::Trash {
            path: dir.join(name),
            mark: fingerprint(&dir.join(name)),
        };
        let steps = vec![trash_step("a"), trash_step("b")];
        let rest = steps[1].clone();
        fs::write(dir.join("a"), "изменён").unwrap();
        let record = |steps| UndoRecord {
            operation_name: UiText::ActCopying.into(),
            steps,
        };
        let outcome = run(record(steps.clone()), true, &NoTrash);
        assert_eq!(outcome.error.unwrap().to_string(), "a изменён с тех пор");
        assert_eq!(outcome.remaining_steps, std::slice::from_ref(&rest));
        fs::remove_file(dir.join("a")).unwrap();
        let outcome = run(record(steps), true, &NoTrash);
        assert_eq!(outcome.remaining_steps, [rest]);
    }

    #[test]
    fn refusal_of_the_trash_is_told_as_it_is() {
        struct BrokenTrash(RestoreError);

        impl Trash for BrokenTrash {
            fn discard(&self, _: &Path) -> Result<(), Failure> {
                Ok(())
            }

            fn labels(&self, paths: &[PathBuf]) -> Vec<Option<std::ffi::OsString>> {
                vec![None; paths.len()]
            }

            fn restorer(&self) -> Restorer<'_> {
                Box::new(|_| Err(self.0.clone()))
            }
        }

        for (error, message) in [
            (RestoreError::Missing, "a в корзине уже нет"),
            (
                RestoreError::Failed(UiText::NoDiskSpace.into()),
                "a не вернулся из корзины: нет места на диске",
            ),
        ] {
            let record = UndoRecord {
                operation_name: UiText::ActDeleting.into(),
                steps: vec![UndoStep::Restore {
                    path: "/нет такого каталога/a".into(),
                    id: "1".into(),
                }],
            };
            let outcome = run(record, true, &BrokenTrash(error));
            assert_eq!(outcome.error.unwrap().to_string(), message);
            let is_hopeless = message.ends_with("уже нет");
            assert_eq!(outcome.remaining_steps.is_empty(), is_hopeless, "{message}");
        }
    }

    /// Паника на втором шаге: первый остаётся сделанным, а повторять предстоит только остальные.
    #[test]
    fn panic_of_a_step_keeps_the_steps_before_it() {
        let dir = TempDir::new("undo-panic");
        fs::write(dir.join("a"), "a").unwrap();
        fs::write(dir.join("x"), "x").unwrap();
        let step = |from: &str, to: &str| UndoStep::Move {
            from: dir.join(from),
            to: dir.join(to),
        };
        let record = UndoRecord {
            operation_name: UiText::ActMoving.into(),
            steps: vec![step("a", "b"), step("x", "y")],
        };
        let outcome = run_with(record, true, &NoTrash, &|from, to| {
            assert!(from.ends_with("a"), "шаг паникует");
            fs::rename(from, to).unwrap();

            Ok(())
        });
        assert_eq!(outcome.effects.len(), 1);
        assert_eq!(outcome.inverse_steps, [step("b", "a")]);
        assert_eq!(outcome.remaining_steps, [step("x", "y")]);
        assert!(outcome.error.is_some());
    }
}
