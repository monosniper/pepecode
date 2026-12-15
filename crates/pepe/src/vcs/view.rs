//! Чтение `Vcs` для кадра и тестов: просмотр ветки, состояния файлов, ветка, авторы строк и
//! изменённые строки показанного текста.

use std::sync::Arc;

use pepe_core::Editor;
use pepe_ui::git_status::GitStatuses;

use crate::vcs::Vcs;
use pepe_lib::vcs::git;

impl Vcs {
    /// Ревизия сравнения окна просмотра ветки; `None` - окно проекта.
    pub(crate) fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    /// Что просматривается: ветка или запрос на слияние.
    pub(crate) fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub(crate) fn reviewed_files(&self) -> usize {
        self.reviewed_files
    }

    /// Состояния файлов в git для цвета имён.
    pub(crate) fn statuses(&self) -> Arc<GitStatuses> {
        Arc::clone(&self.statuses)
    }

    /// Шаг подготовки просмотра; `None` - она не идёт.
    pub(crate) fn viewing(&self) -> Option<usize> {
        self.viewing
    }

    /// Текущая ветка проекта; пустая - её нет.
    pub(crate) fn head(&self) -> &str {
        &self.head
    }

    /// Колонка авторов строк включена.
    #[cfg(test)]
    pub(crate) fn blaming(&self) -> bool {
        self.blaming
    }

    /// Авторы строк показанного файла для колонки авторов: она включена и показан текст файла
    /// из репозитория. Строки, вставленные после записи, без автора.
    pub(crate) fn authors(&self, shown: Option<&Editor>) -> Option<Arc<git::Blames>> {
        if !self.blaming {
            return None;
        }
        let editor = shown?;
        // У файла вне репозитория авторов нет: колонка для него не нужна.
        let blames = self.lines.get(editor.buffer().path())?.blame.as_ref()?;

        (!blames.is_empty()).then(|| blames.clone())
    }

    /// Подпись строки под курсором показанного файла: кто и когда менял её последним.
    pub(crate) fn note(&self, shown: Option<&Editor>) -> Option<(usize, String)> {
        let editor = shown?;
        let line = editor.cursor().line;
        let blames = self.lines.get(editor.buffer().path())?.blame.as_ref()?;
        let blame = blames.get(line)?.as_ref()?;
        let date = git::date(blame.time);

        Some((
            line,
            format!("{}, {date} · {}", blame.author, blame.summary),
        ))
    }

    /// Строки показанного файла, изменённые от ревизии просмотра.
    pub(crate) fn changed(&self, shown: Option<&Editor>) -> Arc<Vec<usize>> {
        let known = shown.and_then(|editor| self.lines.get(editor.buffer().path()));

        known.map_or_else(Arc::default, |known| Arc::clone(&known.changes))
    }
}
