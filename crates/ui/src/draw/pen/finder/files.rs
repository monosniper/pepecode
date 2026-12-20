//! Окошко поиска файла по имени: строка запроса и список.

use super::{
    super::{FOOT, FindSpot, Pen, Row, Surface, visible_rows},
    FinderSpot, Strip, foot, mark,
};
use crate::{
    draw::base::{
        FileRow, FilesView, Rect, files_rows,
        search::finder::{FILES_TOP, FILES_WIDTH, LIST_PAD, NAME_ROW, QUERY, ROW_GAP, TALL},
    },
    draw::{Area, Elevation, Face, FieldSpot, Icon},
    keys::Act,
    text::{Text, t},
};

/// Окошко поиска файла; места - от угла области редактора.
pub struct FilesPlace {
    pub rect: Rect,
    field: (f32, f32),
    pub list: Strip,
    wide: usize,
}

impl FilesPlace {
    /// Посреди области `area`, в списке `count` строк.
    pub fn new(pen: &Pen, area: Area, count: usize) -> Self {
        let scale = pen.look.scale;
        let pitch = scale.size(TALL + ROW_GAP);
        let top = scale.size(FILES_TOP);
        let query = scale.size(NAME_ROW) + scale.size(QUERY);
        let shown = files_rows(scale.ui, area.height, count);
        let room = area.width.saturating_sub(2 * top) as f32;
        let width = pen.ui(FILES_WIDTH).min(room);
        let pad = scale.size(LIST_PAD);
        let rect = Rect {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: top as i32,
            width,
            height: query + 2 * pad + shown * pitch + scale.size(FOOT),
        };
        let field = rect.left + pen.ui(40.0);

        FilesPlace {
            rect,
            field: (field, (rect.right() - pen.ui(16.0) - field).max(0.0)),
            list: Strip {
                top: rect.top + (query + pad) as i32,
                row: pitch,
                height: shown * pitch,
            },
            wide: area.width,
        }
    }

    pub fn field(&self, pen: &Pen) -> FieldSpot {
        let scale = pen.look.scale;

        FieldSpot {
            rect: Rect {
                top: self.rect.top + scale.size(NAME_ROW) as i32,
                height: scale.size(QUERY),
                ..self.rect
            },
            text: self.field,
            face: Face::Query,
            frame: None,
        }
    }

    /// Часть под точкой; верх списка из `count` строк - `top`.
    pub fn under(
        &self,
        pen: &Pen,
        (x, y): (f64, f64),
        (top, count): (f64, usize),
    ) -> Option<FinderSpot> {
        if !self.rect.contains((x, y)) {
            return None;
        }
        if self.field(pen).rect.contains((x, y)) {
            return Some(FinderSpot::Find(FindSpot::Field(0)));
        }

        self.list.under(y, top, count).map(FinderSpot::Line)
    }

    pub fn paint(&self, pen: &mut Pen, view: &FilesView, lit: Option<FinderSpot>) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let rect = self.rect;
        pen.float(rect, Elevation::High);
        let pad = pen.ui(6.0);
        let (top, row) = (rect.top + pad as i32, scale.size(NAME_ROW) - pad as usize);
        let x = rect.left + pad + pen.ui(8.0);
        let at = (x, scale.centered(Face::Label, top, row));
        let wrote = pen.write(Face::Label, t(Text::FindFile), at, theme.text);
        pen.kbd(Act::FindFile, (x + wrote + pen.ui(10.0), top, row), None);
        pen.query_bar(self.field(pen), (Icon::Search, ""), view.input);
        let sides = (rect.left + pen.ui(4.0), rect.right() - pen.ui(4.0));
        self.list.part(pen, self.wide, |pen| {
            if view.count == 0 {
                let edges = (rect.left, rect.right());
                pen.list_empty((edges, 0, scale.size(TALL)), view.empty);
            }
            let Strip { row, height, .. } = self.list;
            for (index, y) in visible_rows(view.top, row, height, view.count) {
                let look = Row {
                    rect: Rect {
                        left: sides.0,
                        top: y,
                        width: sides.1 - sides.0,
                        height: scale.size(TALL),
                    },
                    mark: mark(index == view.picked),
                    lit: lit == Some(FinderSpot::Line(index)),
                    under: Surface::Raised,
                };
                pen.file_row(look, &(view.row_at)(index));
            }
        });
        let height = scale.size(FOOT);
        let top = rect.top + (rect.height - height) as i32;
        foot(
            pen,
            Rect {
                top,
                height,
                ..rect
            },
            view.total,
        );
    }
}

impl Pen<'_> {
    /// Строка файла: значок, имя с набранным, место перехода, каталог.
    fn file_row(&mut self, look: Row, row: &FileRow) {
        let scale = self.look.scale;
        let text = self.look.theme.text;
        let Rect { top, height, .. } = look.rect;
        let faint = self.row(look).faint;
        let (sign, color) = self.file_icon(row.name, faint);
        let x = self.row_icon(sign, (look.rect.left + self.ui(8.0), top, height), color);
        let edge = look.rect.right() - self.ui(8.0);
        let y = scale.centered(Face::Plain, top, height);
        let name = self.fonts.fit(Face::Plain, row.name, edge - x, scale);
        self.out.text(&name, (x, y), text);
        self.underline(Face::Plain, (name.text(), row.letters), (x, y));
        let mut from = x + name.width();
        if let Some(place) = row.place {
            let at = match place.column {
                0 => format!(":{}", place.line + 1),
                column => format!(":{}:{}", place.line + 1, column + 1),
            };
            from += self.write(Face::Plain, &at, (from, y), faint);
        }
        let from = from + self.ui(8.0);
        let dir = self
            .fonts
            .fit_start(Face::Small, row.dir, edge - from, scale);
        let at = (from, scale.centered(Face::Small, top, height));
        self.out.text(&dir, at, faint);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        super::{
            super::{find::tests::input, tests::same_in},
            tests::{AREA, SIZE, aim, hit_the_same},
        },
        *,
    };
    use crate::draw::base::Target;

    #[test]
    fn files_window_is_drawn_and_hit_as_by_the_painter() {
        let row = |index: usize| FileRow {
            path: Path::new("/p/src/a.rs"),
            name: "имя-файла.rs",
            dir: "src/очень/длинный/каталог/до/конца/строки/и/дальше",
            letters: &[0, 2],
            place: (index == 1).then_some(pepe_core::Cursor { line: 4, column: 2 }),
        };
        for (count, top, picked, lit) in [
            (0, 0.0, 0, None),
            (2, 0.0, 1, Some(FinderSpot::Line(0))),
            (30, 2.4, 3, Some(FinderSpot::Line(4))),
        ] {
            let view = || FilesView {
                input: input("имя"),
                count,
                row_at: &row,
                top,
                picked,
                empty: "ничего не найдено",
                total: "2 из 30",
            };
            let place = |pen: &Pen| FilesPlace::new(pen, AREA, count);
            same_in(
                SIZE,
                |painter, canvas, ui| {
                    painter.hover(lit.map_or(Target::Nothing, aim));
                    painter.files(canvas, ui, view());
                },
                |pen| place(pen).paint(pen, &view(), lit),
            );
            hit_the_same(
                |painter, canvas| painter.files(canvas, 1.0, view()),
                |pen, at| Some((place(pen).under(pen, at, (top, count))?, false)),
            );
        }
    }
}
