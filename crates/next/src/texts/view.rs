//! Опубликованное о тексте: снимок, видимое, курсор, журнал правок.

use std::path::PathBuf;

use pepe_core::{Cursor, Snapshot};

pub use super::journal::JournalView;
use crate::{
    config::view::Language,
    exec::{
        Key, One, Reader,
        view::{Glide, Point},
    },
    panes::text_area,
    world::DiskStamp,
};

#[derive(Clone, Debug)]
pub struct TextView {
    pub snapshot: Snapshot,
    /// Есть несохранённые правки.
    pub dirty: bool,
    /// Отметка файла, при которой содержимое и диск совпадали; `None` - файла не было.
    pub disk: Option<DiskStamp>,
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
        let rest = |it: &Self| (it.revision(), it.dirty, it.disk, it.language);

        rest(self) == rest(other) && self.snapshot.encoding() == other.snapshot.encoding()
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
    /// Верх в рядах; нарисован - с добавкой доезда.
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

/// Точка под местом `at` текста `path` и доезд текста в точках; `None` - места не видно.
pub fn beneath(
    path: &PathBuf,
    at: (usize, usize),
    seen: &mut Reader,
) -> Option<(Point, Option<Glide>)> {
    let (_, place) = seen.place(&text_area(path.clone()))?;
    let view = seen.see::<Viewport>(path)?;
    let (row, column) = view.find(at)?;
    let fonts = seen.fonts();
    let down = row as f64 + 1.0 - view.top.fract();
    let point = Point {
        x: place.rect.x + (column as f64 - view.left) * fonts.cell,
        y: place.rect.y + down * fonts.line,
    };
    let slide = |glide: Glide| Glide {
        shift: -glide.shift * fonts.line,
        ..glide
    };

    Some((point, view.glide.map(slide)))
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
