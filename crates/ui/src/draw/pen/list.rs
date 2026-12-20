//! Строки списков: подложка, значок, подпись справа, кнопка строки, строка кода, подвал.

use super::{Ghost, Pen};
use crate::{
    draw::base::{
        FILL_HOVER, Rect, blend,
        kit::list::{
            FOOT_GAP, FOOT_PAD, PICKED, RADIUS, ROW_BUTTON, SIGN, SIGN_GAP, TALL, TALL_RADIUS, skip,
        },
    },
    draw::{Face, Icon, Size, Tint},
    keys::Act,
    syntax::Span,
    util::byte,
};

pub use crate::draw::base::kit::{
    FOOT, ListSurface as Surface, Mark, NOTHING, ROW_BUTTON_ROOM, visible_rows,
};

/// Подложка строки списка.
#[derive(Clone, Copy)]
pub struct Row {
    pub rect: Rect,
    pub mark: Mark,
    /// Под указателем.
    pub lit: bool,
    pub under: Surface,
}

/// Цвета строки на её подложке: второстепенный текст и сама подложка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowLook {
    pub faint: u32,
    pub fill: u32,
}

impl Pen<'_> {
    fn surface(&self, under: Surface) -> u32 {
        let theme = &self.look.theme;
        match under {
            Surface::Raised => theme.raised,
            Surface::Frame => theme.chrome,
            Surface::Ground => theme.background,
            Surface::Inset => theme.inset,
        }
    }

    /// Подложка строки: выбранной, показанной, под указателем.
    pub fn row(&mut self, row: Row) -> RowLook {
        let theme = &self.look.theme;
        let under = self.surface(row.under);
        let fill = match (row.mark, row.under) {
            (Mark::Picked | Mark::Drop, Surface::Frame) => Some(theme.picked),
            (Mark::Picked | Mark::Drop, _) => Some(blend(under, theme.accent, PICKED)),
            (Mark::Shown, Surface::Frame) => Some(theme.shown),
            _ if row.lit => Some(blend(under, theme.text, FILL_HOVER)),
            _ => None,
        };
        let rect = row.rect;
        if let Some(fill) = fill {
            let radius = match rect.height as f32 > self.ui(TALL) {
                true => self.ui(TALL_RADIUS),
                false => self.ui(RADIUS),
            };
            let (edges, place) = ((rect.left, rect.right()), (rect.top, rect.height));
            match row.mark {
                Mark::Drop => {
                    let ring = self.look.scale.size(1.0) as f32;
                    self.ringed(edges, place, (radius, ring), (theme.accent, fill));
                }
                _ => self.out.round(edges, place, radius, fill),
            }
        }
        let faint = match row.mark {
            Mark::Picked => theme.muted,
            _ => theme.dim,
        };

        RowLook {
            faint,
            fill: fill.unwrap_or(under),
        }
    }

    /// Значок в начале строки с верхом `y`; возвращает левый край подписи за ним.
    pub fn row_icon(&mut self, icon: Icon, (x, y, height): (f32, i32, usize), color: u32) -> f32 {
        let left = x + (self.ui(SIGN) - self.look.scale.icon(Size::S16)) / 2.0;
        self.icon(icon, Size::S16, (left, y, height), color);

        x + self.ui(SIGN + SIGN_GAP)
    }

    /// Подпись у правого края `right` строки; возвращает её левый край.
    pub fn row_aside(
        &mut self,
        (face, text): (Face, &str),
        (right, y, height): (f32, i32, usize),
        color: u32,
    ) -> f32 {
        if text.is_empty() {
            return right;
        }
        let left = right - self.width(face, text);
        let at = (left, self.look.scale.centered(face, y, height));
        self.write(face, text, at, color);

        left
    }

    /// Место кнопки у правого края `right` строки `row`.
    pub fn row_button_at(&self, row: Rect, right: f32) -> Rect {
        let side = self.ui(ROW_BUTTON);

        Rect {
            left: right - side,
            top: row.top + (row.height as i32 - side as i32) / 2,
            width: side,
            height: side as usize,
        }
    }

    /// Кнопка-значок строки на её подложке `fill`.
    pub fn row_button(&mut self, sign: Icon, rect: Rect, (fill, lit): (u32, bool)) {
        let ghost = Ghost {
            rect,
            radius: RADIUS,
            surface: fill,
            lit,
            on: false,
            disabled: false,
        };
        self.icon_button((sign, self.look.theme.dim), ghost);
    }

    /// Надпись пустого списка посередине между `sides` в строке с верхом `top`.
    pub fn list_empty(&mut self, (sides, top, row): ((f32, f32), i32, usize), text: &str) {
        let width = self.width(Face::Body, text);
        let left = sides.0 + ((sides.1 - sides.0 - width) / 2.0).max(0.0);
        let at = (left, self.look.scale.centered(Face::Body, top, row));
        self.write(Face::Body, text, at, self.look.theme.dim);
    }

    /// Подвал списка: черта, слева клавиши с подписями, справа `aside`.
    pub fn list_foot(&mut self, rect: Rect, keys: &[(Act, &str)], aside: &str) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let hair = self.raised_hair();
        let edges = (rect.left, rect.right());
        self.out.fill(edges, rect.top, scale.size(1.0), hair);
        let top = scale.centered(Face::Caption, rect.top, rect.height);
        let mut x = rect.left + self.ui(FOOT_PAD);
        for &(key, text) in keys {
            let wrote = self.kbd(key, (x, rect.top, rect.height), None);
            if wrote == 0.0 {
                continue;
            }
            x += wrote + self.ui(4.0);
            x += self.write(Face::Caption, text, (x, top), theme.dim) + self.ui(FOOT_GAP);
        }
        let right = rect.right() - self.ui(FOOT_PAD) - self.width(Face::Caption, aside);
        self.write(Face::Caption, aside, (right, top), theme.dim);
    }

    /// Строка кода не шире `room`: участки подсветки в байтах, найденное в символах - на
    /// подложке и видно всегда. Возвращает занятую ширину.
    pub fn code_in_row(
        &mut self,
        (text, spans, found): (&str, &[Span], (usize, usize)),
        (x, top): (f32, i32),
        room: f32,
    ) -> f32 {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let cell = self.width(Face::Mono, "0").max(1.0);
        let fits = (room / cell).max(0.0) as usize;
        let skip = skip(found, fits);
        let mut shown: String = text.chars().skip(skip).take(fits).collect();
        if fits > 0 && skip + fits < text.chars().count() {
            shown.pop();
            shown.push('…');
        }
        let (from, to) = (
            found.0.saturating_sub(skip),
            found.1.saturating_sub(skip).min(fits),
        );
        if to > from {
            let edges = (x + from as f32 * cell, x + to as f32 * cell);
            let place = (top, scale.line(Face::Mono));
            self.out.round(edges, place, self.ui(2.0), theme.found);
        }
        let line = self.fonts.lay(Face::Mono, &shown, scale);
        let tint = Tint {
            spans: spans.into(),
            base: byte(text, skip),
        };
        self.out.code(&line, (x, top), theme.text, Some(tint));

        line.width()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::same;
    use super::*;
    use crate::{
        draw::base::{
            Target,
            kit::{self, Role, Tip},
        },
        syntax::Class,
    };

    const LINE: Rect = Rect {
        left: 10.0,
        top: 20,
        width: 300.0,
        height: 24,
    };

    fn theirs(rect: Rect, mark: Mark, under: Surface) -> kit::ListRow {
        kit::ListRow {
            hit: rect,
            fill: rect,
            target: Target::Footer,
            role: Role::Item,
            mark,
            under,
        }
    }

    #[test]
    fn rows_are_drawn_as_by_the_painter() {
        let marks = [Mark::Plain, Mark::Picked, Mark::Shown, Mark::Drop];
        let surfaces = [
            Surface::Raised,
            Surface::Frame,
            Surface::Ground,
            Surface::Inset,
        ];
        for (mark, under) in marks.iter().flat_map(|mark| surfaces.map(|it| (*mark, it))) {
            for (lit, height) in [(false, 24), (true, 24), (true, 80)] {
                let rect = Rect { height, ..LINE };
                let hover = if lit { Target::Footer } else { Target::Nothing };
                let row = Row {
                    rect,
                    mark,
                    lit,
                    under,
                };
                // Цвета содержимого строки - рядом с ней.
                same(
                    |painter, canvas, ui| {
                        painter.hover(hover);
                        let ink = painter.list_row(canvas, ui, theirs(rect, mark, under));
                        canvas.fill(0.0, 5.0, 150, 5, ink.faint);
                        canvas.fill(5.0, 10.0, 150, 5, ink.fill);
                    },
                    |pen| {
                        let ink = pen.row(row);
                        pen.out.fill((0.0, 5.0), 150, 5, ink.faint);
                        pen.out.fill((5.0, 10.0), 150, 5, ink.fill);
                    },
                );
            }
        }
    }

    #[test]
    fn parts_of_a_row_are_drawn_as_by_the_painter() {
        let (count, cross) = ((Face::Small, "12"), Target::Encoding);
        for lit in [false, true] {
            let hover = if lit { cross } else { Target::Footer };
            same(
                |painter, canvas, ui| {
                    painter.hover(hover);
                    let row = theirs(LINE, Mark::Plain, Surface::Raised);
                    let x = painter.row_icon(canvas, ui, Icon::Folder, (12.0, 20, 24), 0x99);
                    let left = painter.row_aside(canvas, ui, count, (200.0, 20, 24), 0x77);
                    canvas.fill(x, left, 60, 1, 1);
                    let tip = Tip::Text("".into());
                    painter.row_button(canvas, ui, (&row, 0x202020, 300.0), (Icon::X, cross, tip));
                    painter.list_empty(canvas, ui, ((10.0, 300.0), 70, 24), "Пусто");
                },
                |pen| {
                    let x = pen.row_icon(Icon::Folder, (12.0, 20, 24), 0x99);
                    let left = pen.row_aside(count, (200.0, 20, 24), 0x77);
                    pen.out.fill((x, left), 60, 1, 1);
                    let place = pen.row_button_at(LINE, 300.0);
                    pen.row_button(Icon::X, place, (0x202020, lit));
                    pen.list_empty(((10.0, 300.0), 70, 24), "Пусто");
                },
            );
        }
    }

    #[test]
    fn foot_names_only_bound_keys_as_the_painter_does() {
        let keys = [(Act::FileSave, "записать"), (Act::ListAccept, "открыть")];
        let rect = Rect { height: 28, ..LINE };
        same(
            |painter, canvas, ui| painter.list_foot(canvas, ui, rect, &keys, "5 из 10"),
            |pen| pen.list_foot(rect, &keys, "5 из 10"),
        );
    }

    #[test]
    fn code_keeps_the_found_in_sight_as_by_the_painter() {
        let text = "пусть имя = значение_подлиннее(аргумент, другой);";
        let spans: &[Span] = &[(0, 10, Class(0)), (11, 17, Class(3))];
        for found in [(6, 9), (31, 39), (0, 0)] {
            for room in [60.0, 150.0, 2000.0] {
                same(
                    |painter, canvas, ui| {
                        let code = (text, spans, found);
                        let width = painter.code_in_row(canvas, ui, code, (10.0, 20), room);
                        canvas.fill(0.0, width, 100, 1, 1);
                    },
                    |pen| {
                        let width = pen.code_in_row((text, spans, found), (10.0, 20), room);
                        pen.out.fill((0.0, width), 100, 1, 1);
                    },
                );
            }
        }
    }
}
