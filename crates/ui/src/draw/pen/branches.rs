//! Окошко веток под кнопкой ветки в заголовке: строка набора, группы веток, подвал.

use super::{FOOT, Mark, NOTHING, Pen, Row, Strip, Surface, visible_rows};
use crate::{
    draw::{Area, Elevation, Face, FieldSpot, Icon, Input, Rect, geom::size},
    keys::Act,
    text::{Text, t},
};

/// Окошко веток; места - от угла области под заголовком.
pub struct BranchesPlace {
    pub rect: Rect,
    pub list: Strip,
    wide: usize,
}

impl BranchesPlace {
    /// Под кнопкой ветки с левым краем `left` в области `area`, в списке `count` строк.
    pub fn new(pen: &Pen, area: Area, (left, count): (f32, usize)) -> Self {
        let scale = pen.look.scale;
        let (row, query, foot) = (scale.size(ROW), scale.size(QUERY), scale.size(FOOT));
        let inset = scale.size(INSET);
        let shown = branches_rows(scale.ui, area.height, count);
        let width = pen.ui(WIDTH).min(area.width as f32);
        let left = left.min(area.width as f32 - width).max(0.0);
        let rect = Rect {
            left,
            top: 0,
            width,
            height: query + 2 * inset + shown * row + foot,
        };

        BranchesPlace {
            rect,
            list: Strip {
                top: (query + inset) as i32,
                row,
                height: shown * row,
            },
            wide: area.width,
        }
    }

    /// Строка набора: без своей рамки.
    pub fn field(&self, pen: &Pen) -> FieldSpot {
        let rect = self.rect;
        let left = rect.left + pen.ui(40.0);

        FieldSpot {
            rect: Rect {
                height: pen.look.scale.size(QUERY),
                ..rect
            },
            text: (left, (rect.right() - pen.ui(14.0) - left).max(0.0)),
            face: Face::Mono,
            frame: None,
        }
    }

    /// Строки окошка, которые видно.
    pub fn rows(&self) -> usize {
        self.list.height / self.list.row.max(1)
    }

    /// Что под точкой; верх списка из `count` строк - `top`, `group` - строка-шапка группы.
    pub fn under(
        &self,
        pen: &Pen,
        (x, y): (f64, f64),
        (top, count): (f64, usize),
        group: impl Fn(usize) -> bool,
    ) -> Spot {
        if !self.rect.contains((x, y)) {
            return Spot::Outside;
        }
        if self.field(pen).rect.contains((x, y)) {
            return Spot::Field;
        }
        let inside = x >= f64::from(self.rect.left + pen.ui(INSET))
            && x < f64::from(self.rect.right() - pen.ui(INSET));
        match (self.list.under(y, top, count)).filter(|&row| inside && !group(row)) {
            Some(row) => Spot::Line(row),
            None => Spot::Float,
        }
    }

    /// Рисует окошко; `lit` - строка под указателем.
    pub fn paint(&self, pen: &mut Pen, view: &BranchesView, lit: Option<usize>) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let rect = self.rect;
        pen.float(rect, Elevation::High);
        pen.query_bar(self.field(pen), (Icon::Branch, t(Text::Branch)), view.input);
        let row = self.list.row;
        let sides = (rect.left + pen.ui(INSET), rect.right() - pen.ui(INSET));
        let pad = pen.ui(8.0);
        self.list.part(pen, self.wide, |pen| {
            if view.lines.is_empty() {
                pen.list_empty((sides, 0, row), NOTHING);
            }
            for (index, y) in visible_rows(view.top, row, self.list.height, view.lines.len()) {
                match view.lines[index] {
                    BranchLine::Group(title) => {
                        let top = scale.centered(Face::Label, y + pen.ui(2.0) as i32, row);
                        pen.write(Face::Label, title, (sides.0 + pad, top), theme.muted);
                    }
                    BranchLine::Branch(name, current, marks) => {
                        let line = Rect {
                            left: sides.0,
                            top: y,
                            width: sides.1 - sides.0,
                            height: row,
                        };
                        let mark = match index == view.picked {
                            true => Mark::Picked,
                            false => Mark::Plain,
                        };
                        let ink = pen.row(Row {
                            rect: line,
                            mark,
                            lit: lit == Some(index),
                            under: Surface::Raised,
                        });
                        let color = if current { theme.accent } else { ink.faint };
                        let x = pen.row_icon(Icon::Branch, (sides.0 + pad, y, row), color);
                        let note = if current { t(Text::Current) } else { "" };
                        let aside = (Face::Caption, note);
                        let right = pen.row_aside(aside, (sides.1 - pad, y, row), ink.faint);
                        let room = right - pen.ui(8.0) - x;
                        let name = pen.fonts.fit(Face::Body, name, room, scale);
                        let top = scale.centered(Face::Body, y, row);
                        pen.out.text(&name, (x, top), theme.text);
                        pen.underline(Face::Body, (name.text(), marks), (x, top));
                    }
                }
            }
        });
        let height = scale.size(FOOT);
        let foot = Rect {
            top: rect.top + (rect.height - height) as i32,
            height,
            ..rect
        };
        let keys = [
            (Act::ListAccept, t(Text::SwitchTo)),
            (Act::CommonCancel, t(Text::Close)),
        ];
        pen.list_foot(foot, &keys, view.counter);
    }
}

/// Что в окошке веток под точкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Outside,
    /// Поверхность окошка: шапка группы, подвал, поля.
    Float,
    Field,
    Line(usize),
}

/// Окошко при масштабе 1 (доска "Ветки"): ширина, строка набора, строка списка, шапка группы,
/// наибольшее число видимых строк, отступ списка от краёв.
pub(crate) const WIDTH: f32 = 420.0;
pub(crate) const QUERY: f32 = 40.0;
pub(crate) const ROW: f32 = 24.0;
const ROWS: usize = 16;
pub(crate) const INSET: f32 = 4.0;

/// Сколько строк из `count` видно в окошке веток на холсте высотой `height`.
pub fn branches_rows(scale: f32, height: usize, count: usize) -> usize {
    let (row, query, foot) = (size(ROW, scale), size(QUERY, scale), size(FOOT, scale));
    let room = height.saturating_sub(query + foot + 2 * size(INSET, scale) + 8);

    count.clamp(1, (room / row).clamp(1, ROWS))
}

/// Строка окошка веток.
pub enum BranchLine<'a> {
    /// Шапка группы.
    Group(&'a str),
    /// Ветка; `true` - текущая; совпавшие с набранным символы имени.
    Branch(&'a str, bool, &'a [usize]),
}

/// Окошко веток для отрисовки.
pub struct BranchesView<'a> {
    /// Левый край кнопки ветки: окошко встаёт под ней.
    pub left: f32,
    pub input: Input<'a>,
    pub lines: &'a [BranchLine<'a>],
    /// Верх списка в строках и выбранная строка.
    pub top: f64,
    pub picked: usize,
    /// Подпись подвала справа: сколько показано.
    pub counter: &'a str,
}
