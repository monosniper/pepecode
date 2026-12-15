//! Опубликованное о тексте: снимок, видимое, курсор, журнал правок.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use pepe_core::{Cursor, Snapshot};

pub use super::journal::JournalView;
use crate::{
    config::view::Language,
    exec::{Key, One},
};

#[derive(Clone, Debug)]
pub struct TextView {
    pub snapshot: Snapshot,
    /// Есть несохранённые правки.
    pub dirty: bool,
    /// Ревизия, если содержимое менялось после открытия; `None` - содержимое то, что прочитано
    /// с диска при открытии.
    pub edited: Option<u64>,
    pub language: Option<Language>,
}

impl TextView {
    pub fn revision(&self) -> u64 {
        self.snapshot.revision()
    }
}

/// Содержимое сравнивается по ревизии.
impl PartialEq for TextView {
    fn eq(&self, other: &Self) -> bool {
        let rest = |it: &Self| (it.revision(), it.dirty, it.edited, it.language);

        rest(self) == rest(other) && self.snapshot.encoding() == other.snapshot.encoding()
    }
}

/// Доезд прокрутки: функция времени.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    pub from: f64,
    pub to: f64,
    pub start: Instant,
}

impl Glide {
    const SPAN: Duration = Duration::from_millis(160);

    pub fn end(&self) -> Instant {
        self.start + Self::SPAN
    }

    pub fn at(&self, now: Instant) -> f64 {
        let part = now.saturating_duration_since(self.start).as_secs_f64();
        let left = 1.0 - (part / Self::SPAN.as_secs_f64()).min(1.0);

        self.to + (self.from - self.to) * left * left
    }
}

/// Ряд экрана: строка и символы от начала до конца.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewportView {
    /// Верх в рядах, конечный.
    pub top: f64,
    pub left: f64,
    pub glide: Option<Glide>,
    /// Видимые ряды с `top`; у скрытого текста - пусто.
    pub rows: Vec<Row>,
}

impl ViewportView {
    /// Номер видимого ряда и колонка в нём у места текста.
    pub fn find(&self, (line, column): (usize, usize)) -> Option<(usize, usize)> {
        let has = |row: &Row| row.line == line && (row.start..=row.end).contains(&column);
        let at = self.rows.iter().position(has)?;

        Some((at, column - self.rows[at].start))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaretView {
    pub cursor: Cursor,
    pub selection: Option<(Cursor, Cursor)>,
}

pub struct Text;
pub struct Viewport;
pub struct Caret;
pub struct Journal;

impl Key for Text {
    type Pub = One<super::Texts>;
    type Id = PathBuf;
    type Value = TextView;
}

impl Key for Viewport {
    type Pub = One<super::Texts>;
    type Id = PathBuf;
    type Value = ViewportView;
}

impl Key for Caret {
    type Pub = One<super::Texts>;
    type Id = PathBuf;
    type Value = CaretView;
}

impl Key for Journal {
    type Pub = One<super::Texts>;
    type Id = PathBuf;
    type Value = JournalView;
}
