//! Окошко веток под кнопкой ветки в заголовке: строка набора, группы веток, подвал.

use super::{FOOT, ListArea, NOTHING, Pen, RowBackground, RowState, Surface, visible_rows};
use crate::{
    draw::{Area, Elevation, Face, FieldLayout, Icon, InputView, Rect, geom::scaled},
    keys::KeyAction,
    text::{UiText, t},
};

/// Окошко веток; места - от угла области под заголовком.
pub struct BranchesLayout {
    pub rect: Rect,
    pub list: ListArea,
    wide: usize,
}

impl BranchesLayout {
    /// Под кнопкой ветки с левым краем `left` в области `area`, в списке `count` строк.
    pub fn new(pen: &Pen, area: Area, (left, count): (f32, usize)) -> Self {
        let scale = pen.look.scale;
        let (row, query, foot) = (scale.size(ROW), scale.size(QUERY), scale.size(FOOT));
        let inset = scale.size(INSET);
        let shown = branches_rows(scale.ui, area.height, count);
        let width = pen.scaled(WIDTH).min(area.width as f32);
        let left = left.min(area.width as f32 - width).max(0.0);
        let rect = Rect {
            left,
            top: 0,
            width,
            height: query + 2 * inset + shown * row + foot,
        };

        BranchesLayout {
            rect,
            list: ListArea {
                top: (query + inset) as i32,
                row,
                height: shown * row,
            },
            wide: area.width,
        }
    }

    /// Строка набора: без своей рамки.
    pub fn field(&self, pen: &Pen) -> FieldLayout {
        let rect = self.rect;
        let left = rect.left + pen.scaled(40.0);

        FieldLayout {
            rect: Rect {
                height: pen.look.scale.size(QUERY),
                ..rect
            },
            text: (left, (rect.right() - pen.scaled(14.0) - left).max(0.0)),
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
    ) -> BranchesSpot {
        if !self.rect.contains((x, y)) {
            return BranchesSpot::Outside;
        }
        if self.field(pen).rect.contains((x, y)) {
            return BranchesSpot::Field;
        }
        let inside = x >= f64::from(self.rect.left + pen.scaled(INSET))
            && x < f64::from(self.rect.right() - pen.scaled(INSET));
        match (self.list.under(y, top, count)).filter(|&row| inside && !group(row)) {
            Some(row) => BranchesSpot::Line(row),
            None => BranchesSpot::Background,
        }
    }

    /// Рисует окошко; `lit` - строка под указателем.
    pub fn paint(&self, pen: &mut Pen, view: &BranchesView, lit: Option<usize>) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let rect = self.rect;
        pen.float(rect, Elevation::High);
        pen.query_bar(
            self.field(pen),
            (Icon::Branch, t(UiText::Branch)),
            view.input,
        );
        let row = self.list.row;
        let sides = (
            rect.left + pen.scaled(INSET),
            rect.right() - pen.scaled(INSET),
        );
        let pad = pen.scaled(8.0);
        self.list.part(pen, self.wide, |pen| {
            if view.lines.is_empty() {
                pen.list_empty((sides, 0, row), NOTHING);
            }
            for (index, y) in visible_rows(view.top, row, self.list.height, view.lines.len()) {
                match view.lines[index] {
                    BranchLine::Group(title) => {
                        let top = scale.centered(Face::Label, y + pen.scaled(2.0) as i32, row);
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
                            true => RowState::Picked,
                            false => RowState::Plain,
                        };
                        let ink = pen.row(RowBackground {
                            rect: line,
                            mark,
                            lit: lit == Some(index),
                            under: Surface::Raised,
                        });
                        let color = if current { theme.accent } else { ink.faint };
                        let x = pen.row_icon(Icon::Branch, (sides.0 + pad, y, row), color);
                        let note = if current { t(UiText::Current) } else { "" };
                        let aside = (Face::Caption, note);
                        let right = pen.row_aside(aside, (sides.1 - pad, y, row), ink.faint);
                        let room = right - pen.scaled(8.0) - x;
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
            (KeyAction::ListAccept, t(UiText::SwitchTo)),
            (KeyAction::CommonCancel, t(UiText::Close)),
        ];
        pen.list_foot(foot, &keys, view.counter);
    }
}

/// Что в окошке веток под точкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchesSpot {
    Outside,
    /// Поверхность окошка: шапка группы, подвал, поля.
    Background,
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
    let (row, query, foot) = (
        scaled(ROW, scale),
        scaled(QUERY, scale),
        scaled(FOOT, scale),
    );
    let room = height.saturating_sub(query + foot + 2 * scaled(INSET, scale) + 8);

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
    pub input: InputView<'a>,
    pub lines: &'a [BranchLine<'a>],
    /// Верх списка в строках и выбранная строка.
    pub top: f64,
    pub picked: usize,
    /// Подпись подвала справа: сколько показано.
    pub counter: &'a str,
}
