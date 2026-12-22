//! Окошко поиска файла по имени: строка запроса и список.

use super::{
    super::{FindSpot, LIST_FOOTER_HEIGHT, Painter, RowBackground, Surface, visible_rows},
    FinderSpot, ListArea, draw_footer, mark,
};
use crate::{
    draw::{
        Face, FieldLayout, FloatingShape, Icon, PixelRect, Rect,
        parts::finder::{
            FILES_TOP, FILES_WIDTH, FileFinderView, FoundFileRow, LIST_PAD, NAME_ROW, QUERY,
            ROW_GAP, TALL, files_rows,
        },
    },
    keys::KeyAction,
    text::{UiText, t},
};

/// Окошко поиска файла; места - от угла области редактора.
pub struct FileFinderLayout {
    pub rect: Rect,
    field: (f32, f32),
    pub list: ListArea,
    wide: usize,
}

impl FileFinderLayout {
    /// Посреди области `within`, в списке `count` строк.
    pub fn new(painter: &Painter, within: PixelRect, count: usize) -> Self {
        let scale = painter.style.scale;
        let pitch = scale.size(TALL + ROW_GAP);
        let top = scale.size(FILES_TOP);
        let query = scale.size(NAME_ROW) + scale.size(QUERY);
        let shown = files_rows(scale.ui, within.height, count);
        let room = within.width.saturating_sub(2 * top) as f32;
        let width = painter.scaled(FILES_WIDTH).min(room);
        let pad = scale.size(LIST_PAD);
        let rect = Rect {
            left: ((within.width as f32 - width) / 2.0).max(0.0),
            top: top as i32,
            width,
            height: query + 2 * pad + shown * pitch + scale.size(LIST_FOOTER_HEIGHT),
        };
        let field = rect.left + painter.scaled(40.0);

        FileFinderLayout {
            rect,
            field: (
                field,
                (rect.right() - painter.scaled(16.0) - field).max(0.0),
            ),
            list: ListArea {
                top: rect.top + (query + pad) as i32,
                row: pitch,
                height: shown * pitch,
            },
            wide: within.width,
        }
    }

    pub fn field(&self, painter: &Painter) -> FieldLayout {
        let scale = painter.style.scale;

        FieldLayout {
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
        painter: &Painter,
        (x, y): (f64, f64),
        (top, count): (f64, usize),
    ) -> Option<FinderSpot> {
        if !self.rect.contains((x, y)) {
            return None;
        }
        if self.field(painter).rect.contains((x, y)) {
            return Some(FinderSpot::Find(FindSpot::Field(0)));
        }

        self.list.under(y, top, count).map(FinderSpot::Line)
    }

    pub fn paint(&self, painter: &mut Painter, view: &FileFinderView, hovered: Option<FinderSpot>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let rect = self.rect;
        painter.float(rect, FloatingShape::Dialog);
        let pad = painter.scaled(6.0);
        let (top, row) = (rect.top + pad as i32, scale.size(NAME_ROW) - pad as usize);
        let x = rect.left + pad + painter.scaled(8.0);
        let at = (x, scale.centered(Face::Label, top, row));
        let wrote = painter.write(Face::Label, t(UiText::FindFile), at, theme.text);
        painter.kbd(
            KeyAction::FindFile,
            (x + wrote + painter.scaled(10.0), top, row),
            None,
        );
        painter.query_bar(self.field(painter), (Icon::Search, ""), view.input);
        let sides = (
            rect.left + painter.scaled(4.0),
            rect.right() - painter.scaled(4.0),
        );
        self.list.part(painter, self.wide, |painter| {
            if view.count == 0 {
                let edges = (rect.left, rect.right());
                painter.list_empty((edges, 0, scale.size(TALL)), view.empty);
            }
            let ListArea { row, height, .. } = self.list;
            for (index, y) in visible_rows(view.top, row, height, view.count) {
                let style = RowBackground {
                    rect: Rect {
                        left: sides.0,
                        top: y,
                        width: sides.1 - sides.0,
                        height: scale.size(TALL),
                    },
                    mark: mark(index == view.selected),
                    hovered: hovered == Some(FinderSpot::Line(index)),
                    surface: Surface::Raised,
                };
                painter.file_row(style, &(view.row_at)(index));
            }
        });
        let height = scale.size(LIST_FOOTER_HEIGHT);
        let top = rect.top + (rect.height - height) as i32;
        draw_footer(
            painter,
            Rect {
                top,
                height,
                ..rect
            },
            view.total,
        );
    }
}

impl Painter<'_> {
    /// Строка файла: значок, имя с набранным, место перехода, каталог.
    fn file_row(&mut self, style: RowBackground, row: &FoundFileRow) {
        let scale = self.style.scale;
        let text = self.style.theme.text;
        let Rect { top, height, .. } = style.rect;
        let faint = self.row(style).faint;
        let (icon, color) = self.file_icon(row.name, faint);
        let x = self.row_icon(
            icon,
            (style.rect.left + self.scaled(8.0), top, height),
            color,
        );
        let edge = style.rect.right() - self.scaled(8.0);
        let y = scale.centered(Face::Plain, top, height);
        let name = self.fonts.fit(Face::Plain, row.name, edge - x, scale);
        self.out.text(&name, (x, y), text);
        self.underline(Face::Plain, (name.text(), row.letters), (x, y));
        let mut from = x + name.width();
        if let Some(place) = row.position {
            let at = match place.column {
                0 => format!(":{}", place.line + 1),
                column => format!(":{}:{}", place.line + 1, column + 1),
            };
            from += self.write(Face::Plain, &at, (from, y), faint);
        }
        let from = from + self.scaled(8.0);
        let dir = self
            .fonts
            .fit_start(Face::Small, row.dir, edge - from, scale);
        let at = (from, scale.centered(Face::Small, top, height));
        self.out.text(&dir, at, faint);
    }
}
