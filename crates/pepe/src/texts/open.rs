//! Открытый текст: правки, прокрутка, место под точкой и его виды.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Buffer, Command, Cursor, Editor};
use pepe_lib::{
    editor::scroll::{TOUCHPAD_SPEED, WHEEL_LINES, WheelInput, wheel_of},
    keymap::Gesture,
    session::places::Placement,
    viewers::kind::ViewKind,
};
use pepe_ui::draw::base::cursor_column;
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Texts,
    grid::Sheet,
    journal::Chain,
    view::{
        Caret, CaretView, Journal, JournalView, Kept, Row, Text, TextView, Viewport, ViewportView,
    },
};
use crate::{
    config::view::{Languages, Wraps},
    disk::{msg::DiskMsg, view::Writing},
    exec::{
        Cx, Reader, Seen, View,
        input::{Context, K},
        view::{Area, AreaKind, AreaView, Keys, Point, Rect},
    },
    panes::view::text_area,
    preview::view::preview_area,
    viewers::view::view_area,
    widget::scroll::{Bar, Scroll, Span},
    world::DiskStamp,
};

/// Действия текста; первое - только при нескольких курсорах.
const ACTS: &[K] = &[
    K::CommonCancel,
    K::FileSave,
    K::CodeFixes,
    K::EditNewline,
    K::EditIndent,
    K::EditUnindent,
    K::EditBackspace,
    K::EditDelete,
    K::EditDeleteWordLeft,
    K::EditDeleteWordRight,
    K::EditDuplicate,
    K::EditUndo,
    K::EditRedo,
    K::EditSelectAll,
    K::EditCopy,
    K::EditCut,
    K::EditPaste,
    K::CaretLeft,
    K::CaretRight,
    K::CaretUp,
    K::CaretDown,
    K::CaretWordLeft,
    K::CaretWordRight,
    K::CaretLineStart,
    K::CaretLineEnd,
    K::CaretFileStart,
    K::CaretFileEnd,
    K::CaretPageUp,
    K::CaretPageDown,
    K::CaretLeftSelect,
    K::CaretRightSelect,
    K::CaretUpSelect,
    K::CaretDownSelect,
    K::CaretWordLeftSelect,
    K::CaretWordRightSelect,
    K::CaretLineStartSelect,
    K::CaretLineEndSelect,
    K::CaretFileStartSelect,
    K::CaretFileEndSelect,
    K::CaretPageUpSelect,
    K::CaretPageDownSelect,
    K::CaretSelectNext,
    K::CaretDropLast,
    K::CaretSelectEvery,
    K::CaretAddAbove,
    K::CaretAddBelow,
    K::CaretSingle,
];

pub(super) struct Open {
    editor: Editor,
    /// Прокрутка верха текста, в рядах.
    down: Scroll,
    /// Прокрутка вбок, в ячейках.
    across: Scroll,
    /// Как показать курсор, когда у текста появится место.
    unseen: Option<Follow>,
    /// Перенос строк, если его переключали у этого текста.
    pub(super) wraps: Option<bool>,
    disk: Option<DiskStamp>,
    journal: Chain,
    /// Первая ревизия: у прежних открытий файла все меньше.
    opened: u64,
    /// Ревизия, с которой идёт история правок.
    loaded: u64,
    /// Открыт только ради предпросмотра.
    pub(super) temporary: bool,
    pub(super) again: Option<Again>,
    /// Клавиши у предпросмотра справа, а не у самого текста.
    pub(super) aside: bool,
}

/// Видимых ячеек, целых рядов и ширина переноса (ноль - строки не переносятся).
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    pub(super) columns: f64,
    pub(super) page: f64,
    pub(super) wrap: usize,
}

/// Что делать с областью просмотра после команды.
#[derive(Clone, Copy, Debug)]
pub(super) enum Follow {
    /// Стоит.
    Stay,
    /// Курсор виден сразу.
    Reveal,
    /// Место перехода: ряд курсора в середине, без `center` - только виден с запасом.
    Land { center: bool },
    /// Начало выделенного - в трети области, колонки - с первой.
    Third,
    /// Проезжает столько рядов вместе с курсором.
    Page(f64),
}

/// Просьба записать ещё раз, пока файл пишется.
#[derive(Clone, Copy)]
pub(super) struct Again {
    /// Поверх чужого.
    pub(super) over: bool,
    /// Версия `Writing`, при которой просили: другая - другая запись.
    pub(super) during: u64,
}

impl Open {
    pub(super) fn new(buffer: Buffer, disk: Option<DiskStamp>, temporary: bool) -> Self {
        let opened = buffer.revision();

        Open {
            editor: Editor::new(buffer),
            down: Scroll::default(),
            across: Scroll::default(),
            unseen: None,
            wraps: None,
            disk,
            journal: Chain::new(opened),
            opened,
            loaded: opened,
            temporary,
            again: None,
            aside: false,
        }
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
    fn rows_span(&self) -> Span {
        Span {
            at: self.editor.top(),
            last: self.editor.rows() as f64 - 1.0,
        }
    }

    /// Ячейки: левый край и наибольший при `columns` видимых; переносимый текст вбок не ходит.
    fn cells_span(&self, columns: f64) -> Span {
        let longest = self.editor.buffer().longest_line() as f64;
        let wraps = self.editor.wrap_width() > 0;

        Span {
            at: self.editor.left(),
            last: if wraps { 0.0 } else { longest - columns },
        }
    }

    fn shift(&mut self, (cells, rows): (f64, f64)) {
        self.editor.apply(Command::Shift(cells));
        self.editor.apply(Command::Scroll(rows));
    }

    pub(super) fn moving(&self, now: Instant) -> bool {
        self.down.moving(now) || self.across.moving(now)
    }

    /// Когда рисовать дальше; `true` - до этого времени нужен каждый кадр.
    pub(super) fn due(&self, now: Instant) -> Option<(Instant, bool)> {
        let dues = [self.down.due(now), self.across.due(now)];
        let frames = |&(at, frames): &(Instant, bool)| (!frames, at);

        dues.into_iter().flatten().min_by_key(frames)
    }

    /// Нынешней ли истории правок принадлежит `revision`.
    pub(super) fn owns(&self, revision: u64) -> bool {
        revision >= self.loaded
    }

    /// Доезды прерваны на нарисованном в `now`.
    pub(super) fn stop(&mut self, now: Instant) {
        let cells = self.across.stop(self.editor.left(), now);
        let rows = self.down.stop(self.editor.top(), now);
        self.shift((cells, rows));
    }

    /// Текста не видно.
    pub(super) fn hide(&mut self, now: Instant) {
        let cells = self.across.hide(self.editor.left(), now);
        let rows = self.down.hide(self.editor.top(), now);
        self.shift((cells, rows));
    }

    /// Команда, которая доезда не прерывает: он продолжается с нарисованного.
    fn under_way(&mut self, command: Command, now: Instant) {
        let (shift, paused) = self.down.pause(self.editor.top(), now);
        self.shift((0.0, shift));
        self.apply(command);
        let rows = self.down.resume(paused, self.rows_span(), now);
        self.shift((0.0, rows));
    }

    /// Текст `text` дописан в конец: область, в которой был виден конец, идёт за ним; доезд не
    /// прерван.
    pub(super) fn append(&mut self, text: String, room: Option<Room>, now: Instant) {
        let (last, top) = (self.rows_span().last, self.editor.top());
        self.under_way(Command::Append(text), now);
        if let Some(Room { page, .. }) = room
            && last < top + page
        {
            let grown = self.rows_span().last;
            self.shift((0.0, (grown + 1.0 - page - top).max(0.0)));
        }
    }

    /// Место текста: перенос по ширине, отложенный показ курсора.
    pub(super) fn lay(&mut self, room: Room, now: Instant) {
        if self.editor.wrap_width() != room.wrap {
            self.under_way(Command::Wrap(room.wrap), now);
        }
        if let Some(follow) = self.unseen.take() {
            self.follow(follow, Some(room), now);
            self.hide(now);
        }
    }

    /// Нынешний текст - на диск.
    pub(super) fn write(&mut self, over: bool, cx: &mut Cx<Texts>) {
        let (state, snapshot) = (self.editor.state(), self.editor.snapshot());
        cx.to(DiskMsg::Write {
            snapshot,
            state,
            over,
        });
    }

    /// Содержимое, которое при отметке `disk` совпадало с файлом.
    pub(super) fn synced(&mut self, command: Command, disk: Option<DiskStamp>, now: Instant) {
        self.under_way(command, now);
        self.disk = disk;
    }

    /// Прочитанное с диска вместо текста: история правок - заново.
    pub(super) fn reload(&mut self, buffer: Buffer, disk: Option<DiskStamp>, now: Instant) {
        self.synced(Command::Reload(buffer), disk, now);
        self.loaded = self.editor.buffer().revision();
    }

    /// Переносятся ли строки: своё переключение важнее настройки.
    pub(super) fn wrapped(&self, seen: &Seen) -> bool {
        let usual = || seen.see::<Wraps>(&()).is_some_and(|wraps| *wraps);

        self.wraps.unwrap_or_else(usual)
    }

    /// Несколько ли курсоров.
    pub(super) fn many(&self) -> bool {
        self.editor.carets().nth(1).is_some()
    }

    /// Команда тексту; правка - в журнал.
    /// Курсоры, прокрутка и свёртки - как в месте `placement`.
    pub(super) fn put(&mut self, placement: &Placement) {
        placement.put(&mut self.editor);
    }

    /// Весь текст - другой, курсор - в начало; не текст не трогается.
    pub(super) fn replace(&mut self, text: &str) {
        if !self.editor.buffer().is_supported() {
            return;
        }
        self.apply(Command::SelectAll);
        self.apply(Command::Insert(text.into()));
        let cursor = Cursor { line: 0, column: 0 };
        let select = false;
        self.apply(Command::Place { cursor, select });
    }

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
            None => self.journal = Chain::new(after),
        }
    }

    /// Область ведётся за курсором: места нет - покажется с ним.
    pub(super) fn follow(&mut self, follow: Follow, room: Option<Room>, now: Instant) {
        match (follow, room) {
            (Follow::Stay, _) => {}
            (Follow::Reveal | Follow::Land { .. } | Follow::Third, None) => {
                self.unseen = Some(follow)
            }
            (Follow::Page(_), None) => {}
            (Follow::Reveal, Some(room)) => self.reveal(room, now),
            (Follow::Land { center }, Some(Room { columns, page, .. })) => {
                let row = self.editor.row_at(self.editor.cursor());
                let rows = (self.down).land((row, center), page, self.rows_span(), now);
                let cells = self.reveal_cell(columns, now);
                self.shift((cells, rows));
            }
            (Follow::Third, Some(Room { page, .. })) => {
                let caret = self.editor.cursor();
                let start = self.editor.selection().map_or(caret, |(start, _)| start);
                let row = self.editor.row_at(start) as f64 - (page / 3.0).floor();
                self.shift((-self.editor.left(), row - self.editor.top()));
            }
            (Follow::Page(lines), Some(Room { columns, page, .. })) => {
                let row = self.editor.row_at(self.editor.cursor()) as f64;
                let rows = self.down.page((row, page), lines, self.rows_span(), now);
                let cells = self.reveal_cell(columns, now);
                self.shift((cells, rows));
            }
        }
    }

    fn reveal(&mut self, Room { columns, page, .. }: Room, now: Instant) {
        let row = self.editor.row_at(self.editor.cursor()) as f64;
        let rows = self
            .down
            .show((row, row + 1.0), page, self.editor.top(), now);
        let cells = self.reveal_cell(columns, now);
        self.shift((cells, rows));
    }

    fn reveal_cell(&mut self, columns: f64, now: Instant) -> f64 {
        let cell = cursor_column(&self.editor);

        (self.across).show((cell, cell + 1.0), columns, self.editor.left(), now)
    }

    /// Область сдвинута на `across` ячеек и `down` рядов при `columns` видимых; доезды прерваны.
    pub(super) fn nudge(&mut self, (across, down): (f64, f64), columns: f64, now: Instant) {
        let (cells, rows) = (self.cells_span(columns), self.rows_span());
        let mut shift = (0.0, 0.0);
        if across != 0.0 {
            shift.0 = self.across.nudge(across, cells, now);
        }
        if down != 0.0 {
            shift.1 = self.down.nudge(down, rows, now);
        }
        self.shift(shift);
    }

    /// Ползунок полосы `bar` ведут на высоте `y` области.
    pub(super) fn drag_bar(&mut self, y: f64, bar: Bar, now: Instant) {
        let rows = self.down.drag_bar(y, bar, self.editor.top(), now);
        self.shift((0.0, rows));
    }

    pub(super) fn release_bar(&mut self) {
        self.down.release_bar();
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё.
    pub(super) fn hover_bar(&mut self, hovered: bool, now: Instant) {
        self.down.hover_bar(hovered, now);
    }

    /// Колесо над текстом в области `place`; с Shift - вбок; пальцы ведут по той оси, по которой
    /// сдвинулись дальше.
    pub(super) fn wheel(
        &mut self,
        (delta, phase): (MouseScrollDelta, TouchPhase),
        place: Rect,
        seen: &Seen,
        now: Instant,
    ) {
        let grid = self.sheet(place, now, seen).grid;
        let columns = grid.columns(place.area().width);
        let delta = match delta {
            MouseScrollDelta::LineDelta(across, along) if seen.held(Gesture::Sideways.mods()) => {
                MouseScrollDelta::LineDelta(across + along, 0.0)
            }
            delta => delta,
        };
        let cells = match delta {
            MouseScrollDelta::LineDelta(0.0, _) => None,
            MouseScrollDelta::LineDelta(across, _) => {
                Some(WheelInput::Push(-f64::from(across) * WHEEL_LINES))
            }
            MouseScrollDelta::PixelDelta(by) => (phase != TouchPhase::Ended
                && by.x.abs() > by.y.abs())
            .then(|| WheelInput::Drag(-by.x * TOUCHPAD_SPEED / f64::from(grid.cell))),
        };
        let rows = match delta {
            MouseScrollDelta::LineDelta(_, 0.0) => None,
            MouseScrollDelta::PixelDelta(_) if cells.is_some() => None,
            _ => Some(wheel_of(delta, phase, grid.line as f64)),
        };
        let (cells_span, rows_span) = (self.cells_span(columns), self.rows_span());
        let cells = cells.map_or(0.0, |it| self.across.wheel(it, cells_span, now));
        let rows = rows.map_or(0.0, |it| self.down.wheel(it, rows_span, now));
        self.shift((cells, rows));
    }

    /// Видимость полосы прокрутки.
    pub(super) fn bar(&self, now: Instant) -> u32 {
        self.down.bar(now)
    }

    /// Когда текст стоит: после последнего доезда.
    pub(super) fn rests(&self) -> Option<Instant> {
        let glides = [self.down.glide(), self.across.glide()];

        glides.into_iter().flatten().map(|glide| glide.end()).max()
    }

    /// Левая ячейка и верхний ряд, нарисованные в `now`.
    pub(super) fn corner(&self, now: Instant) -> (f64, f64) {
        let cell = self.across.drawn(self.editor.left(), now);

        (cell, self.down.drawn(self.editor.top(), now))
    }

    /// Граница символов под точкой `at` области `place` в `now`.
    pub(super) fn locate(&self, at: Point, place: Rect, now: Instant, seen: &Seen) -> Cursor {
        self.sheet(place, now, seen).boundary(at, place)
    }

    /// Символ под точкой `at` области `place` в `now`.
    pub(super) fn sign(&self, at: Point, place: Rect, now: Instant, seen: &Seen) -> Cursor {
        self.sheet(place, now, seen).sign(at, place)
    }

    /// Символ под точкой `at` области `place` в `now`; за концом ряда - граница, как у курсора.
    pub(super) fn letter(&self, at: Point, place: Rect, now: Instant, seen: &Seen) -> Cursor {
        self.sheet(place, now, seen).letter(at, place)
    }

    /// Сколько текста видно в области `place`.
    pub(super) fn room(&self, place: Rect, seen: &Seen) -> Room {
        let corner = (self.editor.left(), self.editor.top());
        let sheet = Sheet::new(&self.editor, corner, (seen.look(), seen.fonts()), 0);
        let columns = sheet.grid.columns(place.area().width);

        Room {
            columns,
            page: (place.area().height / sheet.grid.line).max(1) as f64,
            wrap: match self.wrapped(seen) {
                // Ячейка справа остаётся курсору в конце ряда.
                true => (columns as usize - 1).max(1),
                false => 0,
            },
        }
    }

    /// Ряды, опубликованные видом `Viewport` текста `path`, если в `now` они те же, что
    /// раскладка в области `rect`: место того же размера, текст не едет, вид - о нынешнем угле.
    pub(super) fn laid<'a>(
        &self,
        path: &PathBuf,
        rect: Rect,
        now: Instant,
        seen: &Seen<'a>,
    ) -> Option<&'a [Row]> {
        let corner = (self.editor.left(), self.editor.top());
        let (_, place) = seen.place(&text_area(path.clone()))?;
        let (area, drawn) = (place.rect.area(), rect.area());
        let view = seen.see::<Viewport>(path)?;
        let same = (area.width, area.height) == (drawn.width, drawn.height)
            && self.corner(now) == corner
            && (view.left, view.top) == corner;

        same.then_some(&view.rows[..])
    }

    /// Текст, нарисованный в `now`.
    pub(super) fn sheet<'a>(&'a self, place: Rect, now: Instant, seen: &Seen<'a>) -> Sheet<'a> {
        let width = place.area().width;

        Sheet::new(
            &self.editor,
            self.corner(now),
            (seen.look(), seen.fonts()),
            width,
        )
    }
}

impl View<Text> for Open {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> TextView {
        let snapshot = self.editor.buffer().snapshot();

        TextView {
            opened: self.opened,
            loaded: self.loaded,
            state: self.editor.state(),
            temporary: self.temporary,
            dirty: self.unsaved(seen.see::<Writing>(path).copied()),
            disk: self.disk,
            language: seen
                .see::<Languages>(&())
                .and_then(|languages| languages.of(path)),
            supported: self.editor.buffer().is_supported(),
            line_break: self.editor.buffer().line_break(),
            wraps: self.wraps,
            snapshot,
        }
    }
}

impl View<Viewport> for Open {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> ViewportView {
        let place = seen.place(&text_area(path.clone()));
        let area = place
            .map_or(Rect::default(), |(_, place)| place.rect)
            .area();
        let corner = (self.editor.left(), self.editor.top());
        let sheet = Sheet::new(
            &self.editor,
            corner,
            (seen.look(), seen.fonts()),
            area.width,
        );

        ViewportView {
            top: self.editor.top(),
            left: self.editor.left(),
            glide: self.down.glide(),
            across: self.across.glide(),
            rows: sheet.rows(area.height),
            grid: sheet.grid,
            total: self.editor.rows(),
        }
    }
}

impl View<Caret> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> CaretView {
        CaretView {
            cursor: self.editor.cursor(),
            selection: self.editor.selection(),
            carets: self.editor.carets().collect(),
            cell: self.editor.cell_column(self.editor.cursor()),
            selected: self.editor.selected_len(),
            indent: self.editor.indent_unit(),
        }
    }
}

impl View<Kept> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> Option<Placement> {
        Placement::of(&self.editor)
    }
}

impl View<Journal> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> JournalView {
        JournalView(self.journal.clone())
    }
}

impl View<Area> for Open {
    fn view(&self, path: &PathBuf, _: &mut Reader) -> AreaView {
        let active = match ViewKind::of(path).edits_text() {
            false => Some(view_area(path.clone())),
            true => self.aside.then(|| preview_area(path.clone())),
        };
        AreaView {
            active,
            keys: Some(Keys {
                context: Context::Editor,
                text: true,
                passing: false,
            }),
            acts: if self.many() { ACTS } else { &ACTS[1..] },
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}
