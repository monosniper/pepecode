//! Открытый текст: правки, прокрутка, место под точкой и его виды.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Buffer, Command, Editor, TextPosition};
use pepe_lib::{
    editor::scroll::{TOUCHPAD_SPEED, WHEEL_LINES, WheelInput, wheel_of},
    keymap::Gesture,
    session::file_view_states::FileViewState,
};
use pepe_ui::draw::code::caret_column;
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Texts,
    grid::RowLayout,
    journal::EditJournal,
    view::{
        Caret, CaretView, Journal, JournalView, Row, Text, TextView, TextViewState, Viewport,
        ViewportView,
    },
};
use crate::{
    config::view::{Languages, WrapSetting},
    disk::{
        msg::{DiskMsg, Overwrite},
        view::PendingWrite,
    },
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        view::{Point, Rect},
    },
    panes::view::text_area,
    system::FileStamp,
    widget::scroll::{Scroll, ScrollRange, ScrollbarGeometry},
};

pub(super) struct OpenText {
    editor: Editor,
    /// Прокрутка верха текста, в рядах.
    vertical: Scroll,
    /// Прокрутка вбок, в ячейках.
    horizontal: Scroll,
    /// Как показать курсор, когда у текста появится место.
    pending_scroll: Option<ScrollMode>,
    /// Перенос строк, если его переключали у этого текста.
    pub(super) wraps: Option<bool>,
    disk: Option<FileStamp>,
    journal: EditJournal,
    /// Первая ревизия: у прежних открытий файла все меньше.
    opened: u64,
    /// Ревизия, с которой идёт история правок.
    loaded: u64,
    /// Открыт только ради предпросмотра.
    pub(super) temporary: bool,
    pub(super) pending_save: Option<PendingSave>,
    /// Клавиши у предпросмотра справа, а не у самого текста.
    pub(super) preview_focused: bool,
}

/// Видимых ячеек, целых рядов и ширина переноса (ноль - строки не переносятся).
#[derive(Clone, Copy, Debug)]
pub(super) struct VisibleSize {
    pub(super) columns: f64,
    pub(super) page: f64,
    pub(super) wrap: usize,
}

/// Что делать с областью просмотра после команды.
#[derive(Clone, Copy, Debug)]
pub(super) enum ScrollMode {
    /// Стоит.
    Stay,
    /// Курсор виден сразу.
    Reveal,
    /// Место перехода: ряд курсора в середине, без `center` - только виден с запасом.
    JumpTo { center: bool },
    /// Начало выделенного - в трети области, колонки - с первой.
    UpperThird,
    /// Проезжает столько рядов вместе с курсором.
    Page(f64),
}

/// Просьба записать ещё раз, пока файл пишется.
#[derive(Clone, Copy)]
pub(super) struct PendingSave {
    pub(super) overwrite: Overwrite,
    /// Версия вида `PendingWrite`, при которой просили: другая - другая запись.
    pub(super) write_version: u64,
}

impl OpenText {
    pub(super) fn new(buffer: Buffer, disk: Option<FileStamp>, temporary: bool) -> Self {
        let opened = buffer.revision();

        OpenText {
            editor: Editor::new(buffer),
            vertical: Scroll::default(),
            horizontal: Scroll::default(),
            pending_scroll: None,
            wraps: None,
            disk,
            journal: EditJournal::new(opened),
            opened,
            loaded: opened,
            temporary,
            pending_save: None,
            preview_focused: false,
        }
    }

    /// Объём файла по отметке диска.
    pub(super) fn bytes(&self) -> Option<u64> {
        self.disk.map(|(_, bytes)| bytes)
    }

    pub(super) fn editor(&self) -> &Editor {
        &self.editor
    }

    /// Не сохранён: правлен после записанного или не то, что сейчас пишется (ревизия `writing`).
    pub(super) fn unsaved(&self, writing: Option<u64>) -> bool {
        let revision = self.editor.buffer().revision();

        self.editor.is_dirty() || writing.is_some_and(|it| it != revision)
    }

    /// Ряды: верх и наибольший верх.
    fn rows_span(&self) -> ScrollRange {
        ScrollRange {
            position: self.editor.top(),
            max: self.editor.rows() as f64 - 1.0,
        }
    }

    /// Ячейки: левый край и наибольший при `columns` видимых; переносимый текст вбок не ходит.
    fn cells_span(&self, columns: f64) -> ScrollRange {
        let longest = self.editor.buffer().longest_line() as f64;
        let wraps = self.editor.wrap_width() > 0;

        ScrollRange {
            position: self.editor.left(),
            max: if wraps { 0.0 } else { longest - columns },
        }
    }

    fn shift(&mut self, (cells, rows): (f64, f64)) {
        self.editor.apply(Command::ScrollSideways(cells));
        self.editor.apply(Command::Scroll(rows));
    }

    pub(super) fn is_scrolling(&self, now: Instant) -> bool {
        self.vertical.is_moving(now) || self.horizontal.is_moving(now)
    }

    /// Когда рисовать дальше; `true` - до этого времени нужен каждый кадр.
    pub(super) fn due(&self, now: Instant) -> Option<(Instant, bool)> {
        let dues = [
            self.vertical.next_redraw(now),
            self.horizontal.next_redraw(now),
        ];
        let frames = |&(at, frames): &(Instant, bool)| (!frames, at);

        dues.into_iter().flatten().min_by_key(frames)
    }

    /// Нынешней ли истории правок принадлежит `revision`.
    pub(super) fn owns(&self, revision: u64) -> bool {
        revision >= self.loaded
    }

    /// Плавная прокрутка прервана на нарисованном в `now`.
    pub(super) fn stop_animations(&mut self, now: Instant) {
        let cells = self.horizontal.stop(self.editor.left(), now);
        let rows = self.vertical.stop(self.editor.top(), now);
        self.shift((cells, rows));
    }

    /// Текста не видно.
    pub(super) fn hide(&mut self, now: Instant) {
        let cells = self.horizontal.hide(self.editor.left(), now);
        let rows = self.vertical.hide(self.editor.top(), now);
        self.shift((cells, rows));
    }

    /// Команда, которая плавной прокрутки не прерывает: она продолжается с нарисованного.
    fn run_keeping_scroll(&mut self, command: Command, now: Instant) {
        let (shift, paused) = self.vertical.pause(self.editor.top(), now);
        self.shift((0.0, shift));
        self.apply(command);
        let rows = self.vertical.resume(paused, self.rows_span(), now);
        self.shift((0.0, rows));
    }

    /// Текст `text` дописан в конец: область, в которой был виден конец, идёт за ним; плавная
    /// прокрутка не прервана.
    pub(super) fn append(&mut self, text: String, room: Option<VisibleSize>, now: Instant) {
        let (last, top) = (self.rows_span().max, self.editor.top());
        self.run_keeping_scroll(Command::Append(text), now);
        if let Some(VisibleSize { page, .. }) = room
            && last < top + page
        {
            let grown = self.rows_span().max;
            self.shift((0.0, (grown + 1.0 - page - top).max(0.0)));
        }
    }

    /// Место текста: перенос по ширине, отложенный показ курсора.
    pub(super) fn update_layout(&mut self, room: VisibleSize, now: Instant) {
        if self.editor.wrap_width() != room.wrap {
            self.run_keeping_scroll(Command::Wrap(room.wrap), now);
        }
        if let Some(follow) = self.pending_scroll.take() {
            self.follow(follow, Some(room), now);
            self.hide(now);
        }
    }

    /// Нынешний текст - на диск.
    pub(super) fn write(&mut self, overwrite: Overwrite, cx: &mut Cx<Texts>) {
        let (state, snapshot) = (self.editor.state(), self.editor.take_snapshot());
        cx.send(DiskMsg::Write {
            snapshot,
            state,
            overwrite,
        });
    }

    /// Содержимое, которое при отметке `disk` совпадало с файлом.
    pub(super) fn apply_disk_state(
        &mut self,
        command: Command,
        disk: Option<FileStamp>,
        now: Instant,
    ) {
        self.run_keeping_scroll(command, now);
        self.disk = disk;
    }

    /// Прочитанное с диска вместо текста: история правок - заново.
    pub(super) fn reload(&mut self, buffer: Buffer, disk: Option<FileStamp>, now: Instant) {
        self.apply_disk_state(Command::Reload(buffer), disk, now);
        self.loaded = self.editor.buffer().revision();
    }

    /// Переносятся ли строки: своё переключение важнее настройки.
    pub(super) fn wrapped(&self, views: &ViewReader) -> bool {
        let usual = || views.read::<WrapSetting>(&()).is_some_and(|wraps| *wraps);

        self.wraps.unwrap_or_else(usual)
    }

    /// Несколько ли курсоров.
    pub(super) fn has_multiple_carets(&self) -> bool {
        self.editor.carets().nth(1).is_some()
    }

    /// Курсоры, прокрутка и свёртки - как в месте `placement`.
    pub(super) fn put(&mut self, placement: &FileViewState) {
        placement.apply_to(&mut self.editor);
    }

    /// Весь текст - другой, курсор - в начало; не текст не трогается.
    pub(super) fn replace(&mut self, text: &str) {
        if !self.editor.buffer().is_supported() {
            return;
        }
        self.apply(Command::SelectAll);
        self.apply(Command::Insert(text.into()));
        let caret_position = TextPosition { line: 0, column: 0 };
        let select = false;
        self.apply(Command::SetCaret {
            caret_position,
            select,
        });
    }

    /// Команда тексту; правка - в журнал.
    pub(super) fn apply(&mut self, command: Command) {
        let before = self.editor.buffer().revision();
        self.editor.apply(command);
        let buffer = self.editor.buffer();
        let after = buffer.revision();
        if after == before {
            return;
        }
        match buffer.changes_since(before) {
            Some(changes) => self.journal.push(changes.copied(), after),
            None => self.journal = EditJournal::new(after),
        }
    }

    /// Область следует за курсором: места нет - покажется с ним.
    pub(super) fn follow(&mut self, follow: ScrollMode, room: Option<VisibleSize>, now: Instant) {
        match (follow, room) {
            (ScrollMode::Stay, _) => {}
            (ScrollMode::Reveal | ScrollMode::JumpTo { .. } | ScrollMode::UpperThird, None) => {
                self.pending_scroll = Some(follow)
            }
            (ScrollMode::Page(_), None) => {}
            (ScrollMode::Reveal, Some(room)) => self.reveal(room, now),
            (ScrollMode::JumpTo { center }, Some(VisibleSize { columns, page, .. })) => {
                let row = self.editor.row_at(self.editor.caret_position());
                let rows =
                    (self.vertical).scroll_to_row((row, center), page, self.rows_span(), now);
                let cells = self.reveal_cell(columns, now);
                self.shift((cells, rows));
            }
            (ScrollMode::UpperThird, Some(VisibleSize { page, .. })) => {
                let caret = self.editor.caret_position();
                let start = self.editor.selection().map_or(caret, |(start, _)| start);
                let row = self.editor.row_at(start) as f64 - (page / 3.0).floor();
                self.shift((-self.editor.left(), row - self.editor.top()));
            }
            (ScrollMode::Page(lines), Some(VisibleSize { columns, page, .. })) => {
                let row = self.editor.row_at(self.editor.caret_position()) as f64;
                let rows = self
                    .vertical
                    .page((row, page), lines, self.rows_span(), now);
                let cells = self.reveal_cell(columns, now);
                self.shift((cells, rows));
            }
        }
    }

    fn reveal(&mut self, VisibleSize { columns, page, .. }: VisibleSize, now: Instant) {
        let row = self.editor.row_at(self.editor.caret_position()) as f64;
        let rows = self
            .vertical
            .scroll_into_view((row, row + 1.0), page, self.editor.top(), now);
        let cells = self.reveal_cell(columns, now);
        self.shift((cells, rows));
    }

    fn reveal_cell(&mut self, columns: f64, now: Instant) -> f64 {
        let cell = caret_column(&self.editor);

        (self.horizontal).scroll_into_view((cell, cell + 1.0), columns, self.editor.left(), now)
    }

    /// Область сдвинута на `across` ячеек и `down` рядов при `columns` видимых; плавная прокрутка
    /// прервана.
    pub(super) fn scroll_by(&mut self, (across, down): (f64, f64), columns: f64, now: Instant) {
        let (cells, rows) = (self.cells_span(columns), self.rows_span());
        let mut shift = (0.0, 0.0);
        if across != 0.0 {
            shift.0 = self.horizontal.scroll_by(across, cells, now);
        }
        if down != 0.0 {
            shift.1 = self.vertical.scroll_by(down, rows, now);
        }
        self.shift(shift);
    }

    /// Ползунок полосы `bar` тянут на высоте `y` области.
    pub(super) fn drag_bar(&mut self, y: f64, bar: ScrollbarGeometry, now: Instant) {
        let rows = self.vertical.drag_bar(y, bar, self.editor.top(), now);
        self.shift((0.0, rows));
    }

    pub(super) fn release_bar(&mut self) {
        self.vertical.release_bar();
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё.
    pub(super) fn hover_bar(&mut self, hovered: bool, now: Instant) {
        self.vertical.hover_bar(hovered, now);
    }

    /// Колесо над текстом в области `place`; с Shift - вбок; пальцами - по той оси, по которой
    /// они сдвинулись дальше.
    pub(super) fn wheel(
        &mut self,
        (delta, phase): (MouseScrollDelta, TouchPhase),
        place: Rect,
        views: &ViewReader,
        now: Instant,
    ) {
        let grid = self.row_layout(place, now, views).grid;
        let columns = grid.columns(place.area().width);
        let delta = match delta {
            MouseScrollDelta::LineDelta(across, along)
                if views.are_modifiers_held(Gesture::Sideways.mods()) =>
            {
                MouseScrollDelta::LineDelta(across + along, 0.0)
            }
            delta => delta,
        };
        let cells = match delta {
            MouseScrollDelta::LineDelta(0.0, _) => None,
            MouseScrollDelta::LineDelta(across, _) => {
                Some(WheelInput::Notch(-f64::from(across) * WHEEL_LINES))
            }
            MouseScrollDelta::PixelDelta(by) => (phase != TouchPhase::Ended
                && by.x.abs() > by.y.abs())
            .then(|| WheelInput::Fingers(-by.x * TOUCHPAD_SPEED / f64::from(grid.cell))),
        };
        let rows = match delta {
            MouseScrollDelta::LineDelta(_, 0.0) => None,
            MouseScrollDelta::PixelDelta(_) if cells.is_some() => None,
            _ => Some(wheel_of(delta, phase, grid.line as f64)),
        };
        let (cells_span, rows_span) = (self.cells_span(columns), self.rows_span());
        let cells = cells.map_or(0.0, |it| self.horizontal.wheel(it, cells_span, now));
        let rows = rows.map_or(0.0, |it| self.vertical.wheel(it, rows_span, now));
        self.shift((cells, rows));
    }

    /// Видимость полосы прокрутки.
    pub(super) fn bar(&self, now: Instant) -> u32 {
        self.vertical.scrollbar_alpha(now)
    }

    /// Когда текст стоит: после последней плавной прокрутки.
    pub(super) fn scroll_end_time(&self) -> Option<Instant> {
        let glides = [self.vertical.animation(), self.horizontal.animation()];

        glides.into_iter().flatten().map(|glide| glide.end()).max()
    }

    /// Левая ячейка и верхний ряд, нарисованные в `now`.
    pub(super) fn drawn_origin(&self, now: Instant) -> (f64, f64) {
        let cell = self.horizontal.drawn(self.editor.left(), now);

        (cell, self.vertical.drawn(self.editor.top(), now))
    }

    /// Граница символов под точкой `at` области `place` в `now`.
    pub(super) fn caret_position_at(
        &self,
        at: Point,
        place: Rect,
        now: Instant,
        views: &ViewReader,
    ) -> TextPosition {
        self.row_layout(place, now, views)
            .caret_position_at(at, place)
    }

    /// Символ под точкой `at` области `place` в `now`.
    pub(super) fn char_at(
        &self,
        at: Point,
        place: Rect,
        now: Instant,
        views: &ViewReader,
    ) -> TextPosition {
        self.row_layout(place, now, views).char_at(at, place)
    }

    /// Символ под точкой `at` области `place` в `now`; за концом ряда - граница, как у курсора.
    pub(super) fn char_for_word(
        &self,
        at: Point,
        place: Rect,
        now: Instant,
        views: &ViewReader,
    ) -> TextPosition {
        self.row_layout(place, now, views).char_for_word(at, place)
    }

    /// Сколько текста видно в области `place`.
    pub(super) fn visible_size(&self, place: Rect, views: &ViewReader) -> VisibleSize {
        let corner = (self.editor.left(), self.editor.top());
        let sheet = RowLayout::new(&self.editor, corner, (views.style(), views.fonts()), 0);
        let columns = sheet.grid.columns(place.area().width);

        VisibleSize {
            columns,
            page: (place.area().height / sheet.grid.line).max(1) as f64,
            wrap: match self.wrapped(views) {
                // Ячейка справа остаётся курсору в конце ряда.
                true => (columns as usize - 1).max(1),
                false => 0,
            },
        }
    }

    /// Ряды, опубликованные видом `Viewport` текста `path`, если в `now` они те же, что
    /// раскладка в области `rect`: место того же размера, текст не сдвигается, вид - о нынешнем
    /// угле.
    pub(super) fn published_rows<'a>(
        &self,
        path: &PathBuf,
        rect: Rect,
        now: Instant,
        views: &ViewReader<'a>,
    ) -> Option<&'a [Row]> {
        let corner = (self.editor.left(), self.editor.top());
        let (_, place) = views.place(&text_area(path.clone()))?;
        let (area, drawn) = (place.rect.area(), rect.area());
        let view = views.read::<Viewport>(path)?;
        let same = (area.width, area.height) == (drawn.width, drawn.height)
            && self.drawn_origin(now) == corner
            && (view.left, view.top) == corner;

        same.then_some(&view.rows[..])
    }

    /// Текст, нарисованный в `now`.
    pub(super) fn row_layout<'a>(
        &'a self,
        place: Rect,
        now: Instant,
        views: &ViewReader<'a>,
    ) -> RowLayout<'a> {
        let width = place.area().width;

        RowLayout::new(
            &self.editor,
            self.drawn_origin(now),
            (views.style(), views.fonts()),
            width,
        )
    }
}

impl ComputeView<Text> for OpenText {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> TextView {
        let snapshot = self.editor.buffer().snapshot();

        TextView {
            opened: self.opened,
            loaded: self.loaded,
            state: self.editor.state(),
            temporary: self.temporary,
            dirty: self.unsaved(views.read::<PendingWrite>(path).copied()),
            disk: self.disk,
            language: views
                .read::<Languages>(&())
                .and_then(|languages| languages.language_of(path)),
            supported: self.editor.buffer().is_supported(),
            line_break: self.editor.buffer().line_break(),
            wraps: self.wraps,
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
        let corner = (self.editor.left(), self.editor.top());
        let sheet = RowLayout::new(
            &self.editor,
            corner,
            (views.style(), views.fonts()),
            area.width,
        );

        ViewportView {
            top: self.editor.top(),
            left: self.editor.left(),
            vertical_animation: self.vertical.animation(),
            horizontal_animation: self.horizontal.animation(),
            rows: sheet.rows(area.height),
            grid: sheet.grid,
            total: self.editor.rows(),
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
            indent: self.editor.indent_unit(),
        }
    }
}

impl ComputeView<TextViewState> for OpenText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> Option<FileViewState> {
        FileViewState::of(&self.editor)
    }
}

impl ComputeView<Journal> for OpenText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> JournalView {
        JournalView(self.journal.clone())
    }
}
