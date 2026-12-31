//! Открытый текст: его редактор, прокрутка, раскладка рядов и опубликованные виды.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{
    Buffer, Command, Editor, Gap, IndentStyle, Indentation, IndentationLayer, TextPosition,
    WrappedLines, shifted_fold,
};
use pepe_lib::{
    editor::scroll::WheelInput, files::untitled::is_untitled, keymap::Gesture,
    session::file_view_states::FileViewState, viewers::kind::ContentKind,
};
use pepe_ui::{
    draw::{
        code::{caret_column, position_column, seek_line},
        parts::{StatusPart, StatusSlot},
    },
    text::{CountNoun, Phrase, shown},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Texts,
    grid::RowLayout,
    journal::EditJournal,
    msg::{FileIndentation, LoadedFile, RescuedText},
    view::{
        Caret, CaretView, Journal, JournalView, Row, Text, TextView, TextViewState, Viewport,
        ViewportView,
    },
};
use crate::{
    config::view::{IndentationSetting, Languages, WrapSetting},
    disk::{
        msg::{DiskMsg, Overwrite},
        view::PendingWrite,
    },
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::Preedit,
        view::{Point, Rect},
    },
    panes::view::text_area,
    search::view::Prompt,
    status::view::StatusParts,
    system::FileStamp,
    widget::scroll::{Scroll, ScrollRange, ScrollbarGeometry, max_top, page_rows, wheel_by_axis},
};

pub(super) struct OpenText {
    editor: Editor,
    /// Прокрутка верха текста, в рядах.
    vertical: Scroll,
    /// Прокрутка вбок, в ячейках.
    horizontal: Scroll,
    /// Как показать курсор, когда у текста появится место на экране.
    pending_scroll: Option<ScrollMode>,
    /// Как показали место перехода, если с тех пор текст не прокручивали и команд ему не было.
    landing: Option<ScrollMode>,
    /// Сколько текста помещалось на экране при последней раскладке и каким тогда было окно.
    last_layout: Option<(VisibleSize, WindowSize)>,
    /// Переносятся ли строки, если перенос переключали у этого текста.
    pub(super) wraps: Option<bool>,
    disk: Option<FileStamp>,
    indentation: FileIndentation,
    journal: EditJournal,
    /// Первая ревизия текста. У текстов, открытых для этого файла раньше, все ревизии меньше.
    opening_id: u64,
    /// Ревизия, с которой начинается история правок.
    history_start: u64,
    /// Открыт только ради предпросмотра.
    pub(super) temporary: bool,
    pub(super) pending_save: Option<PendingSave>,
    /// Клавиши принимает предпросмотр справа, а не сам текст.
    pub(super) preview_focused: bool,
    /// Неподтверждённый текст IME: показан у главного курсора.
    pub(super) preedit: Option<Preedit>,
    /// Свёртки, о которых просили другие компоненты.
    asked_folds: Vec<(usize, usize)>,
    /// Директория окна сохранения безымянного текста; `None` - директория проекта.
    pub(super) save_folder: Option<PathBuf>,
    /// Общие с другими файлами правки: номер и состояние текста после каждой.
    pub(super) shared_edits: Vec<(u64, u64)>,
    /// Ширина в ячейках самой длинной строки кода, нарисованной в промежутках между строками.
    pub(super) gap_columns: usize,
}

/// Сколько текста помещается на экране: ячеек по ширине, целых рядов по высоте и ширина переноса.
/// Ширина переноса ноль - строки не переносятся.
#[derive(Clone, Copy, Debug)]
pub(super) struct VisibleSize {
    pub(super) columns: f64,
    pub(super) page_rows: f64,
    pub(super) wrap_width: usize,
}

impl VisibleSize {
    /// Перенос строк по ширине места.
    pub(super) fn wrap_command(&self) -> Command {
        Command::WrapVisible {
            width: self.wrap_width,
            rows: self.page_rows.ceil() as usize,
        }
    }
}

/// Ширина, высота и масштаб окна.
pub(super) type WindowSize = (f64, f64, f64);

/// Как прокрутить текст после команды.
#[derive(Clone, Copy, Debug)]
pub(super) enum ScrollMode {
    /// Не прокручивать.
    Stay,
    /// Сразу прокрутить так, чтобы курсор был виден.
    Reveal,
    /// Показать место перехода: с `center` ряд курсора встаёт в середину, без него прокрутка нужна,
    /// только если ряд не виден с запасом.
    JumpTo { center: bool },
    /// Поставить начало выделения на треть высоты и показать строки с первой колонки.
    UpperThird,
    /// Прокрутить на столько рядов вместе с курсором.
    Page(f64),
}

/// Просьба записать файл ещё раз: она пришла, пока он пишется.
#[derive(Clone, Copy)]
pub(super) struct PendingSave {
    pub(super) overwrite: Overwrite,
    /// Версия вида `PendingWrite` во время просьбы. Если она сменилась, идёт уже другая запись.
    pub(super) write_version: u64,
}

impl OpenText {
    pub(super) fn new(file: LoadedFile, temporary: bool) -> Self {
        let LoadedFile {
            buffer,
            stamp,
            indentation,
        } = file;
        let opening_id = buffer.revision();

        OpenText {
            editor: Editor::new(buffer),
            vertical: Scroll::default(),
            horizontal: Scroll::default(),
            pending_scroll: None,
            landing: None,
            last_layout: None,
            wraps: None,
            disk: stamp,
            indentation,
            journal: EditJournal::new(opening_id),
            opening_id,
            history_start: opening_id,
            temporary,
            pending_save: None,
            preview_focused: false,
            preedit: None,
            asked_folds: Vec::new(),
            save_folder: None,
            shared_edits: Vec::new(),
            gap_columns: 0,
        }
    }

    /// Размер файла в байтах.
    pub(super) fn bytes(&self) -> Option<u64> {
        self.disk.map(|stamp| stamp.len)
    }

    pub(super) fn editor(&self) -> &Editor {
        &self.editor
    }

    /// Есть ли правки, которых нет на диске: текст правлен после записи или сейчас пишется не его
    /// нынешняя ревизия, а `writing_revision`.
    pub(super) fn is_unsaved(&self, writing_revision: Option<u64>) -> bool {
        let revision = self.editor.buffer().revision();

        self.editor.is_dirty() || writing_revision.is_some_and(|it| it != revision)
    }

    /// Самый нижний верх текста: последний ряд стоит у нижнего края места. Пока места не было, это
    /// сам последний ряд.
    fn max_top(&self) -> f64 {
        let page =
            (self.last_layout).map_or(1, |(visible_size, _)| visible_size.page_rows as usize);

        max_top(self.editor.rows(), page) as f64
    }

    /// Верхний ряд и наибольшее его значение.
    fn row_range(&self) -> ScrollRange {
        ScrollRange {
            position: self.editor.top(),
            max: self.max_top(),
        }
    }

    /// Возвращает текст, который ушёл за свой конец, к последнему ряду у нижнего края.
    fn keep_filled(&mut self) {
        let overshoot = self.editor.top() - self.max_top();
        if overshoot > 0.0 {
            self.editor.apply(Command::Scroll(-overshoot));
        }
    }

    /// Левая ячейка и наибольшее её значение, если видно `columns` ячеек и `page_rows` рядов, а
    /// прокручивают не дальше чем на `distance`. Текст с переносом строк вбок не прокручивается.
    ///
    /// `longest_line` считает символы, а таб, широкий знак и подсказка в коде занимают больше
    /// ячеек, поэтому строки на экране меряются в ячейках.
    fn cell_range(&self, (columns, page_rows): (f64, f64), distance: f64) -> ScrollRange {
        let position = self.editor.left();
        if self.editor.wrap_width() > 0 {
            return ScrollRange { position, max: 0.0 };
        }
        let last_column = (position + distance.abs() + columns).ceil() as usize;
        let longest = (self.editor.buffer().longest_line())
            .max(self.longest_visible_line(page_rows, last_column) + 1)
            .max(self.gap_columns + 1);

        ScrollRange {
            position,
            max: longest as f64 - columns,
        }
    }

    /// Ширина в ячейках самой длинной строки среди `page_rows` рядов экрана. Дальше ячейки
    /// `last_column` строки не просматриваются.
    fn longest_visible_line(&self, page_rows: f64, last_column: usize) -> usize {
        let editor = &self.editor;
        let bottom = (editor.top() + page_rows).ceil() as usize;
        let rows = editor.top() as usize..bottom.min(editor.rows());
        let widths = rows.map(|row| seek_line(editor, editor.line_at(row), last_column).1);

        widths.max().unwrap_or(0)
    }

    fn shift(&mut self, (cell_shift, row_shift): (f64, f64)) {
        self.editor.apply(Command::ScrollSideways(cell_shift));
        self.editor.apply(Command::Scroll(row_shift));
        self.keep_filled();
    }

    pub(super) fn is_scrolling(&self, now: Instant) -> bool {
        self.vertical.is_moving(now) || self.horizontal.is_moving(now)
    }

    /// Когда рисовать следующий кадр; `true` - до этого времени нужен каждый кадр.
    pub(super) fn next_redraw(&self, now: Instant) -> Option<(Instant, bool)> {
        let redraws = [
            self.vertical.next_redraw(now),
            self.horizontal.next_redraw(now),
        ];
        let priority = |&(at, every_frame): &(Instant, bool)| (!every_frame, at);

        redraws.into_iter().flatten().min_by_key(priority)
    }

    /// Есть ли `revision` в нынешней истории правок.
    pub(super) fn is_in_history(&self, revision: u64) -> bool {
        revision >= self.history_start
    }

    /// Прерывает плавную прокрутку: текст остаётся там, где он нарисован в `now`.
    pub(super) fn stop_animations(&mut self, now: Instant) {
        let cell_shift = self.horizontal.stop(self.editor.left(), now);
        let row_shift = self.vertical.stop(self.editor.top(), now);
        self.shift((cell_shift, row_shift));
    }

    /// Прерывает прокрутку и убирает полосу: текста больше не видно.
    pub(super) fn hide(&mut self, now: Instant) {
        let cell_shift = self.horizontal.hide(self.editor.left(), now);
        let row_shift = self.vertical.hide(self.editor.top(), now);
        self.shift((cell_shift, row_shift));
    }

    /// Выполняет команду, не прерывая плавную прокрутку: она продолжается с нарисованного места.
    fn run_keeping_scroll(&mut self, command: Command, now: Instant) {
        self.change_keeping_scroll(|open_text| open_text.edit(command), now);
    }

    /// То же для нескольких команд; за конец текст не уходит, когда выполнены все.
    fn change_keeping_scroll(&mut self, change: impl FnOnce(&mut Self), now: Instant) {
        let (pause_shift, paused_animation) = self.vertical.pause(self.editor.top(), now);
        self.shift((0.0, pause_shift));
        change(self);
        let resume_shift = self
            .vertical
            .resume(paused_animation, self.row_range(), now);
        self.shift((0.0, resume_shift));
    }

    /// Подгоняет перенос строк под размер места и показывает курсор, если показ был отложен или
    /// видимый курсор ушёл за край места, когда в том же окне изменилась панель или
    /// переключили перенос (`keeps_caret`). Смена размера окна текст к курсору не прокручивает.
    pub(super) fn update_layout(
        &mut self,
        (visible_size, window_size): (VisibleSize, WindowSize),
        keeps_caret: bool,
        now: Instant,
    ) {
        let old_layout = self.last_layout.replace((visible_size, window_size));
        let was_caret_visible = keeps_caret
            && old_layout.is_some_and(|(old_size, old_window)| {
                old_window == window_size && self.is_caret_visible(old_size)
            });
        if self.editor.wrap_width() != visible_size.wrap_width {
            self.run_keeping_scroll(visible_size.wrap_command(), now);
        }
        if let Some(scroll_mode) = self.pending_scroll.take() {
            self.apply_scroll_mode(scroll_mode, Some(visible_size), now);
            self.hide(now);
        } else if was_caret_visible && !self.is_caret_visible(visible_size) {
            self.reveal(visible_size, now);
        }
        self.keep_filled();
    }

    /// Ставит перенос всех строк, посчитанный вне потока окна.
    pub(super) fn finish_wrap(&mut self, wrapped_lines: WrappedLines, now: Instant) {
        self.run_keeping_scroll(Command::FinishWrap(wrapped_lines), now);
    }

    /// Виден ли курсор целиком, если на экране помещается `visible_size`.
    fn is_caret_visible(&self, visible_size: VisibleSize) -> bool {
        let is_within =
            |place: f64, start: f64, size: f64| place >= start && place + 1.0 <= start + size;
        let row = self.editor.row_at(self.editor.caret_position()) as f64;
        let is_column_visible = || {
            let cell = caret_column(&self.editor);

            is_within(cell, self.editor.left(), visible_size.columns)
        };

        is_within(row, self.editor.top(), visible_size.page_rows)
            && (self.editor.wrap_width() > 0 || is_column_visible())
    }

    /// Отправляет текст на запись.
    pub(super) fn write(&mut self, overwrite: Overwrite, cx: &mut Cx<Texts>) {
        let (state, snapshot) = (self.editor.state(), self.editor.take_snapshot());
        cx.send(DiskMsg::Write {
            snapshot,
            state,
            overwrite,
        });
    }

    /// Отправляет текст `source` на запись в файл `target`.
    pub(super) fn write_as(&mut self, source: PathBuf, target: PathBuf, cx: &mut Cx<Texts>) {
        let (state, snapshot) = (self.editor.state(), self.editor.take_snapshot());
        cx.send(DiskMsg::WriteAs {
            source,
            snapshot: snapshot.with_path(target),
            state,
        });
    }

    /// Выполняет команду, после которой содержимое совпадает с файлом, и запоминает отметку файла
    /// `disk`.
    pub(super) fn apply_disk_state(
        &mut self,
        command: Command,
        disk: Option<FileStamp>,
        now: Instant,
    ) {
        self.run_keeping_scroll(command, now);
        self.disk = disk;
    }

    /// Заменяет текст прочитанным с диска; история правок начинается заново.
    pub(super) fn reload(&mut self, buffer: Buffer, disk: Option<FileStamp>, now: Instant) {
        self.apply_disk_state(Command::Reload(buffer), disk, now);
        self.history_start = self.editor.buffer().revision();
    }

    /// Чем показан файл `path` с этим содержимым.
    pub(super) fn content_kind(&self, path: &Path) -> ContentKind {
        ContentKind::of_read(path, self.editor.buffer().is_pointer())
    }

    pub(super) fn set_detected_indentation(&mut self, layer: IndentationLayer) {
        self.indentation.detected_indentation = layer;
    }

    pub(super) fn set_editorconfig(&mut self, layer: IndentationLayer) {
        self.indentation.editorconfig = layer;
    }

    /// Складывает отступ файла `path` из `.editorconfig`, настроек, угаданного по тексту и принятого
    /// в языке.
    pub(super) fn update_indentation(&mut self, path: &Path, views: &ViewReader, now: Instant) {
        let FileIndentation {
            editorconfig,
            detected_indentation,
        } = self.indentation;
        let text = self.editor.buffer().snapshot();
        let (setting, language) = (views.read::<IndentationSetting>(&()))
            .map(|it| (it.of_file(path, &text), it.language_default(path, &text)))
            .unwrap_or_default();
        let indentation = editorconfig
            .or(setting)
            .or(detected_indentation)
            .or(language)
            .resolve();
        if indentation != self.editor.indentation() {
            self.run_keeping_scroll(Command::SetIndentation(indentation), now);
        }
    }

    /// Переносятся ли строки: переключатель этого текста важнее настройки.
    pub(super) fn is_wrapped(&self, views: &ViewReader) -> bool {
        let is_wrapped_by_setting = || views.read::<WrapSetting>(&()).is_some_and(|wraps| *wraps);

        self.wraps.unwrap_or_else(is_wrapped_by_setting)
    }

    pub(super) fn has_multiple_carets(&self) -> bool {
        self.editor.carets().nth(1).is_some()
    }

    /// Ставит курсоры, прокрутку и свёртки, как в `view_state`.
    pub(super) fn apply_view_state(&mut self, view_state: &FileViewState) {
        view_state.apply_to(&mut self.editor);
    }

    /// Заменяет весь текст и ставит курсор в начало. Файл, который открыт не как текст, не
    /// меняется; тогда возвращает `false`.
    #[must_use]
    pub(super) fn replace(&mut self, text: &str) -> bool {
        if !self.editor.buffer().is_supported() {
            return false;
        }
        self.apply(Command::SelectAll);
        self.apply(Command::Insert(text.into()));
        let caret_position = TextPosition { line: 0, column: 0 };
        let select = false;
        self.apply(Command::SetCaret {
            caret_position,
            select,
        });

        true
    }

    /// Как `replace`, но у безымянного текста возвращается и история правок.
    #[must_use]
    pub(super) fn restore(&mut self, rescued: &RescuedText) -> bool {
        match rescued.history.clone() {
            Some(history) => {
                self.apply(Command::Restore {
                    text: rescued.text.clone(),
                    history,
                });

                true
            }
            None => self.replace(&rescued.text),
        }
    }

    /// Общая правка, которую отменит или, при `is_redo`, вернёт следующий шаг истории.
    pub(super) fn shared_edit(&self, is_redo: bool) -> Option<u64> {
        let state = match is_redo {
            true => self.editor.redo_state()?,
            false => self.editor.state(),
        };
        let mut edits = self.shared_edits.iter();

        (edits.find(|(_, after)| *after == state)).map(|(group, _)| *group)
    }

    /// Выполняет команду; за конец текст после неё не уходит.
    pub(super) fn apply(&mut self, command: Command) {
        self.edit(command);
        self.keep_filled();
    }

    /// Выполняет команду и записывает правки в журнал.
    fn edit(&mut self, command: Command) {
        let old_revision = self.editor.buffer().revision();
        self.editor.apply(command);
        let buffer = self.editor.buffer();
        let new_revision = buffer.revision();
        if new_revision == old_revision {
            return;
        }
        let changes: Option<Vec<_>> = (buffer.changes_since(old_revision)).map(|it| it.collect());
        // Свёртки, о которых просили, уехали вместе со строками. Задетые правкой забываются:
        // пользователь их не разворачивал, и просившие решат о них заново.
        let new_place = |fold: &(usize, usize)| match &changes {
            Some(changes) => shifted_fold(*fold, changes.iter().copied()),
            None => None,
        };
        self.asked_folds = self.asked_folds.iter().filter_map(new_place).collect();
        match changes {
            Some(changes) => self
                .journal
                .push(changes.into_iter().copied(), new_revision),
            None => self.journal = EditJournal::new(new_revision),
        }
    }

    /// Прокручивает текст после команды. Если места на экране ещё нет, показ курсора откладывается.
    pub(super) fn apply_scroll_mode(
        &mut self,
        scroll_mode: ScrollMode,
        visible_size: Option<VisibleSize>,
        now: Instant,
    ) {
        let is_landing = matches!(
            scroll_mode,
            ScrollMode::JumpTo { .. } | ScrollMode::UpperThird
        );
        self.landing = is_landing.then_some(scroll_mode);
        match (scroll_mode, visible_size) {
            (ScrollMode::Stay, _) => {}
            (ScrollMode::Reveal | ScrollMode::JumpTo { .. } | ScrollMode::UpperThird, None) => {
                self.pending_scroll = Some(scroll_mode)
            }
            (ScrollMode::Page(_), None) => {}
            (ScrollMode::Reveal, Some(visible_size)) => self.reveal(visible_size, now),
            (
                ScrollMode::JumpTo { center },
                Some(VisibleSize {
                    columns, page_rows, ..
                }),
            ) => {
                let row = self.editor.row_at(self.editor.caret_position());
                let row_shift =
                    (self.vertical).scroll_to_row((row, center), page_rows, self.row_range(), now);
                let cell_shift = self.reveal_selection(columns, now);
                self.shift((cell_shift, row_shift));
            }
            (
                ScrollMode::UpperThird,
                Some(VisibleSize {
                    columns, page_rows, ..
                }),
            ) => {
                let caret = self.editor.caret_position();
                let selection_start = self.editor.selection().map_or(caret, |(start, _)| start);
                let row = self.editor.row_at(selection_start) as f64 - (page_rows / 3.0).floor();
                self.shift((-self.editor.left(), row - self.editor.top()));
                // Найденное дальше видимых колонок показывается, как при переходе к нему.
                let cell_shift = self.reveal_selection(columns, now);
                self.shift((cell_shift, 0.0));
            }
            (
                ScrollMode::Page(row_count),
                Some(VisibleSize {
                    columns, page_rows, ..
                }),
            ) => {
                let row = self.editor.row_at(self.editor.caret_position()) as f64;
                let row_shift =
                    self.vertical
                        .page((row, page_rows), row_count, self.row_range(), now);
                let cell_shift = self.reveal_cell(columns, now);
                self.shift((cell_shift, row_shift));
            }
        }
    }

    fn reveal(
        &mut self,
        VisibleSize {
            columns, page_rows, ..
        }: VisibleSize,
        now: Instant,
    ) {
        let row = self.editor.row_at(self.editor.caret_position()) as f64;
        let row_shift =
            self.vertical
                .scroll_into_view((row, row + 1.0), page_rows, self.editor.top(), now);
        let cell_shift = self.reveal_cell(columns, now);
        self.shift((cell_shift, row_shift));
    }

    /// Ряды выше места перехода появились или пропали: ставит его туда же, где его показали.
    pub(super) fn land_again(&mut self, visible_size: Option<VisibleSize>, now: Instant) {
        if let Some(scroll_mode) = self.landing {
            self.apply_scroll_mode(scroll_mode, visible_size, now);
        }
    }

    /// Ставит номера прежнего текста, свёртки и промежутки, о которых просят другие компоненты.
    /// Возвращает, изменилось ли что-нибудь; прежние не прерывают плавную прокрутку.
    pub(super) fn set_line_gaps(
        &mut self,
        old_line_count: Option<usize>,
        folds: Vec<(usize, usize)>,
        gaps: Vec<Gap>,
        now: Instant,
    ) -> bool {
        let gaps = self.editor.valid_gaps(gaps);
        let is_same = self.editor.old_line_count() == old_line_count
            && self.asked_folds == folds
            && self.editor.gaps() == gaps;
        if !is_same {
            let change = |open_text: &mut Self| {
                open_text.edit(Command::OldNumbers(old_line_count));
                open_text.set_asked_folds(folds);
                open_text.edit(Command::Gaps(gaps));
            };
            self.change_keeping_scroll(change, now);
        }

        !is_same
    }

    /// Сворачивает то, что просят другие компоненты, и разворачивает то, о чём больше не просят. Верх
    /// области просмотра остаётся на той же строке: его держат сами команды свёрток.
    fn set_asked_folds(&mut self, folds: Vec<(usize, usize)>) {
        let is_folded = |editor: &Editor, fold: &(usize, usize)| {
            editor.folds().iter().any(|it| (it.head, it.last) == *fold)
        };
        let old = std::mem::take(&mut self.asked_folds);
        for fold in old.iter().filter(|fold| !folds.contains(fold)) {
            if is_folded(&self.editor, fold) {
                self.edit(Command::Fold(fold.0, fold.1));
            }
        }
        for &(head, last) in &folds {
            if !is_folded(&self.editor, &(head, last)) {
                let rows = 1;
                self.edit(Command::FoldTall { head, last, rows });
            }
        }
        self.asked_folds = folds;
    }

    /// Состояние показа, с которым файл откроют снова.
    pub(super) fn view_state(&self) -> Option<FileViewState> {
        FileViewState::of(&self.editor, &self.asked_folds)
    }

    /// Видимые строки свёрток, о которых просили, а команда их развернула.
    pub(super) fn take_unfolded(&mut self) -> Vec<usize> {
        let editor = &self.editor;
        let is_folded = |head: usize| editor.folds().iter().any(|fold| fold.head == head);
        let (still_folded, unfolded_folds): (Vec<_>, Vec<_>) =
            (std::mem::take(&mut self.asked_folds).into_iter()).partition(|fold| is_folded(fold.0));
        self.asked_folds = still_folded;

        unfolded_folds.into_iter().map(|fold| fold.0).collect()
    }

    /// Прокручивает текст так, чтобы промежуток был виден целиком вместе со строкой над ним.
    pub(super) fn reveal_gap(&mut self, gap: Gap, visible_size: VisibleSize, now: Instant) {
        let start = self.editor.gap_row(gap.next_line);
        let end = (start + gap.rows) as f64;
        let rows = (start.saturating_sub(1) as f64, end);
        let page_rows = visible_size.page_rows;
        let row_shift = (self.vertical).scroll_into_view(rows, page_rows, self.editor.top(), now);
        self.shift((0.0, row_shift));
    }

    /// Показывает ячейку курсора; возвращает сдвиг вбок. Текст с переносом строк вбок не
    /// прокручивается.
    fn reveal_cell(&mut self, columns: f64, now: Instant) -> f64 {
        if self.editor.wrap_width() > 0 {
            return 0.0;
        }
        let cell = caret_column(&self.editor);

        (self.horizontal).scroll_into_view((cell, cell + 1.0), columns, self.editor.left(), now)
    }

    /// Показывает выделенное в строке курсора вместе с курсором; из не помещающегося видно начало.
    /// Если другой край выделения в другой строке, показывает только курсор.
    fn reveal_selection(&mut self, columns: f64, now: Instant) -> f64 {
        let (editor, caret) = (&self.editor, self.editor.caret_position());
        let (start, end) = editor.selection().unwrap_or((caret, caret));
        let cell_of = |position: TextPosition| match position.line == caret.line {
            true => position_column(editor, position),
            false => caret_column(editor),
        };
        let (start, end) = (cell_of(start), cell_of(end));
        let shown_cells = (start.min(end), start.max(end) + 1.0);

        (self.horizontal).scroll_into_view(shown_cells, columns, self.editor.left(), now)
    }

    /// Прокручивает на `cell_delta` ячеек и `row_delta` рядов; `page` - сколько ячеек и рядов
    /// видно. Плавная прокрутка прерывается.
    pub(super) fn scroll_by(
        &mut self,
        (cell_delta, row_delta): (f64, f64),
        page: (f64, f64),
        now: Instant,
    ) {
        let row_range = self.row_range();
        let mut shift = (0.0, 0.0);
        self.landing = None;
        if cell_delta != 0.0 {
            let cell_range = self.cell_range(page, cell_delta);
            shift.0 = self.horizontal.scroll_by(cell_delta, cell_range, now);
        }
        if row_delta != 0.0 {
            shift.1 = self.vertical.scroll_by(row_delta, row_range, now);
        }
        self.shift(shift);
    }

    /// Ползунок полосы `scrollbar` тянут на высоте `y` области.
    pub(super) fn drag_bar(&mut self, y: f64, scrollbar: ScrollbarGeometry, now: Instant) {
        self.landing = None;
        let row_shift = self.vertical.drag_bar(y, scrollbar, self.editor.top(), now);
        self.shift((0.0, row_shift));
    }

    pub(super) fn release_bar(&mut self) {
        self.vertical.release_bar();
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё.
    pub(super) fn hover_bar(&mut self, is_hovered: bool, now: Instant) {
        self.vertical.hover_bar(is_hovered, now);
    }

    /// Прокручивает колесом или тачпадом текст в области `rect`. Колесо с Shift прокручивает вбок.
    pub(super) fn wheel(
        &mut self,
        wheel: (MouseScrollDelta, TouchPhase),
        rect: Rect,
        views: &ViewReader,
        now: Instant,
    ) {
        self.landing = None;
        let grid = self.row_layout(rect, now, views).grid;
        let page = grid.page(rect);
        let (horizontal_input, vertical_input) = wheel_by_axis(
            wheel,
            views.are_modifiers_held(Gesture::Sideways.mods()),
            (f64::from(grid.cell), grid.line as f64),
        );
        let row_range = self.row_range();
        let cell_shift = horizontal_input.map_or(0.0, |it| {
            let distance = match it {
                WheelInput::Notch(cells) | WheelInput::Fingers(cells) => cells,
                WheelInput::FingersLifted => 0.0,
            };
            let cell_range = self.cell_range(page, distance);

            self.horizontal.wheel(it, cell_range, now)
        });
        let row_shift = vertical_input.map_or(0.0, |it| self.vertical.wheel(it, row_range, now));
        self.shift((cell_shift, row_shift));
    }

    /// Непрозрачность полосы прокрутки.
    pub(super) fn scrollbar_alpha(&self, now: Instant) -> u32 {
        self.vertical.scrollbar_alpha(now)
    }

    /// Когда кончается последняя плавная прокрутка.
    pub(super) fn scroll_end_time(&self) -> Option<Instant> {
        let animations = [self.vertical.animation(), self.horizontal.animation()];

        animations
            .into_iter()
            .flatten()
            .map(|animation| animation.end())
            .max()
    }

    /// Левая ячейка и верхний ряд, нарисованные в `now`.
    pub(super) fn drawn_origin(&self, now: Instant) -> (f64, f64) {
        let cell = self.horizontal.drawn_position(self.editor.left(), now);

        (cell, self.vertical.drawn_position(self.editor.top(), now))
    }

    /// Граница символов под точкой `at` области `rect` в `now`.
    pub(super) fn caret_position_at(
        &self,
        at: Point,
        rect: Rect,
        now: Instant,
        views: &ViewReader,
    ) -> TextPosition {
        self.row_layout(rect, now, views)
            .caret_position_at(at, rect)
    }

    /// Символ под точкой `at` области `rect` в `now`.
    pub(super) fn char_at(
        &self,
        at: Point,
        rect: Rect,
        now: Instant,
        views: &ViewReader,
    ) -> TextPosition {
        self.row_layout(rect, now, views).char_at(at, rect)
    }

    /// Символ под точкой `at` области `rect` в `now`. За концом ряда это граница, как у курсора.
    pub(super) fn char_for_word(
        &self,
        at: Point,
        rect: Rect,
        now: Instant,
        views: &ViewReader,
    ) -> TextPosition {
        self.row_layout(rect, now, views).char_for_word(at, rect)
    }

    /// Сколько текста видно в области `rect`.
    pub(super) fn visible_size(&self, rect: Rect, views: &ViewReader) -> VisibleSize {
        let origin = (self.editor.left(), self.editor.top());
        let layout = RowLayout::new(
            &self.editor,
            origin,
            (views.style(), views.fonts()),
            0,
            None,
        );
        let columns = layout.grid.columns(rect.area().width);

        VisibleSize {
            columns,
            page_rows: page_rows(rect.area().height, layout.grid.line) as f64,
            wrap_width: match self.is_wrapped(views) {
                // Последняя ячейка остаётся курсору в конце ряда.
                true => (columns as usize - 1).max(1),
                false => 0,
            },
        }
    }

    /// Ряды из опубликованного вида `Viewport` текста `path`, если они годятся для области `rect` в
    /// `now`: размер области тот же, текст не прокручивается, и вид посчитан для нынешней
    /// прокрутки.
    pub(super) fn published_rows<'a>(
        &self,
        path: &PathBuf,
        rect: Rect,
        now: Instant,
        views: &ViewReader<'a>,
    ) -> Option<&'a [Row]> {
        let origin = (self.editor.left(), self.editor.top());
        let (_, place) = views.place(&text_area(path.clone()))?;
        let (published_area, painted_area) = (place.rect.area(), rect.area());
        let viewport = views.read::<Viewport>(path)?;
        let is_same_layout = (published_area.width, published_area.height)
            == (painted_area.width, painted_area.height)
            && self.drawn_origin(now) == origin
            && (viewport.left, viewport.top) == origin;

        is_same_layout.then_some(&viewport.rows[..])
    }

    fn preedit_text(&self) -> Option<&str> {
        self.preedit.as_ref().map(|preedit| &preedit.text[..])
    }

    /// Раскладка рядов, нарисованных в `now`.
    pub(super) fn row_layout<'a>(
        &'a self,
        rect: Rect,
        now: Instant,
        views: &ViewReader<'a>,
    ) -> RowLayout<'a> {
        let width = rect.area().width;

        RowLayout::new(
            &self.editor,
            self.drawn_origin(now),
            (views.style(), views.fonts()),
            width,
            self.preedit_text(),
        )
    }
}

impl ComputeView<Text> for OpenText {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> TextView {
        let snapshot = self.editor.buffer().snapshot();

        TextView {
            opening_id: self.opening_id,
            history_start: self.history_start,
            state: self.editor.state(),
            temporary: self.temporary,
            is_dirty: self.is_unsaved(views.read::<PendingWrite>(path).copied()),
            unsaved_edits: self.editor.unsaved_step_count(),
            history: is_untitled(path).then(|| self.editor.history()),
            disk: self.disk,
            languages: views
                .read::<Languages>(&())
                .and_then(|enabled| enabled.chain_of(path, &snapshot)),
            is_supported: self.editor.buffer().is_supported(),
            line_break: self.editor.buffer().line_break(),
            indentation: self.editor.indentation(),
            wraps: self.wraps,
            save_folder: self.save_folder.clone(),
            snapshot,
        }
    }
}

impl ComputeView<Viewport> for OpenText {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> ViewportView {
        let place = views.place(&text_area(path.clone()));
        let area = place
            .map_or(Rect::default(), |(_, place)| place.rect)
            .area();
        let origin = (self.editor.left(), self.editor.top());
        let layout = RowLayout::new(
            &self.editor,
            origin,
            (views.style(), views.fonts()),
            area.width,
            self.preedit_text(),
        );

        ViewportView {
            top: self.editor.top(),
            left: self.editor.left(),
            vertical_animation: self.vertical.animation(),
            horizontal_animation: self.horizontal.animation(),
            rows: layout.rows(area.height),
            gaps: (layout.visible_gaps(area.height))
                .map(|(gap, top)| (gap.next_line, top))
                .collect(),
            grid: layout.grid,
            total: self.editor.rows(),
            max_top: self.max_top(),
        }
    }
}

impl ComputeView<Caret> for OpenText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> CaretView {
        CaretView {
            position: self.editor.caret_position(),
            selection: self.editor.selection(),
            carets: self.editor.carets().collect(),
            cell: self.editor.cell_column(self.editor.caret_position()),
            selected: self.editor.selected_len(),
        }
    }
}

impl ComputeView<StatusParts> for OpenText {
    /// Сведения о тексте; о вкладке не с текстом говорит её просмотр.
    fn compute_view(&self, _: &PathBuf, views: &mut TrackingReader) -> Vec<StatusPart> {
        let buffer = self.editor.buffer();
        if !buffer.is_supported() {
            return Vec::new();
        }
        let line_break = match buffer.line_break() {
            "\r\n" => "CRLF",
            "\r" => "CR",
            _ => "LF",
        };
        let Indentation {
            style,
            size,
            tab_width,
        } = self.editor.indentation();
        let has_tabs = style == IndentStyle::Tabs;
        let layout = Phrase::TextLayout {
            line_break: line_break.into(),
            has_tabs,
            size: if has_tabs { tab_width } else { size },
        };
        let encoding = Phrase::EncodingIs(shown(buffer.encoding().name()));
        let caret = self.editor.caret_position();
        let position = Phrase::CaretAt {
            line: caret.line + 1,
            column: self.editor.cell_column(caret) + 1,
        };
        let selection = self.selection_phrase(views);
        let selection = selection.map(|it| StatusPart::new(StatusSlot::Selection, it));
        let parts = [
            StatusPart::new(StatusSlot::Encoding, encoding).clickable(),
            StatusPart::new(StatusSlot::TextLayout, layout),
            StatusPart::new(StatusSlot::Position, position),
        ];

        selection.into_iter().chain(parts).collect()
    }
}

impl OpenText {
    /// Сколько стоит курсоров или сколько выделено; выделенное не показывается, пока открыта
    /// строка поиска.
    fn selection_phrase(&self, views: &mut TrackingReader) -> Option<Phrase> {
        let count = self.editor.carets().count();
        if count > 1 {
            return Some(Phrase::Count(CountNoun::Carets, count));
        }
        let (start, end) = self.editor.selection()?;
        let selected = Phrase::Selected {
            chars: self.editor.selected_len(),
            lines: end.line - start.line + 1,
        };

        views.read::<Prompt>(&()).is_none().then_some(selected)
    }
}

impl ComputeView<TextViewState> for OpenText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> Option<FileViewState> {
        self.view_state()
    }
}

impl ComputeView<Journal> for OpenText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> JournalView {
        JournalView(self.journal.clone())
    }
}
