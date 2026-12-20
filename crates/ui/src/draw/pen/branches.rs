//! Окошко веток под кнопкой ветки в заголовке: строка набора, группы веток, подвал.

use super::{FOOT, Mark, NOTHING, Pen, Row, Strip, Surface, visible_rows};
use crate::{
    draw::base::{
        BranchLine, BranchesView, Rect, branches_rows,
        vcs::branches::{INSET, QUERY, ROW, WIDTH},
    },
    draw::{Area, Elevation, Face, FieldSpot, Icon},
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

#[cfg(test)]
mod tests {
    use super::{super::tests::same_in, *};
    use crate::{
        draw::base::{Input, Painter, Target, Zone},
        draw::{Display, Fonts, Look, USUAL},
    };

    const SIZE: (usize, usize) = (900, 620);
    const AREA: Area = Area {
        left: 0,
        top: 0,
        width: SIZE.0,
        height: SIZE.1,
    };

    fn lines(count: usize) -> Vec<BranchLine<'static>> {
        let mut lines = vec![BranchLine::Group("Недавние")];
        let names = [
            "main",
            "feature/очень-длинное-имя-ветки-до-самого-края-окошка",
            "dev",
        ];
        lines.extend((0..count).map(|at| BranchLine::Branch(names[at % 3], at == 1, &[0, 2])));

        lines
    }

    #[test]
    fn branches_are_drawn_and_hit_as_by_the_painter() {
        for (count, top, picked, lit, left) in [
            (0, 0.0, 0, None, 150.0),
            (3, 0.0, 2, Some(1), 600.0),
            (40, 2.4, 5, Some(4), 10.0),
        ] {
            let lines = lines(count);
            let view = || BranchesView {
                left,
                input: Input {
                    text: "ma",
                    caret: Some(2),
                    selection: None,
                },
                lines: &lines,
                top,
                picked,
                counter: "веток: 3",
            };
            let place =
                |pen: &Pen| BranchesPlace::new(pen, AREA, (left * pen.look.scale.ui, lines.len()));
            same_in(
                SIZE,
                |painter, canvas, ui| {
                    painter.hover(lit.map_or(Target::Nothing, Target::Line));
                    let view = BranchesView {
                        left: left * ui,
                        ..view()
                    };
                    painter.branches(canvas, ui, view);
                },
                |pen| place(pen).paint(pen, &view(), lit),
            );
            let (look, fonts) = (Look::clone(&USUAL), Fonts::new());
            let mut painter = Painter::new();
            let mut pixels = vec![0; SIZE.0 * SIZE.1];
            let out = &mut Display::default();
            let canvas = &mut crate::draw::base::tests::whole(&mut pixels, SIZE.0);
            painter.branches(canvas, 1.0, view());
            let pen = Pen {
                out,
                look: &look,
                fonts: &fonts,
            };
            let place = place(&pen);
            for x in (0..SIZE.0).step_by(3) {
                for y in (0..SIZE.1).step_by(3) {
                    let at = (x as f64, y as f64);
                    let theirs = match painter.hits().at(at).map(|hit| hit.target) {
                        Some(Target::Line(row)) => Spot::Line(row),
                        Some(Target::Field(_)) => Spot::Field,
                        Some(Target::Zone(Zone::Float)) => Spot::Float,
                        _ => Spot::Outside,
                    };
                    let group = |row: usize| matches!(lines[row], BranchLine::Group(_));
                    let ours = place.under(&pen, at, (top, lines.len()), group);
                    assert_eq!(ours, theirs, "{at:?}");
                }
            }
        }
    }
}
