//! Открытый текст: правки, прокрутка, место под точкой и его виды.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Buffer, Command, Cursor, Editor};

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
        view::{Area, AreaKind, AreaView, Glide, Keys, Point, Rect},
    },
    panes::view::text_area,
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
    /// Добавка к верху текста, в рядах; начинается в пределах текста.
    glide: Option<Glide>,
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
            glide: None,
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

    pub(super) fn glide(&self) -> Option<Glide> {
        self.glide
    }

    /// Нынешней ли истории правок принадлежит `revision`.
    pub(super) fn owns(&self, revision: u64) -> bool {
        revision >= self.loaded
    }

    /// Доезд прерван на нарисованном в `now`.
    pub(super) fn stop(&mut self, now: Instant) {
        if let Some(glide) = self.glide.take() {
            self.editor.apply(Command::Scroll(glide.left(now)));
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
    pub(super) fn synced(&mut self, command: Command, disk: Option<DiskStamp>) {
        self.apply(command);
        self.disk = disk;
    }

    /// Прочитанное с диска вместо текста: история правок - заново.
    pub(super) fn reload(&mut self, buffer: Buffer, disk: Option<DiskStamp>) {
        self.synced(Command::Reload(buffer), disk);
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
        let (top, last) = (self.editor.top(), self.editor.rows() as f64 - 1.0);
        if let Some(glide) = &mut self.glide {
            glide.shift = (top + glide.shift).clamp(0.0, last) - top;
        }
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

    /// Прокрутка ведёт курсор на экран из `page` рядов.
    pub(super) fn reveal(&mut self, page: f64) {
        let row = self.editor.row_at(self.editor.cursor()) as f64;
        let top = self.editor.top();
        let shift = if row < top {
            row - top
        } else {
            (row + 1.0 - page - top).max(0.0)
        };
        if shift != 0.0 {
            self.editor.apply(Command::Scroll(shift));
        }
    }

    /// Доезд на `rows` рядов от места, нарисованного в `now`.
    pub(super) fn scroll(&mut self, rows: f64, now: Instant) {
        let drawn = self.drawn(now);
        self.editor.apply(Command::Scroll(rows));
        let shift = drawn - self.editor.top();
        self.glide = (shift != 0.0).then_some(Glide { shift, start: now });
    }

    /// Верх, нарисованный в `now`.
    pub(super) fn drawn(&self, now: Instant) -> f64 {
        self.editor.top() + self.glide.map_or(0.0, |glide| glide.left(now))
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
        let row = self.drawn(now) + (at.y - place.y) / fonts.line;
        let row = self.row((row.max(0.0) as usize).min(self.editor.rows() - 1));
        let cell = ((at.x - place.x) / fonts.cell + self.editor.left()).max(0.0) as usize;

        Cursor {
            line: row.line,
            column: (row.start + cell).min(row.end),
        }
    }

    /// Строки, нарисованные в `now`.
    pub(super) fn paint(&self, place: Rect, now: Instant, fonts: &Fonts) -> Vec<(Rect, String)> {
        let top = self.drawn(now);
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
            glide: self.glide,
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
