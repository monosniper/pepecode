//! Окошко поиска по имени: поле запроса и список найденных файлов или символов.

use super::{
    super::{FindSpot, LIST_FOOTER_HEIGHT, Painter, RowBackground, Surface, visible_rows},
    FinderSpot, ListArea, draw_footer, row_state,
};
use crate::{
    draw::{
        Face, FieldLayout, FloatingShape, Icon, PixelRect, Rect,
        parts::finder::{
            FILE_ROW, FILES_TOP, FILES_WIDTH, FoundFileRow, FoundSymbolRow, LIST_PAD, NAME_ROW,
            NameFinderView, NameRow, QUERY, ROW_GAP, files_rows,
        },
    },
    text::t,
};

/// Раскладка окошка поиска по имени. Места отсчитываются от угла области редактора.
pub struct NameFinderLayout {
    pub rect: Rect,
    field: (f32, f32),
    pub list: ListArea,
    area_width: usize,
}

impl NameFinderLayout {
    /// Раскладывает окошко посередине области `area`; в списке `count` строк.
    pub fn new(painter: &Painter, area: PixelRect, count: usize) -> Self {
        let scale = painter.style.scale;
        let row_pitch = scale.size(FILE_ROW + ROW_GAP);
        let top = scale.size(FILES_TOP);
        let header_height = scale.size(NAME_ROW) + scale.size(QUERY);
        let visible_count = files_rows(scale.ui, area.height, count);
        let max_width = area.width.saturating_sub(2 * top) as f32;
        let width = painter.scaled(FILES_WIDTH).min(max_width);
        let padding = scale.size(LIST_PAD);
        let rect = Rect {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: top as i32,
            width,
            height: header_height
                + 2 * padding
                + visible_count * row_pitch
                + scale.size(LIST_FOOTER_HEIGHT),
        };
        let field_left = rect.left + painter.scaled(40.0);

        NameFinderLayout {
            rect,
            field: (
                field_left,
                (rect.right() - painter.scaled(16.0) - field_left).max(0.0),
            ),
            list: ListArea {
                top: rect.top + (header_height + padding) as i32,
                row: row_pitch,
                height: visible_count * row_pitch,
            },
            area_width: area.width,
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

    /// Что под точкой. `top` - верх списка из `count` строк.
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

    pub fn paint(&self, painter: &mut Painter, view: &NameFinderView, hovered: Option<FinderSpot>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let rect = self.rect;
        painter.float(rect, FloatingShape::Dialog);
        let padding = painter.scaled(6.0);
        let (top, title_height) = (
            rect.top + padding as i32,
            scale.size(NAME_ROW) - padding as usize,
        );
        let title_left = rect.left + padding + painter.scaled(8.0);
        let title_place = (title_left, scale.centered(Face::Label, top, title_height));
        let title_width = painter.write(Face::Label, t(view.title), title_place, theme.text);
        painter.kbd(
            view.action,
            (
                title_left + title_width + painter.scaled(10.0),
                top,
                title_height,
            ),
            None,
        );
        painter.query_bar(self.field(painter), (Icon::Search, ""), view.input);
        let row_edges = (
            rect.left + painter.scaled(4.0),
            rect.right() - painter.scaled(4.0),
        );
        self.list.part(painter, self.area_width, |painter| {
            if view.count == 0 {
                let edges = (rect.left, rect.right());
                painter.list_empty((edges, 0, scale.size(FILE_ROW)), view.empty);
            }
            let ListArea {
                row: row_height,
                height,
                ..
            } = self.list;
            for (index, row_top) in visible_rows(view.top, row_height, height, view.count) {
                let background = RowBackground {
                    rect: Rect {
                        left: row_edges.0,
                        top: row_top,
                        width: row_edges.1 - row_edges.0,
                        height: scale.size(FILE_ROW),
                    },
                    mark: row_state(index == view.selected),
                    hovered: hovered == Some(FinderSpot::Line(index)),
                    surface: Surface::Raised,
                };
                match (view.row_at)(index) {
                    NameRow::File(row) => painter.file_row(background, &row),
                    NameRow::Symbol(row) => painter.symbol_row(background, &row),
                }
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
    /// Рисует строку файла: значок, имя с подчёркнутыми набранными символами, место перехода и
    /// каталог.
    fn file_row(&mut self, background: RowBackground, row: &FoundFileRow) {
        let scale = self.style.scale;
        let text = self.style.theme.text;
        let Rect { top, height, .. } = background.rect;
        let faint = self.row(background).faint;
        let (icon, color) = self.file_icon(row.name, faint);
        let name_left = self.row_icon(
            icon,
            (background.rect.left + self.scaled(8.0), top, height),
            color,
        );
        let right = background.rect.right() - self.scaled(8.0);
        let name_top = scale.centered(Face::Plain, top, height);
        let name = self
            .fonts
            .fit(Face::Plain, row.name, right - name_left, scale);
        self.out.text(&name, (name_left, name_top), text);
        self.underline(
            Face::Plain,
            (name.text(), row.letters),
            (name_left, name_top),
        );
        let mut next_left = name_left + name.width();
        if let Some(position) = row.position {
            let position_label = match position.column {
                0 => format!(":{}", position.line + 1),
                column => format!(":{}:{}", position.line + 1, column + 1),
            };
            next_left += self.write(Face::Plain, &position_label, (next_left, name_top), faint);
        }
        let next_left = next_left + self.scaled(8.0);
        let dir = self
            .fonts
            .fit_start(Face::Small, row.dir, right - next_left, scale);
        let dir_place = (next_left, scale.centered(Face::Small, top, height));
        self.out.text(&dir, dir_place, faint);
    }

    /// Рисует строку символа: значок вида, имя с подчёркнутыми набранными символами, за ним
    /// контейнер, а у правого края - файл.
    fn symbol_row(&mut self, background: RowBackground, row: &FoundSymbolRow) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let Rect { top, height, .. } = background.rect;
        let faint = self.row(background).faint;
        let icon_left = background.rect.left + self.scaled(8.0 + SYMBOL_INDENT * row.depth as f32);
        let color = row.class.map_or(faint, |class| theme.syntax[class.index()]);
        let name_left = self.row_icon(row.icon, (icon_left, top, height), color);
        let right = background.rect.right() - self.scaled(8.0);
        let name_top = scale.centered(Face::Plain, top, height);
        let name = self
            .fonts
            .fit(Face::Plain, row.name, right - name_left, scale);
        self.out.text(&name, (name_left, name_top), theme.text);
        self.underline(
            Face::Plain,
            (name.text(), row.letters),
            (name_left, name_top),
        );
        let gap = self.scaled(8.0);
        let after_name = name_left + name.width() + gap;
        // Контейнеру достаётся не больше половины места за именем, если за ним ещё стоит файл.
        let share = if row.place.is_empty() { 1.0 } else { 0.5 };
        let small_top = scale.centered(Face::Small, top, height);
        let container_width = ((right - after_name) * share).max(0.0);
        let container = self
            .fonts
            .fit(Face::Small, row.container, container_width, scale);
        self.out.text(&container, (after_name, small_top), faint);
        let place_width = right - after_name - container.width() - gap;
        let place = self
            .fonts
            .fit_start(Face::Small, row.place, place_width.max(0.0), scale);
        self.row_aside((Face::Small, place.text()), (right, top, height), faint);
    }
}

/// Отступ вложенного символа на каждый уровень.
const SYMBOL_INDENT: f32 = 16.0;
