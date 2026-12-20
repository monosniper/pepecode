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

#[cfg(test)]
mod tests {
    use super::super::find::tests::target;
    use super::*;
    use crate::{
        draw::base::{Painter, Target},
        draw::{Display, Fonts, Look, USUAL},
    };

    pub(super) const SIZE: (usize, usize) = (900, 620);
    pub(super) const AREA: Area = Area {
        left: 0,
        top: 0,
        width: SIZE.0,
        height: SIZE.1,
    };

    pub(super) fn aim(spot: FinderSpot) -> Target {
        match spot {
            FinderSpot::Find(spot) => target(spot),
            FinderSpot::Line(row) => Target::Line(row),
            FinderSpot::Check(row) => Target::Check(row),
        }
    }

    /// Точки окошка: что под ними у `Painter` и у места.
    pub(super) fn hit_the_same(
        paint: impl Fn(&mut Painter, &mut crate::draw::base::Canvas),
        under: impl Fn(&Pen, (f64, f64)) -> Option<(FinderSpot, bool)>,
    ) {
        let (look, fonts) = (Look::clone(&USUAL), Fonts::new());
        let (mut painter, mut pixels) = (Painter::new(), vec![0; SIZE.0 * SIZE.1]);
        let canvas = &mut crate::draw::base::tests::whole(&mut pixels, SIZE.0);
        paint(&mut painter, canvas);
        let out = &mut Display::default();
        let pen = Pen {
            out,
            look: &look,
            fonts: &fonts,
        };
        let points = (0..SIZE.0)
            .step_by(3)
            .flat_map(|x| (0..SIZE.1).step_by(3).map(move |y| (x as f64, y as f64)));
        for at in points {
            let theirs = painter.hits().at(at);
            let theirs =
                theirs.filter(|hit| !matches!(hit.target, Target::Zone(_) | Target::Nothing));
            assert_eq!(
                under(&pen, at).map(|(spot, off)| (aim(spot), off)),
                theirs.map(|hit| (hit.target, hit.disabled)),
                "{at:?}"
            );
        }
    }
}
