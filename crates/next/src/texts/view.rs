//! Опубликованное о тексте: снимок, видимое, курсор, журнал правок.

use std::path::PathBuf;

use pepe_core::{Change, Cursor, Snapshot};

use super::journal::Chain;
use crate::{
    config::view::Language,
    exec::{
        Key, One, Reader,
        view::{Point, Slide},
    },
    panes::view::text_area,
    widget::scroll::Glide,
    world::DiskStamp,
};

#[derive(Clone, Debug)]
pub struct TextView {
    pub snapshot: Snapshot,
    /// Номер открытия: первая ревизия. Не меняется до закрытия, как бы файл ни звался.
    pub opened: u64,
    /// Первая ревизия истории правок: перечитанный с диска начинает её заново.
    pub loaded: u64,
    /// Состояние текста в его истории правок.
    pub state: u64,
    /// Открыт только ради предпросмотра.
    pub temporary: bool,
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
        let content = |it: &Self| (it.revision(), it.state, it.snapshot.encoding());
        let rest = |it: &Self| {
            (
                it.opened,
                it.loaded,
                it.dirty,
                it.temporary,
                it.disk,
                it.language,
            )
        };

        content(self) == content(other) && rest(self) == rest(other)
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
    /// То же у `left`, в ячейках.
    pub across: Option<Glide>,
    /// Видимые ряды с `top`; у скрытого текста - пусто.
    pub rows: Vec<Row>,
}

impl ViewportView {
    /// Номер видимого ряда и колонка в нём у места текста.
    pub fn find(&self, (line, column): (usize, usize)) -> Option<(usize, usize)> {
        let has = |row: &Row| row.line == line && (row.start..=row.end).contains(&column);
        // На стыке рядов место - в начале следующего.
        let at = self.rows.iter().rposition(has)?;

        Some((at, column - self.rows[at].start))
    }
}

/// Точка под местом `at` текста `path` и доезд текста; `None` - места не видно.
pub fn beneath(path: &PathBuf, at: (usize, usize), seen: &mut Reader) -> Option<(Point, Slide)> {
    let (_, place) = seen.place(&text_area(path.clone()))?;
    let view = seen.see::<Viewport>(path)?;
    let (row, column) = view.find(at)?;
    let look = seen.look();
    let (cell, line) = (f64::from(seen.fonts().cell(look.scale)), look.line() as f64);
    let down = row as f64 + 1.0 - view.top.fract();
    let point = Point {
        x: place.rect.x + (column as f64 - view.left) * cell,
        y: place.rect.y + down * line,
    };
    let slide = Slide {
        across: view.across.map(|glide| glide.against(cell)),
        down: view.glide.map(|glide| glide.against(line)),
    };

    Some((point, slide))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaretView {
    pub cursor: Cursor,
    pub selection: Option<(Cursor, Cursor)>,
}

/// Последние правки текста.
#[derive(Clone, Debug, PartialEq)]
pub struct JournalView(pub(super) Chain);

impl JournalView {
    /// Правки от текста `revision` до нынешнего; `None` - журнал эту ревизию не помнит.
    pub fn since(&self, revision: u64) -> Option<Vec<Change>> {
        self.0.since(revision)
    }

    #[cfg(test)]
    pub fn remembered(&self) -> usize {
        self.0.remembered()
    }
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
