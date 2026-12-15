//! Открытый текст: правки, прокрутка, место под точкой и его виды.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Buffer, Command, Cursor, Editor};
use pepe_lib::editor::scroll::{TOUCHPAD_SPEED, WHEEL_LINES, WheelInput, wheel_of};
use pepe_ui::paint::cursor_column;
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Texts,
    journal::Chain,
    view::{Caret, CaretView, Journal, JournalView, Row, Text, TextView, Viewport, ViewportView},
};
use crate::{
    config::view::Languages,
    disk::msg::DiskMsg,
    exec::{
        Cx, Reader, View,
        input::{Act, Context},
        view::{Area, AreaKind, AreaView, Keys, Point, Rect},
    },
    panes::view::text_area,
    widget::scroll::{Scroll, Span},
    world::{DiskStamp, Fonts},
};

/// Действия текста; первое - только при нескольких курсорах.
const ACTS: &[Act] = &[
    Act::Cancel,
    Act::Enter,
    Act::Left,
    Act::Right,
    Act::Up,
    Act::Down,
    Act::PageDown,
    Act::Backspace,
    Act::Undo,
    Act::Redo,
    Act::Save,
    Act::SelectNext,
    Act::Fixes,
];

pub(super) struct Open {
    editor: Editor,
    /// Прокрутка верха текста, в рядах.
    down: Scroll,
    /// Прокрутка вбок, в ячейках.
    across: Scroll,
    /// Показать курсор, когда у текста появится место.
    unseen: bool,
    disk: Option<DiskStamp>,
    journal: Chain,
    /// Первая ревизия: у прежних открытий файла все меньше.
    opened: u64,
    /// Ревизия, с которой идёт история правок.
    loaded: u64,
    /// Открыт только ради предпросмотра.
    pub(super) temporary: bool,
    pub(super) again: Option<Again>,
}

/// Что делать с областью просмотра после команды.
#[derive(Clone, Copy, Debug)]
pub(super) enum Follow {
    /// Стоит.
    Stay,
    /// Курсор виден сразу.
    Reveal,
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
            unseen: false,
            disk,
            journal: Chain::new(opened),
            opened,
            loaded: opened,
            temporary,
            again: None,
        }
    }

    pub(super) fn editor(&self) -> &Editor {
        &self.editor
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

    /// Место текста: перенос по ширине, отложенный показ курсора.
    pub(super) fn lay(&mut self, (columns, page): (f64, f64), now: Instant) {
        let width = columns.floor() as usize;
        if self.editor.wrap_width() != width {
            self.under_way(Command::Wrap(width), now);
        }
        if std::mem::take(&mut self.unseen) {
            self.reveal((columns, page), now);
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

    /// Несколько ли курсоров.
    fn many(&self) -> bool {
        self.editor.carets().nth(1).is_some()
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
            None => self.journal = Chain::new(after),
        }
    }

    /// Область ведётся за курсором: `size` - видимых ячеек и рядов; места нет - покажется с ним.
    pub(super) fn follow(&mut self, follow: Follow, size: Option<(f64, f64)>, now: Instant) {
        match (follow, size) {
            (Follow::Stay, _) => {}
            (Follow::Reveal, None) => self.unseen = true,
            (Follow::Page(_), None) => {}
            (Follow::Reveal, Some(size)) => self.reveal(size, now),
            (Follow::Page(lines), Some((columns, page))) => {
                let row = self.editor.row_at(self.editor.cursor()) as f64;
                let rows = self.down.page((row, page), lines, self.rows_span(), now);
                let cells = self.reveal_cell(columns, now);
                self.shift((cells, rows));
            }
        }
    }

    fn reveal(&mut self, (columns, page): (f64, f64), now: Instant) {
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

    /// Колесо над текстом из `columns` видимых ячеек; пальцы ведут по той оси, по которой
    /// сдвинулись дальше.
    pub(super) fn wheel(
        &mut self,
        (delta, phase): (MouseScrollDelta, TouchPhase),
        columns: f64,
        fonts: &Fonts,
        now: Instant,
    ) {
        let cells = match delta {
            MouseScrollDelta::LineDelta(0.0, _) => None,
            MouseScrollDelta::LineDelta(across, _) => {
                Some(WheelInput::Push(-f64::from(across) * WHEEL_LINES))
            }
            MouseScrollDelta::PixelDelta(by) => (phase != TouchPhase::Ended
                && by.x.abs() > by.y.abs())
            .then(|| WheelInput::Drag(-by.x * TOUCHPAD_SPEED / fonts.cell)),
        };
        let rows = match delta {
            MouseScrollDelta::LineDelta(_, 0.0) => None,
            MouseScrollDelta::PixelDelta(_) if cells.is_some() => None,
            _ => Some(wheel_of(delta, phase, fonts.line)),
        };
        let (cells_span, rows_span) = (self.cells_span(columns), self.rows_span());
        let cells = cells.map_or(0.0, |it| self.across.wheel(it, cells_span, now));
        let rows = rows.map_or(0.0, |it| self.down.wheel(it, rows_span, now));
        self.shift((cells, rows));
    }

    /// Левая ячейка и верхний ряд, нарисованные в `now`.
    fn corner(&self, now: Instant) -> (f64, f64) {
        let cell = self.across.drawn(self.editor.left(), now);

        (cell, self.down.drawn(self.editor.top(), now))
    }

    /// Ряд экрана `row`.
    fn row(&self, row: usize) -> Row {
        let line = self.editor.line_at(row);
        let breaks = self.editor.breaks(line);
        let piece = (row - self.editor.row_of(line)).min(breaks.len());
        let start = piece.checked_sub(1).map_or(0, |at| breaks[at]);
        let end = breaks.get(piece).copied();

        Row {
            line,
            start,
            end: end.unwrap_or_else(|| self.editor.buffer().line_len(line)),
        }
    }

    /// Ряды области высотой `height` с рядом `top` вверху.
    fn rows(&self, top: f64, height: f64, fonts: &Fonts) -> impl Iterator<Item = Row> {
        let first = top.floor() as usize;
        let last = (top + height / fonts.line).ceil() as usize;

        (first..last.min(self.editor.rows())).map(|row| self.row(row))
    }

    /// Место текста под точкой `at` области `place` в `now`.
    pub(super) fn locate(&self, at: Point, place: Rect, now: Instant, fonts: &Fonts) -> Cursor {
        let (left, top) = self.corner(now);
        let row = top + (at.y - place.y) / fonts.line;
        let row = self.row((row.max(0.0) as usize).min(self.editor.rows() - 1));
        let cell = ((at.x - place.x) / fonts.cell + left).max(0.0) as usize;

        Cursor {
            line: row.line,
            column: (row.start + cell).min(row.end),
        }
    }

    /// Строки, нарисованные в `now`.
    pub(super) fn paint(&self, place: Rect, now: Instant, fonts: &Fonts) -> Vec<(Rect, String)> {
        let (_, top) = self.corner(now);
        let rows = self.rows(top, place.height, fonts).enumerate();
        let draw = |(at, row): (usize, Row)| {
            let y = place.y + (at as f64 - top.fract()) * fonts.line;
            let text = self.editor.buffer().line(row.line, row.start..row.end);

            (
                Rect::new(place.x, y, place.width, fonts.line),
                text.into_owned(),
            )
        };

        rows.map(draw).collect()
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
            dirty: self.editor.is_dirty(),
            disk: self.disk,
            language: seen
                .see::<Languages>(&())
                .and_then(|languages| languages.of(path)),
            snapshot,
        }
    }
}

impl View<Viewport> for Open {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> ViewportView {
        let place = seen.place(&text_area(path.clone()));
        let height = place.map_or(0.0, |(_, place)| place.rect.height);

        ViewportView {
            top: self.editor.top(),
            left: self.editor.left(),
            glide: self.down.glide(),
            across: self.across.glide(),
            rows: self.rows(self.editor.top(), height, seen.fonts()).collect(),
        }
    }
}

impl View<Caret> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> CaretView {
        CaretView {
            cursor: self.editor.cursor(),
            selection: self.editor.selection(),
        }
    }
}

impl View<Journal> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> JournalView {
        JournalView(self.journal.clone())
    }
}

impl View<Area> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Editor,
                text: true,
            }),
            acts: if self.many() { ACTS } else { &ACTS[1..] },
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}
