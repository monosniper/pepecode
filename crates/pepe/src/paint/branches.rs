//! Окошко выбора ветки под кнопкой ветки в заголовке: строка набора, группы веток, подвал.

use super::{
    Canvas, Face, FieldSpot, Hover, Input, Painter, Rect,
    field::Look,
    float::{FOOT, Lift},
    icons, size,
};

/// Окошко при масштабе 1 (доска "Ветки"): ширина, строка набора, строка списка, шапка группы,
/// наибольшее число видимых строк, отступ списка от краёв.
const WIDTH: f32 = 420.0;
const QUERY: f32 = 40.0;
const ROW: f32 = 24.0;
const ROWS: usize = 16;
const INSET: f32 = 4.0;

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
        let room = area.1.saturating_sub(query + foot + 2 * inset + 8);
        let shown = count.clamp(1, (room / row).clamp(1, ROWS));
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

    /// Строка окошка веток под точкой `point` холста размером `area`: `Some(None)` - на окошке,
    /// но не на строке; `None` - мимо окошка.
    pub fn branches_at(
        &self,
        point: (f64, f64),
        scale: f32,
        area: (usize, usize),
        (left, count, top): (f32, usize, f64),
    ) -> Option<Option<usize>> {
        let frame = self.branches_frame(scale, area, (left, count));
        if !frame.rect.contains(point) {
            return None;
        }
        let y = point.1 - f64::from(frame.list);
        let row = size(ROW, scale) as f64;
        let index = (y / row + top).floor();

        Some(
            (y >= 0.0 && y < frame.shown as f64 * row && index >= 0.0 && (index as usize) < count)
                .then_some(index as usize),
        )
    }

    /// Строка набора окошка веток на холсте размером `area`: без своей рамки.
    pub fn branches_field(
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
    pub fn branches(&mut self, canvas: &mut Canvas, scale: f32, view: BranchesView) {
        let theme = self.theme;
        let area = (canvas.area.width, canvas.area.height);
        let frame = self.branches_frame(scale, area, (view.left, view.lines.len()));
        let rect = frame.rect;
        self.float(canvas, scale, rect, Lift::High);
        // Строка набора: значок ветки, поле, черта под ней.
        let query = size(QUERY, scale);
        let icon = rect.left + 14.0 * scale;
        let icon_top = Face::Icon.centered(rect.top, query, scale);
        self.sign(canvas, scale, icons::BRANCH, icon, icon_top, theme.dim);
        let spot = self.branches_field(scale, area, (view.left, view.lines.len()));
        if view.input.text.is_empty() {
            let hint = (spot.text.0, Face::Body.centered(rect.top, query, scale));
            self.write(canvas, scale, Face::Body, "Ветка", hint, theme.dim);
        }
        let look = Look {
            lit: false,
            focus: true,
        };
        self.input_field(canvas, scale, spot, view.input, look);
        let ring = size(1.0, scale);
        canvas.fill(
            rect.left,
            rect.right(),
            rect.top + (query - ring) as i32,
            ring,
            self.raised_hair(),
        );
        // Список.
        let row = size(ROW, scale);
        let (first, hidden) = super::rows_from(view.top, row);
        let sides = (rect.left + INSET * scale, rect.right() - INSET * scale);
        let mut part = canvas.part(
            0,
            frame.list.max(0) as usize,
            canvas.area.width,
            frame.shown * row,
        );
        let list = &mut part;
        let end = (first + frame.shown + 1).min(view.lines.len());
        for (place, index) in (first.min(end)..end).enumerate() {
            let y = (place * row) as i32 - hidden as i32;
            let pad = 8.0 * scale;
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
                    let fill = match (index == view.picked, self.hover == Hover::Line(index)) {
                        (true, _) => Some(self.raised_picked()),
                        (false, true) => Some(self.raised_hover()),
                        _ => None,
                    };
                    if let Some(fill) = fill {
                        list.round(sides, y, row, 4.0 * scale, fill);
                    }
                    let top = Face::Icon.centered(y, row, scale);
                    let color = if current { theme.accent } else { theme.dim };
                    self.sign(list, scale, icons::BRANCH, sides.0 + pad, top, color);
                    let x = sides.0 + pad + 24.0 * scale;
                    let mark = if current { "текущая" } else { "" };
                    let mark_width = self.measure(Face::Caption, mark, scale);
                    let room = sides.1 - pad - mark_width - 8.0 * scale - x;
                    let name = self.fit(Face::Body, name, room, scale);
                    let top = Face::Body.centered(y, row, scale);
                    self.write(list, scale, Face::Body, &*name, (x, top), theme.text);
                    self.underline(list, scale, Face::Body, (&name, marks), (x, top));
                    if current {
                        let at = (
                            sides.1 - pad - mark_width,
                            Face::Caption.centered(y, row, scale),
                        );
                        self.write(list, scale, Face::Caption, mark, at, theme.dim);
                    }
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
            &[("Enter", "переключиться"), ("Esc", "закрыть")],
            view.counter,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_rows_are_hit_where_they_are_drawn() {
        let painter = Painter::new();
        let area = (1000, 800);
        // Окошко под кнопкой с левым краем 150: строки 24 под строкой набора 40 и отступом 4.
        let at = |x: f64, y: f64| painter.branches_at((x, y), 1.0, area, (150.0, 10, 0.0));
        assert_eq!(at(200.0, 44.0 + 5.0), Some(Some(0)));
        assert_eq!(at(200.0, 44.0 + 24.0 * 3.0 + 1.0), Some(Some(3)));
        assert_eq!(at(200.0, 20.0), Some(None));
        assert_eq!(at(100.0, 50.0), None);
        assert_eq!(at(200.0 + 420.0, 50.0), None);
        // Прокрученный список: под первой видимой строкой - строка верха.
        assert_eq!(
            painter.branches_at((200.0, 49.0), 1.0, area, (150.0, 30, 5.0)),
            Some(Some(5))
        );
    }
}
