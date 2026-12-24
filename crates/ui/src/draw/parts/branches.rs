//! Окошко веток под кнопкой ветки в заголовке: поле запроса, группы веток и подвал.

use super::{
    EMPTY_LIST_TEXT, LIST_FOOTER_HEIGHT, ListArea, Painter, RowBackground, RowState, Surface,
    visible_rows,
};
use crate::{
    draw::{Face, FieldLayout, FloatingShape, Icon, InputView, PixelRect, Rect, geom::scaled},
    keys::KeyAction,
    text::{UiText, t},
};

/// Раскладка окошка веток. Места отсчитываются от угла области под заголовком.
pub struct BranchesLayout {
    pub rect: Rect,
    pub list: ListArea,
    area_width: usize,
}

impl BranchesLayout {
    /// Раскладывает окошко под кнопкой ветки с левым краем `left` в области `area`; в списке
    /// `count` строк.
    pub fn new(painter: &Painter, area: PixelRect, (left, count): (f32, usize)) -> Self {
        let scale = painter.style.scale;
        let (row_height, query_height, footer_height) = (
            scale.size(ROW),
            scale.size(QUERY),
            scale.size(LIST_FOOTER_HEIGHT),
        );
        let inset = scale.size(INSET);
        let visible_count = branches_rows(scale.ui, area.height, count);
        let width = painter.scaled(WIDTH).min(area.width as f32);
        let left = left.min(area.width as f32 - width).max(0.0);
        let rect = Rect {
            left,
            top: 0,
            width,
            height: query_height + 2 * inset + visible_count * row_height + footer_height,
        };

        BranchesLayout {
            rect,
            list: ListArea {
                top: (query_height + inset) as i32,
                row: row_height,
                height: visible_count * row_height,
            },
            area_width: area.width,
        }
    }

    /// Поле запроса, без своей рамки.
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

    /// Сколько строк списка помещается в окошке.
    pub fn rows(&self) -> usize {
        self.list.height / self.list.row.max(1)
    }

    /// Что под точкой. `top` - верх списка из `count` строк, `is_group` отличает заголовок группы.
    pub fn under(
        &self,
        painter: &Painter,
        (x, y): (f64, f64),
        (top, count): (f64, usize),
        is_group: impl Fn(usize) -> bool,
    ) -> BranchesSpot {
        if !self.rect.contains((x, y)) {
            return BranchesSpot::Outside;
        }
        if self.field(painter).rect.contains((x, y)) {
            return BranchesSpot::Field;
        }
        let is_inside_list = x >= f64::from(self.rect.left + painter.scaled(INSET))
            && x < f64::from(self.rect.right() - painter.scaled(INSET));
        match (self.list.under(y, top, count)).filter(|&row| is_inside_list && !is_group(row)) {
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
        let row_height = self.list.row;
        let row_edges = (
            rect.left + painter.scaled(INSET),
            rect.right() - painter.scaled(INSET),
        );
        let padding = painter.scaled(8.0);
        self.list.part(painter, self.area_width, |painter| {
            if view.lines.is_empty() {
                painter.list_empty((row_edges, 0, row_height), t(EMPTY_LIST_TEXT));
            }
            for (index, row_top) in
                visible_rows(view.top, row_height, self.list.height, view.lines.len())
            {
                match view.lines[index] {
                    BranchLine::Group(title) => {
                        let top = scale.centered(
                            Face::Label,
                            row_top + painter.scaled(2.0) as i32,
                            row_height,
                        );
                        painter.write(
                            Face::Label,
                            title,
                            (row_edges.0 + padding, top),
                            theme.muted,
                        );
                    }
                    BranchLine::Branch(name, current, marks) => {
                        let row_rect = Rect {
                            left: row_edges.0,
                            top: row_top,
                            width: row_edges.1 - row_edges.0,
                            height: row_height,
                        };
                        let row_state = match index == view.selected {
                            true => RowState::Selected,
                            false => RowState::Plain,
                        };
                        let row_colors = painter.row(RowBackground {
                            rect: row_rect,
                            mark: row_state,
                            hovered: hovered == Some(index),
                            surface: Surface::Raised,
                        });
                        let color = if current {
                            theme.accent
                        } else {
                            row_colors.faint
                        };
                        let x = painter.row_icon(
                            Icon::Branch,
                            (row_edges.0 + padding, row_top, row_height),
                            color,
                        );
                        let note = if current { t(UiText::Current) } else { "" };
                        let note_label = (Face::Caption, note);
                        let note_left = painter.row_aside(
                            note_label,
                            (row_edges.1 - padding, row_top, row_height),
                            row_colors.faint,
                        );
                        let max_width = note_left - painter.scaled(8.0) - x;
                        let shown_name = painter.fonts.fit(Face::Body, name, max_width, scale);
                        let top = scale.centered(Face::Body, row_top, row_height);
                        painter.out.text(&shown_name, (x, top), theme.text);
                        let marked = (shown_name.text(), name, marks);
                        painter.underline(Face::Body, marked, (x, top));
                    }
                }
            }
        });
        let footer_height = scale.size(LIST_FOOTER_HEIGHT);
        let footer = Rect {
            top: rect.top + (rect.height - footer_height) as i32,
            height: footer_height,
            ..rect
        };
        let keys = [
            (KeyAction::ListAccept, view.accept),
            (KeyAction::CommonCancel, t(UiText::Close)),
        ];
        painter.list_foot(footer, &keys, view.counter);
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

/// Размеры окошка при масштабе 1: ширина, высота поля запроса, высота строки списка, наибольшее
/// число видимых строк, отступ списка от краёв.
pub(crate) const WIDTH: f32 = 420.0;
pub(crate) const QUERY: f32 = 40.0;
pub(crate) const ROW: f32 = 24.0;
const MAX_ROWS: usize = 16;
pub(crate) const INSET: f32 = 4.0;

/// Сколько строк из `count` видно в окошке веток, если высота холста `height`.
pub fn branches_rows(scale: f32, height: usize, count: usize) -> usize {
    let (row_height, query_height, footer_height) = (
        scaled(ROW, scale),
        scaled(QUERY, scale),
        scaled(LIST_FOOTER_HEIGHT, scale),
    );
    let list_height =
        height.saturating_sub(query_height + footer_height + 2 * scaled(INSET, scale) + 8);

    count.clamp(1, (list_height / row_height).clamp(1, MAX_ROWS))
}

/// Строка окошка веток.
pub enum BranchLine<'a> {
    /// Шапка группы.
    Group(&'a str),
    /// Ветка: имя, текущая ли она и какие символы имени совпали с набранным.
    Branch(&'a str, bool, &'a [usize]),
}

/// Что показывает окошко веток.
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
    /// Что делает Enter с выбранной веткой.
    pub accept: &'a str,
}
