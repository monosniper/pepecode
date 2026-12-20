//! Окошко выбора ветки под кнопкой ветки в заголовке: строка набора, группы веток, подвал.

use crate::draw::base::{
    Face, Painter, Rect,
    kit::{
        Canvas, Elevation, FOOT, FieldSpot, Icon, Input, Layer, ListRow, ListSurface, Mark,
        NOTHING, Role, Target, list_part, visible_rows,
    },
    size,
};
use crate::text::{Text, t};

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

/// Места окошка: рамка, верх списка, число видимых строк.
struct Frame {
    rect: Rect,
    list: i32,
    shown: usize,
}

impl Painter {
    fn branches_frame(
        &self,
        scale: f32,
        area: (usize, usize),
        (left, count): (f32, usize),
    ) -> Frame {
        let (row, query, foot) = (size(ROW, scale), size(QUERY, scale), size(FOOT, scale));
        let inset = size(INSET, scale);
        let shown = branches_rows(scale, area.1, count);
        let width = (WIDTH * scale).min(area.0 as f32);
        let left = left.min(area.0 as f32 - width).max(0.0);
        let rect = Rect {
            left,
            top: 0,
            width,
            height: query + 2 * inset + shown * row + foot,
        };

        Frame {
            rect,
            list: (query + inset) as i32,
            shown,
        }
    }

    /// Строка набора окошка веток на холсте размером `area`: без своей рамки.
    fn branches_field(
        &self,
        scale: f32,
        area: (usize, usize),
        (left, count): (f32, usize),
    ) -> FieldSpot {
        let rect = self.branches_frame(scale, area, (left, count)).rect;
        let field_left = rect.left + 40.0 * scale;

        FieldSpot {
            rect: Rect {
                height: size(QUERY, scale),
                ..rect
            },
            text: (
                field_left,
                (rect.right() - 14.0 * scale - field_left).max(0.0),
            ),
            face: Face::Mono,
            frame: None,
        }
    }

    /// Рисует окошко веток у верхнего края холста (под заголовком окна).
    /// В карте попаданий: строки веток - `Target::Line` (`Item`); окошко закрывает свою площадь.
    pub fn branches(&mut self, canvas: &mut Canvas, scale: f32, view: BranchesView) {
        let theme = self.theme;
        let area = (canvas.area.width, canvas.area.height);
        let frame = self.branches_frame(scale, area, (view.left, view.lines.len()));
        let rect = frame.rect;
        let canvas = &mut canvas.above(Layer::Popup);
        self.float(canvas, scale, rect, Elevation::High);
        let spot = self.branches_field(scale, area, (view.left, view.lines.len()));
        self.query_bar(
            canvas,
            scale,
            spot,
            (Icon::Branch, t(Text::Branch)),
            view.input,
        );
        // Список.
        let row = size(ROW, scale);
        let sides = (rect.left + INSET * scale, rect.right() - INSET * scale);
        let list = &mut list_part(canvas, frame.list, frame.shown * row);
        let pad = 8.0 * scale;
        if view.lines.is_empty() {
            self.list_empty(list, scale, (sides, 0, row), NOTHING);
        }
        let rows = visible_rows(view.top, row, frame.shown * row, view.lines.len());
        for (index, y) in rows {
            match view.lines[index] {
                BranchLine::Group(title) => {
                    let top = Face::Label.centered(y + (2.0 * scale) as i32, row, scale);
                    self.write(
                        list,
                        scale,
                        Face::Label,
                        title,
                        (sides.0 + pad, top),
                        theme.muted,
                    );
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
                    let ink = self.list_row(
                        list,
                        scale,
                        ListRow {
                            hit: line,
                            fill: line,
                            target: Target::Line(index),
                            role: Role::Item,
                            mark,
                            under: ListSurface::Raised,
                        },
                    );
                    let color = if current { theme.accent } else { ink.faint };
                    let x =
                        self.row_icon(list, scale, Icon::Branch, (sides.0 + pad, y, row), color);
                    let note = if current { t(Text::Current) } else { "" };
                    let aside = (Face::Caption, note);
                    let right =
                        self.row_aside(list, scale, aside, (sides.1 - pad, y, row), ink.faint);
                    let room = right - 8.0 * scale - x;
                    let name = self.fit(Face::Body, name, room, scale);
                    let top = Face::Body.centered(y, row, scale);
                    self.write(list, scale, Face::Body, &*name, (x, top), theme.text);
                    self.underline(list, scale, Face::Body, (&name, marks), (x, top));
                }
            }
        }
        let foot = Rect {
            left: rect.left,
            top: rect.top + (rect.height - size(FOOT, scale)) as i32,
            width: rect.width,
            height: size(FOOT, scale),
        };
        self.list_foot(
            canvas,
            scale,
            foot,
            &[
                (crate::keys::Act::ListAccept, t(Text::SwitchTo)),
                (crate::keys::Act::CommonCancel, t(Text::Close)),
            ],
            view.counter,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_rows_and_the_whole_popup_cover_the_window() {
        let mut painter = Painter::new();
        let (width, height) = (1000, 800);
        let mut pixels = vec![0; width * height];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, width);
        // Под окошком - строки дерева.
        for y in (0..height).step_by(24) {
            let row = Rect {
                left: 0.0,
                top: y as i32,
                width: width as f32,
                height: 24,
            };
            painter.hit(&canvas, row, Target::Row(y / 24), Role::Item);
        }
        let mut lines: Vec<BranchLine> = vec![BranchLine::Group("Локальные")];
        lines.extend((0..9).map(|_| BranchLine::Branch("main", false, &[])));
        let view = BranchesView {
            left: 150.0,
            input: Input {
                text: "",
                caret: Some(0),
                selection: None,
            },
            lines: &lines,
            top: 0.0,
            picked: 0,
            counter: "веток: 9",
        };
        painter.branches(&mut canvas, 1.0, view);
        let at =
            |painter: &Painter, x: f64, y: f64| painter.hits().at((x, y)).map(|hit| hit.target);
        // Окошко под кнопкой с левым краем 150: строки 24 под строкой набора 40 и отступом 4.
        assert_eq!(
            at(&painter, 200.0, 44.0 + 24.0 + 5.0),
            Some(Target::Line(1))
        );
        assert_eq!(
            at(&painter, 200.0, 44.0 + 24.0 * 3.0 + 1.0),
            Some(Target::Line(3))
        );
        // Шапка группы, строка набора и подвал - поверхность окошка: дерево под ней не
        // наводится.
        let float = Some(Target::Zone(crate::draw::base::Zone::Float));
        assert_eq!(at(&painter, 200.0, 44.0 + 5.0), float);
        assert_eq!(at(&painter, 200.0, 20.0), Some(Target::Field(0)));
        let frame = painter.branches_frame(1.0, (width, height), (150.0, lines.len()));
        let foot = f64::from(frame.rect.top) + frame.rect.height as f64 - 5.0;
        assert_eq!(at(&painter, 200.0, foot), float);
        assert_eq!(at(&painter, 100.0, 50.0), Some(Target::Row(2)));
        assert_eq!(at(&painter, 200.0 + 420.0, 50.0), Some(Target::Row(2)));
    }
}
