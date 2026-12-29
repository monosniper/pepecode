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
    /// `None` - в низкой области места подвалу нет.
    footer: Option<Rect>,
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
        let footer_height = scale.size(LIST_FOOTER_HEIGHT);
        let body_height = header_height + 2 * padding + visible_count * row_pitch;
        let has_footer = top + body_height + footer_height <= area.height;
        let rect = Rect {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: top as i32,
            width,
            height: body_height + if has_footer { footer_height } else { 0 },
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
            footer: has_footer.then_some(Rect {
                top: rect.top + body_height as i32,
                height: footer_height,
                ..rect
            }),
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
        let scale = painter.style.scale;
        let rect = self.rect;
        painter.float(rect, FloatingShape::Dialog);
        let padding = painter.scaled(6.0);
        let (top, title_height) = (
            rect.top + padding as i32,
            scale.size(NAME_ROW) - padding as usize,
        );
        let title_left = rect.left + padding + painter.scaled(8.0);
        let title_edges = (title_left, rect.right() - padding);
        painter.window_title(
            (Face::Label, t(view.title), view.action),
            (title_edges, top, title_height),
            painter.scaled(10.0),
        );
        painter.query_bar(self.field(painter), (Icon::Search, ""), view.input);
        let row_edges = (
            rect.left + painter.scaled(4.0),
            rect.right() - painter.scaled(4.0),
        );
        self.list.viewport(painter, self.area_width, |painter| {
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
        if let Some(footer) = self.footer {
            draw_footer(painter, footer, view.total);
        }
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
        let position_label = row
            .position
            .map_or(String::new(), |position| match position.column {
                0 => format!(":{}", position.line + 1),
                column => format!(":{}:{}", position.line + 1, column + 1),
            });
        let name_width = right - name_left - self.width(Face::Plain, &position_label);
        let name = self.fonts.fit(Face::Plain, row.name, name_width, scale);
        self.out.text(&name, (name_left, name_top), text);
        self.underline(
            Face::Plain,
            (name.text(), row.name, row.letters),
            (name_left, name_top),
        );
        let position_left = name_left + name.width();
        let position_width = self.write(
            Face::Plain,
            &position_label,
            (position_left, name_top),
            faint,
        );
        let next_left = position_left + position_width + self.scaled(8.0);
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
            (name.text(), row.name, row.letters),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts, Item};

    const ROW: Rect = Rect {
        left: 100.0,
        top: 40,
        width: 400.0,
        height: 36,
    };

    /// Левый край значка и надписи строки символа: текст, левый и правый края.
    fn drawn_texts(row: &FoundSymbolRow) -> (f32, Vec<(String, f32, f32)>) {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let background = RowBackground {
            rect: ROW,
            mark: row_state(false),
            hovered: false,
            surface: Surface::Raised,
        };
        let mut painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        painter.symbol_row(background, row);
        let mut icons = out.items().iter().filter_map(|item| match item {
            Item::Icon { at, .. } => Some(at.0),
            _ => None,
        });
        let icon_left = icons.next().unwrap();
        let texts = out.texts().into_iter();
        let texts = texts.filter(|it| !it.text.is_empty());

        (
            icon_left,
            texts
                .map(|it| (it.text.to_owned(), it.left, it.left + it.width))
                .collect(),
        )
    }

    fn symbol<'a>(name: &'a str, container: &'a str, place: &'a str) -> FoundSymbolRow<'a> {
        FoundSymbolRow {
            icon: Icon::Class,
            class: None,
            name,
            letters: &[],
            container,
            place,
            depth: 0,
        }
    }

    #[test]
    fn symbol_row_goes_from_the_icon_to_the_file_at_the_right_edge() {
        let (icon_left, texts) = drawn_texts(&symbol("Runner", "process", "src/run.rs"));
        assert_eq!(icon_left, ROW.left + 8.0);
        let [name, container, place] = &texts[..] else {
            panic!("{texts:?}");
        };
        assert_eq!((&*name.0, name.1), ("Runner", icon_left + 16.0 + 8.0));
        assert_eq!((&*container.0, container.1), ("process", name.2 + 8.0));
        assert_eq!(place.0, "src/run.rs");
        assert!((place.2 - (ROW.right() - 8.0)).abs() < 0.01, "{place:?}");
        // Вложенный символ отступает на ширину значка за каждый уровень.
        let nested = FoundSymbolRow {
            depth: 2,
            ..symbol("Runner", "", "")
        };
        assert_eq!(drawn_texts(&nested).0, icon_left + 2.0 * SYMBOL_INDENT);
    }

    #[test]
    fn long_file_name_leaves_room_for_the_position() {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let mut painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let background = RowBackground {
            rect: ROW,
            mark: row_state(false),
            hovered: false,
            surface: Surface::Raised,
        };
        let position = pepe_core::TextPosition {
            line: 1233,
            column: 56,
        };
        painter.file_row(
            background,
            &FoundFileRow {
                path: std::path::Path::new(""),
                name: &"abcdefghij".repeat(10),
                dir: "src",
                letters: &[],
                position: Some(position),
            },
        );
        let texts = out.texts();
        assert!(texts.iter().any(|it| it.text == ":1234:57"));
        for text in texts.iter().filter(|it| !it.text.is_empty()) {
            assert!(
                text.left + text.width <= ROW.right() - 8.0 + 0.01,
                "{text:?}"
            );
        }
    }

    /// Длинные контейнер и путь делят место поровну, путь обрезается слева, а без пути контейнеру
    /// достаётся всё.
    #[test]
    fn long_texts_of_a_symbol_row_do_not_meet() {
        let long = "abcdefghij".repeat(10);
        let (_, texts) = drawn_texts(&symbol("run", &long, &long));
        let [name, container, place] = &texts[..] else {
            panic!("{texts:?}");
        };
        let right = ROW.right() - 8.0;
        let middle = (name.2 + 8.0 + right) / 2.0;
        let is_near = |edge: f32, expected: f32| edge <= expected + 0.01 && edge > expected - 16.0;
        assert!(is_near(container.2, middle), "{container:?} {middle}");
        assert!(container.0.ends_with('…') && place.0.starts_with('…'));
        assert!(place.1 >= container.2 + 8.0 - 0.01 && place.1 < container.2 + 24.0);
        assert!((place.2 - right).abs() < 0.01);
        let (_, texts) = drawn_texts(&symbol("run", &long, ""));
        assert!(is_near(texts[1].2, right), "{:?}", texts[1]);
        // Имя длиннее строки обрезано её краем.
        let (_, texts) = drawn_texts(&symbol(&long, "", ""));
        assert!(is_near(texts[0].2, right), "{:?}", texts[0]);
    }
}
