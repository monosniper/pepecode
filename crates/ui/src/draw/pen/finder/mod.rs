//! Окошки поиска посреди редактора: файл по имени (`files`) и поиск по проекту (`grep`). Места
//! частей, что под точкой, рисование; предпросмотр рисует владелец текста.

mod files;
mod grep;

pub use files::FilesPlace;
pub use grep::GrepPlace;

use super::{FindSpot, Mark, Pen, visible_rows};
use crate::{
    draw::Area,
    draw::base::Rect,
    keys::Act,
    text::{Text, t},
};

/// Нажимаемое в окошке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderSpot {
    /// Поля, переключатели и кнопки - те же, что у поиска в файле.
    Find(FindSpot),
    /// Строка списка.
    Line(usize),
    /// Флажок замены у строки файла.
    Check(usize),
}

/// Клавиши подвала обоих окошек.
const KEYS: [(Act, Text); 2] = [
    (Act::ListAccept, Text::Open),
    (Act::ListOpenAside, Text::InOtherPane),
];

fn foot(pen: &mut Pen, rect: Rect, aside: &str) {
    pen.list_foot(rect, &KEYS.map(|(act, label)| (act, t(label))), aside);
}

/// Полоса списка: верх, высота строки, высота полосы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub top: i32,
    pub row: usize,
    pub height: usize,
}

impl Strip {
    /// Строка списка из `count` с верхом `top` под высотой `y`.
    pub(super) fn under(&self, y: f64, top: f64, count: usize) -> Option<usize> {
        let y = y - f64::from(self.top);
        let mut rows = visible_rows(top, self.row, self.height, count);
        let hit = |at: i32| (f64::from(at)..f64::from(at) + self.row as f64).contains(&y);

        rows.find(|&(_, at)| (0.0..self.height as f64).contains(&y) && hit(at))
            .map(|(index, _)| index)
    }

    /// Строки рисуются внутри полосы во всю ширину области `wide`.
    pub(super) fn part(&self, pen: &mut Pen, wide: usize, draw: impl FnOnce(&mut Pen)) {
        let area = Area {
            left: 0,
            top: self.top.max(0) as usize,
            width: wide,
            height: self.height,
        };
        pen.part(area, draw);
    }
}

fn mark(picked: bool) -> Mark {
    match picked {
        true => Mark::Picked,
        false => Mark::Plain,
    }
}
