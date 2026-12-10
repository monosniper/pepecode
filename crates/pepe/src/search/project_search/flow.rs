//! Ход поиска по проекту в компоненте поиска: набор, ответы, выбор строки, предпросмотр,
//! флажки замены.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{Cursor, Flags, Query};

use super::{Grep, PreviewTab, SearchResults, TYPING_PAUSE};
use crate::editor::pointer::Clicks;
use crate::infra::{answers::Shared, work_queue::Latest};

/// Что сделал набор в окошке поиска по проекту.
pub(crate) enum Typed {
    /// Искомое прежнее, список уже есть.
    Same,
    /// Искать нечего: пусто или ошибка в выражении.
    Nothing,
    /// Поиск пойдёт после паузы набора.
    Soon,
}

/// Поиск по проекту для фонового потока: выражение, искомое с переключателями, номер,
/// кэш ответов и общий номер последнего.
pub(crate) type GrepJob = (
    Arc<Query>,
    (String, Flags),
    u64,
    Shared<SearchResults>,
    Latest,
);

impl crate::search::Finder {
    /// Набрано искомое `text` к `now`: прежний список убирается, поиск - после паузы.
    pub(crate) fn grep_typed(&mut self, text: String, now: Instant) -> Typed {
        self.grep.due = None;
        let flags = self.flags;
        self.grep.matcher = self.query().map(Arc::new);
        let grep = &mut self.grep;
        // Окошко открыто снова с прежним искомым: список уже есть, выбранная строка на месте.
        if (&text, flags) == (&grep.query, grep.flags) && !grep.busy && !grep.stale {
            return Typed::Same;
        }
        grep.guess = None;
        grep.skipped.clear();
        grep.latest.next();
        if grep.matcher.is_none() {
            (grep.lines, grep.more, grep.busy) = (Arc::default(), false, false);
            grep.query.clear();
            return Typed::Nothing;
        }
        // Список прежнего искомого к новому не относится: он убирается сразу.
        (grep.lines, grep.more, grep.picked) = (Arc::default(), false, 0);
        grep.scroll.reset();
        grep.busy = true;
        grep.pending = (text, flags);
        grep.due = Some(now + TYPING_PAUSE);

        Typed::Soon
    }

    /// Набор затих: что искать фоновому потоку, если окошко открыто.
    pub(crate) fn grep_job(&self) -> Option<GrepJob> {
        let grep = &self.grep;
        let query = grep.matcher.clone().filter(|_| self.grepping())?;

        Some((
            query,
            grep.pending.clone(),
            grep.latest.current(),
            grep.searches.clone(),
            grep.latest.clone(),
        ))
    }

    /// Ответ поиска номер `id`; устаревший отбрасывается (`None`), иначе - файлы найденных
    /// строк. Обновлённый ответ на то же искомое оставляет выбранную строку на месте.
    pub(crate) fn grep_done(&mut self, id: u64, found: SearchResults) -> Option<Vec<PathBuf>> {
        let grep = &mut self.grep;
        if !grep.latest.is_current(id) {
            return None;
        }
        let again = !grep.busy && (&found.query, found.flags) == (&grep.query, grep.flags);
        let SearchResults {
            query,
            flags,
            lines,
            more,
            guess,
        } = found;
        let files: Vec<PathBuf> = lines.iter().map(|line| line.path.clone()).collect();
        (grep.lines, grep.more, grep.busy, grep.guess) = (lines, more, false, guess);
        (grep.query, grep.flags, grep.stale) = (query, flags, false);
        match again {
            true => grep.picked = grep.picked.min(grep.lines.len().saturating_sub(1)),
            false => {
                grep.picked = 0;
                grep.scroll.reset();
            }
        }

        Some(files)
    }

    /// Нажатие на строку `index` списка к `now`; `true` - второе подряд.
    pub(crate) fn grep_press(&mut self, index: usize, now: Instant) -> bool {
        let again = self.grep.clicks.press(now, index) > 1;
        if again {
            self.grep.clicks.reset();
        }

        again
    }

    /// Выбирает строку `index` списка; список прокручивается, чтобы она была видна среди
    /// `page` видимых.
    pub(crate) fn pick_line(&mut self, index: usize, page: usize) {
        self.grep.picked = index;
        let row = Grep::entry_of(&self.grep.entries(), index);
        self.grep.scroll.show(row, page);
    }

    /// Подсказанное близкое имя - в строку ввода вместо набранного; `false` - подсказки нет.
    pub(crate) fn take_guess(&mut self) -> bool {
        let Some(guess) = self.grep.guess.take() else {
            return false;
        };
        if let Some(prompt) = &mut self.prompt {
            prompt.field.set(guess);
        }

        true
    }

    /// Окошко открылось при показанной вкладке `from`.
    pub(crate) fn start_peek(&mut self, from: Option<PathBuf>) {
        self.grep.peek.get_or_insert_with(|| PreviewTab {
            from,
            temporary: None,
            focused: false,
            dragging: false,
            clicks: Clicks::default(),
        });
    }

    /// Окошко закрывается: предпросмотр отдаётся; `keep` - временная вкладка остаётся
    /// обычной.
    pub(crate) fn end_peek(&mut self, keep: bool) -> Option<PreviewTab> {
        let peek = self.grep.peek.take()?;
        if keep && let Some(path) = &peek.temporary {
            self.grep.loading.remove(path);
        }

        Some(peek)
    }

    /// Файл, место и конец найденного у выбранной строки.
    pub(crate) fn picked_line(&self) -> Option<(PathBuf, Cursor, Cursor)> {
        let line = self.grep.lines.get(self.grep.picked)?;
        let start = Cursor {
            line: line.line,
            column: line.column,
        };
        let end = Cursor {
            line: line.line,
            column: line.column + line.found.1 - line.found.0,
        };

        Some((line.path.clone(), start, end))
    }

    /// Предпросмотр показывает найденное от `start` до `end` файла `path`: клавиши - строке
    /// ввода. `None` - предпросмотра нет, иначе прежняя временная вкладка другого файла.
    pub(crate) fn peek_at(
        &mut self,
        path: &Path,
        start: Cursor,
        end: Cursor,
    ) -> Option<Option<PathBuf>> {
        let peek = self.grep.peek.as_mut()?;
        peek.focused = false;
        let stale = peek.temporary.take_if(|temporary| *temporary != path);
        self.peek_at = Some((path.to_owned(), start, end));

        Some(stale)
    }

    /// Файл `path` открывается временной вкладкой предпросмотра.
    pub(crate) fn peek_load(&mut self, path: PathBuf) {
        if let Some(peek) = &mut self.grep.peek {
            peek.temporary = Some(path.clone());
        }
        self.grep.loading.insert(path);
    }

    /// Место найденного, которое ждёт показа во вкладке `shown`.
    pub(crate) fn take_peek_at(
        &mut self,
        shown: Option<&Path>,
    ) -> Option<(PathBuf, Cursor, Cursor)> {
        (self.peek_at).take_if(|(path, ..)| Some(path.as_path()) == shown)
    }

    /// Нажатие в предпросмотре на `cursor` к `now`: клавиши - ему; которое подряд.
    pub(crate) fn peek_press(&mut self, cursor: Cursor, now: Instant) -> Option<usize> {
        let peek = self.grep.peek.as_mut()?;
        peek.focused = true;

        Some(peek.clicks.press(now, cursor))
    }

    /// Протяжка выделения в предпросмотре началась или нет.
    pub(crate) fn peek_dragging(&mut self, dragging: bool) {
        if let Some(peek) = &mut self.grep.peek {
            peek.dragging = dragging;
        }
    }

    /// Идёт протяжка выделения в предпросмотре.
    pub(crate) fn peek_dragged(&self) -> bool {
        self.grep.peek.as_ref().is_some_and(|peek| peek.dragging)
    }

    /// Флажок замены у строки списка `row`: файл отмечается или снимается; `false` - строка
    /// не файл.
    pub(crate) fn check_file(&mut self, row: usize) -> bool {
        let entries = self.grep.entries();
        let Some(super::Entry::File(first, _)) = entries.get(row) else {
            return false;
        };
        let path = self.grep.lines[*first].path.clone();
        let skipped = &mut self.grep.skipped;
        if !skipped.remove(&path) {
            skipped.insert(path);
        }

        true
    }

    /// Замена по проекту: выражение и снятые флажком файлы; `None` - поиск идёт или пуст.
    pub(crate) fn replace_job(&self) -> Option<(Arc<Query>, std::collections::HashSet<PathBuf>)> {
        let grep = &self.grep;
        if grep.busy || grep.lines.is_empty() {
            return None;
        }

        Some((grep.matcher.clone()?, grep.skipped.clone()))
    }

    /// Окошко поиска по проекту закрыто: поиск остаётся без получателя.
    pub(crate) fn reset_grep(&mut self) {
        self.grep.reset();
    }
}
