//! Состояния файлов в git, по которым окрашиваются имена.

use std::{fmt::Debug, path::Path};

/// Состояние файла в git.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitStatus {
    Modified,
    /// Добавлен в индекс.
    Added,
    Untracked,
    Deleted,
    Renamed,
    Conflict,
    Ignored,
}

/// В каком состоянии подмодуль показан в дереве.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmoduleState {
    /// Стоит на записанном коммите.
    Recorded,
    /// Стоит на другом коммите.
    Shifted,
    /// Не скачан: его директория пуста.
    Missing,
    /// Git подмодуля не ответил.
    Unknown,
}

/// Состояния путей проекта. Пути репозитория хранит тот, кто их прочёл, а здесь о них только
/// спрашивают.
pub trait PathStatuses: Debug {
    /// Состояние пути `path`: своё, а если его нет, но путь лежит в неотслеживаемой или
    /// игнорируемой директории своего репозитория, - её состояние.
    fn of(&self, path: &Path) -> Option<GitStatus>;

    /// Есть ли внутри директории `folder` изменённые, добавленные или неотслеживаемые файлы.
    fn changed_inside(&self, folder: &Path) -> bool;
}

/// Проект, в котором изменён один файл.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct ChangedFile<'a>(pub(crate) &'a Path, pub(crate) GitStatus);

#[cfg(test)]
impl PathStatuses for ChangedFile<'_> {
    fn of(&self, path: &Path) -> Option<GitStatus> {
        (path == self.0).then_some(self.1)
    }

    fn changed_inside(&self, folder: &Path) -> bool {
        folder != self.0 && self.0.starts_with(folder)
    }
}
