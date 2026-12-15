//! Открытый текст: правки, прокрутка, место под точкой и его виды.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Buffer, Command, Cursor, Editor};

use super::view::{
    Caret, CaretView, Glide, Journal, JournalView, Row, Text, TextView, Viewport, ViewportView,
};
use crate::{
    config::view::Languages,
    exec::{
        Reader, View,
        input::{Act, Context},
        view::{Area, AreaKind, AreaView, EDITOR, Keys, Place, Point, Rect},
    },
    panes::text_area,
    world::Fonts,
};

pub(super) const ACTS: &[Act] = &[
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
];

pub struct Open {
    editor: Editor,
    glide: Option<Glide>,
    /// Содержимое менялось после открытия.
    edited: bool,
    journal: JournalView,
}

impl Open {
    pub(super) fn new(buffer: Buffer) -> Self {
        let journal = JournalView::new(buffer.revision());

        Open {
            editor: Editor::new(buffer),
            glide: None,
            edited: false,
            journal,
        }
    }

    pub(super) fn editor(&self) -> &Editor {
        &self.editor
    }

    pub(super) fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }

    pub(super) fn glide(&self) -> Option<Glide> {
        self.glide
    }

    pub(super) fn stop(&mut self) {
        self.glide = None;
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
        self.edited = true;
        match buffer.changes_since(before) {
            Some(changes) => self.journal.push(changes.copied(), after),
            None => self.journal = JournalView::new(after),
        }
    }

    /// Прокрутка ведёт курсор на экран из `page` рядов.
    pub(super) fn reveal(&mut self, page: f64) {
        self.glide = None;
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
        let from = self.top(now);
        self.editor.apply(Command::Scroll(rows));
        let to = self.editor.top();
        self.glide = (from != to).then_some(Glide {
            from,
            to,
            start: now,
        });
    }

    /// Верх, нарисованный в `now`.
    pub(super) fn top(&self, now: Instant) -> f64 {
        self.glide.map_or(self.editor.top(), |glide| glide.at(now))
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
        let row = self.top(now) + (at.y - place.y) / fonts.line;
        let row = self.row((row.max(0.0) as usize).min(self.editor.rows() - 1));
        let cell = ((at.x - place.x) / fonts.cell + self.editor.left()).max(0.0) as usize;

        Cursor {
            line: row.line,
            column: (row.start + cell).min(row.end),
        }
    }

    /// Строки, нарисованные в `now`.
    pub(super) fn paint(&self, place: Rect, now: Instant, fonts: &Fonts) -> Vec<(Rect, String)> {
        let top = self.top(now);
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
            dirty: self.editor.is_dirty(),
            edited: self.edited.then(|| snapshot.revision()),
            language: seen
                .see::<Languages>(&())
                .and_then(|languages| languages.of(path)),
            snapshot,
        }
    }
}

impl View<Viewport> for Open {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> ViewportView {
        let place = seen.see::<Place>(&(EDITOR.part, text_area(path.clone())));
        let height = place.map_or(0.0, |place| place.height);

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
        self.journal.clone()
    }
}

impl View<Area> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Editor,
                text: true,
            }),
            acts: ACTS,
            ..AreaView::plain(EDITOR, AreaKind::Pane)
        }
    }
}
