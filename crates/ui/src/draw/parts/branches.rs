//! Окошко веток под кнопкой ветки в заголовке: строка набора, группы веток, подвал.

use super::{
    EMPTY_LIST_TEXT, LIST_FOOTER_HEIGHT, ListArea, Painter, RowBackground, RowState, Surface,
    visible_rows,
};
use crate::{
    draw::{Face, FieldLayout, FloatingShape, Icon, InputView, PixelRect, Rect, geom::scaled},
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
    /// Под кнопкой ветки с левым краем `left` в области `within`, в списке `count` строк.
    pub fn new(painter: &Painter, within: PixelRect, (left, count): (f32, usize)) -> Self {
        let scale = painter.style.scale;
        let (row, query, foot) = (
            scale.size(ROW),
            scale.size(QUERY),
            scale.size(LIST_FOOTER_HEIGHT),
        );
        let inset = scale.size(INSET);
        let shown = branches_rows(scale.ui, within.height, count);
        let width = painter.scaled(WIDTH).min(within.width as f32);
        let left = left.min(within.width as f32 - width).max(0.0);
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
            wide: within.width,
        }
    }

    /// Строка набора: без своей рамки.
    pub fn field(&self, painter: &Painter) -> FieldLayout {
        let rect = self.rect;
        let left = rect.left + painter.scaled(40.0);

        FieldLayout {
            rect: Rect {
                height: painter.style.scale.size(QUERY),
                ..rect
            },
            text: (left, (rect.right() - painter.scaled(14.0) - left).max(0.0)),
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
        painter: &Painter,
        (x, y): (f64, f64),
        (top, count): (f64, usize),
        group: impl Fn(usize) -> bool,
    ) -> BranchesSpot {
        if !self.rect.contains((x, y)) {
            return BranchesSpot::Outside;
        }
        if self.field(painter).rect.contains((x, y)) {
            return BranchesSpot::Field;
        }
        let inside = x >= f64::from(self.rect.left + painter.scaled(INSET))
            && x < f64::from(self.rect.right() - painter.scaled(INSET));
        match (self.list.under(y, top, count)).filter(|&row| inside && !group(row)) {
            Some(row) => BranchesSpot::Line(row),
            None => BranchesSpot::Background,
        }
    }

    /// Рисует окошко; `hovered` - строка под указателем.
    pub fn paint(&self, painter: &mut Painter, view: &BranchesView, hovered: Option<usize>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let rect = self.rect;
        painter.float(rect, FloatingShape::Dialog);
        painter.query_bar(
            self.field(painter),
            (Icon::Branch, t(UiText::Branch)),
            view.input,
        );
        let row = self.list.row;
        let sides = (
            rect.left + painter.scaled(INSET),
            rect.right() - painter.scaled(INSET),
        );
        let pad = painter.scaled(8.0);
        self.list.part(painter, self.wide, |painter| {
            if view.lines.is_empty() {
                painter.list_empty((sides, 0, row), EMPTY_LIST_TEXT);
            }
            for (index, y) in visible_rows(view.top, row, self.list.height, view.lines.len()) {
                match view.lines[index] {
                    BranchLine::Group(title) => {
                        let top = scale.centered(Face::Label, y + painter.scaled(2.0) as i32, row);
                        painter.write(Face::Label, title, (sides.0 + pad, top), theme.muted);
                    }
                    BranchLine::Branch(name, current, marks) => {
                        let line = Rect {
                            left: sides.0,
                            top: y,
                            width: sides.1 - sides.0,
                            height: row,
                        };
                        let mark = match index == view.selected {
                            true => RowState::Selected,
                            false => RowState::Plain,
                        };
                        let ink = painter.row(RowBackground {
                            rect: line,
                            mark,
                            hovered: hovered == Some(index),
                            surface: Surface::Raised,
                        });
                        let color = if current { theme.accent } else { ink.faint };
                        let x = painter.row_icon(Icon::Branch, (sides.0 + pad, y, row), color);
                        let note = if current { t(UiText::Current) } else { "" };
                        let aside = (Face::Caption, note);
                        let right = painter.row_aside(aside, (sides.1 - pad, y, row), ink.faint);
                        let room = right - painter.scaled(8.0) - x;
                        let name = painter.fonts.fit(Face::Body, name, room, scale);
                        let top = scale.centered(Face::Body, y, row);
                        painter.out.text(&name, (x, top), theme.text);
                        painter.underline(Face::Body, (name.text(), marks), (x, top));
                    }
                }
            }
        });
        let height = scale.size(LIST_FOOTER_HEIGHT);
        let foot = Rect {
            top: rect.top + (rect.height - height) as i32,
            height,
            ..rect
        };
        let keys = [
            (KeyAction::ListAccept, t(UiText::SwitchTo)),
            (KeyAction::CommonCancel, t(UiText::Close)),
        ];
        painter.list_foot(foot, &keys, view.counter);
    }
}

/// Что в окошке веток под точкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchesSpot {
    Outside,
    /// Фон окошка: шапка группы, подвал, поля.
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
        scaled(LIST_FOOTER_HEIGHT, scale),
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
    pub selected: usize,
    /// Подпись подвала справа: сколько показано.
    pub counter: &'a str,
}
