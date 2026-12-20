//! Окна поиска посреди редактора: поиск файла по имени - строка запроса и список; поиск по
//! проекту - `grep`.

use crate::draw::base::{
    Face, Painter, Rect,
    kit::{
        Area, Canvas, Elevation, FOOT, FieldSpot, Frame, Icon, Layer, ListRow, ListSurface, Mark,
        Role, Target, list_part, visible_rows,
    },
    size,
};
use crate::text::{Text, t};

pub(crate) mod grep;
mod grep_head;

pub use grep::{GrepRow, GrepView, grep_rows};

/// Окно поиска файла при масштабе 1 (`pc-pal`): ширина, отступ сверху, верхняя строка, строка
/// запроса, отступ списка, строка списка и промежуток между строками, наибольшее число строк.
pub(crate) const FILES_WIDTH: f32 = 720.0;
pub(crate) const FILES_TOP: f32 = 16.0;
pub(crate) const NAME_ROW: f32 = 30.0;
pub(crate) const QUERY: f32 = 44.0;
pub(crate) const LIST_PAD: f32 = 4.0;
pub(crate) const TALL: f32 = 36.0;
pub(crate) const ROW_GAP: f32 = 1.0;
const FILES_ROWS: usize = 10;

/// Сколько строк из `count` видно в окне поиска файла посреди области высотой `height`.
pub fn files_rows(scale: f32, height: usize, count: usize) -> usize {
    let pitch = size(TALL + ROW_GAP, scale);
    let top = size(FILES_TOP, scale);
    let fixed = size(NAME_ROW, scale) + size(QUERY, scale) + 2 * size(LIST_PAD, scale);
    let room = height.saturating_sub(fixed + size(FOOT, scale) + 2 * top);

    count.clamp(1, (room / pitch).clamp(1, FILES_ROWS))
}

/// Строка списка поиска файла: путь (по нему цвет имени), имя, каталог, номера символов
/// набранного в имени и место перехода в файле.
pub struct FileRow<'a> {
    pub path: &'a std::path::Path,
    pub name: &'a str,
    pub dir: &'a str,
    pub letters: &'a [usize],
    pub place: Option<pepe_core::Cursor>,
}

/// Окно поиска файла для отрисовки.
pub struct FilesView<'a, 'r> {
    pub input: crate::draw::base::Input<'a>,
    /// Строк в списке; строку по номеру даёт `row_at`, спрашиваются только видимые.
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> FileRow<'r>,
    /// Верх списка в строках, дробный: список едет плавно.
    pub top: f64,
    pub picked: usize,
    /// Надпись на месте пустого списка и сводка в подвале справа.
    pub empty: &'a str,
    pub total: &'a str,
}

/// Место окна поиска файла.
struct FilesFrame {
    rect: Rect,
    field: (f32, f32),
    list: i32,
    shown: usize,
    foot: Rect,
}

impl Painter {
    /// Место окна поиска файла со списком из `count` строк в редакторе `area`.
    fn files_frame(&mut self, scale: f32, area: Area, count: usize) -> FilesFrame {
        let pitch = size(TALL + ROW_GAP, scale);
        let top = size(FILES_TOP, scale) as i32;
        let fixed = size(NAME_ROW, scale) + size(QUERY, scale) + 2 * size(LIST_PAD, scale);
        let foot = size(FOOT, scale);
        let shown = files_rows(scale, area.height, count);
        let width = (FILES_WIDTH * scale).min(area.width.saturating_sub(2 * top as usize) as f32);
        let height = fixed + shown * pitch + foot;
        let left = ((area.width as f32 - width) / 2.0).max(0.0);
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        let query = top + size(NAME_ROW, scale) as i32;
        let field_left = left + 40.0 * scale;
        let field = (
            field_left,
            (rect.right() - 16.0 * scale - field_left).max(0.0),
        );
        let list = query + (size(QUERY, scale) + size(LIST_PAD, scale)) as i32;

        FilesFrame {
            rect,
            field,
            list,
            shown,
            foot: Rect {
                top: top + (height - foot) as i32,
                height: foot,
                ..rect
            },
        }
    }

    /// Поле запроса окна поиска файла (`compact`, со списком из `count` строк) или поиска по
    /// проекту в редакторе `area`.
    fn finder_field(
        &mut self,
        scale: f32,
        (area, compact, count): (Area, bool, usize),
    ) -> FieldSpot {
        match compact {
            true => {
                let frame = self.files_frame(scale, area, count);
                FieldSpot {
                    rect: Rect {
                        top: frame.rect.top + size(NAME_ROW, scale) as i32,
                        height: size(QUERY, scale),
                        ..frame.rect
                    },
                    text: frame.field,
                    face: Face::Query,
                    frame: None,
                }
            }
            false => {
                let frame = self.grep_frame(scale, area);
                FieldSpot {
                    rect: frame.field,
                    text: frame.text,
                    face: Face::Plain,
                    frame: Some(Frame {
                        radius: 6.0,
                        under: self.theme.raised,
                    }),
                }
            }
        }
    }

    /// Рисует окно поиска файла `view`.
    /// В карте попаданий: строки - `Target::Line` (`Item`); окошко закрывает свою площадь.
    pub fn files(&mut self, canvas: &mut Canvas, scale: f32, view: FilesView) {
        let theme = self.theme;
        let frame = self.files_frame(scale, canvas.area, view.count);
        let rect = frame.rect;
        let canvas = &mut canvas.above(Layer::Modal);
        self.float(canvas, scale, rect, Elevation::High);
        // Верхняя строка: название окна и его клавиша.
        let pad = 6.0 * scale;
        let name_top = rect.top + pad as i32;
        let name_row = size(NAME_ROW, scale) - pad as usize;
        let x = rect.left + pad + 8.0 * scale;
        let top = Face::Label.centered(name_top, name_row, scale);
        let wrote = self.write(
            canvas,
            scale,
            Face::Label,
            t(Text::FindFile),
            (x, top),
            theme.text,
        );
        let at = x + wrote + 10.0 * scale;
        self.kbd(
            canvas,
            scale,
            crate::keys::Act::FindFile,
            (at, name_top, name_row),
            None,
        );
        let spot = self.finder_field(scale, (canvas.area, true, view.count));
        self.query_bar(canvas, scale, spot, (Icon::Search, ""), view.input);
        // Список.
        let pitch = size(TALL + ROW_GAP, scale);
        let tall = size(TALL, scale);
        let sides = (rect.left + 4.0 * scale, rect.right() - 4.0 * scale);
        let list = &mut list_part(canvas, frame.list, frame.shown * pitch);
        if view.count == 0 {
            self.list_empty(
                list,
                scale,
                ((rect.left, rect.right()), 0, tall),
                view.empty,
            );
        }
        for (index, y) in visible_rows(view.top, pitch, frame.shown * pitch, view.count) {
            let row = (view.row_at)(index);
            let hit = Rect {
                top: y,
                height: pitch,
                ..rect
            };
            let fill = Rect {
                left: sides.0,
                top: y,
                width: sides.1 - sides.0,
                height: tall,
            };
            let mark = match index == view.picked {
                true => Mark::Picked,
                false => Mark::Plain,
            };
            let ink = self.list_row(
                list,
                scale,
                ListRow {
                    hit,
                    fill,
                    target: Target::Line(index),
                    role: Role::Item,
                    mark,
                    under: ListSurface::Raised,
                },
            );
            let faint = ink.faint;
            let (sign, color) = self.file_sign(row.name, faint);
            let x = self.row_icon(list, scale, sign, (sides.0 + 8.0 * scale, y, tall), color);
            let top = Face::Plain.centered(y, tall, scale);
            let room = sides.1 - 8.0 * scale - x;
            let name = self.fit(Face::Plain, row.name, room, scale);
            let color = self.name_color(row.path, false, theme.text);
            let wrote = self.write(list, scale, Face::Plain, &*name, (x, top), color);
            self.underline(list, scale, Face::Plain, (&name, row.letters), (x, top));
            let mut from = x + wrote;
            if let Some(place) = row.place {
                let at = match place.column {
                    0 => format!(":{}", place.line + 1),
                    column => format!(":{}:{}", place.line + 1, column + 1),
                };
                from += self.write(list, scale, Face::Plain, &at, (from, top), faint);
            }
            let from = from + 8.0 * scale;
            let dir = self.fit_start(Face::Small, row.dir, sides.1 - 8.0 * scale - from, scale);
            let top = Face::Small.centered(y, tall, scale);
            self.write(list, scale, Face::Small, &*dir, (from, top), faint);
        }
        self.list_foot(
            canvas,
            scale,
            frame.foot,
            &[
                (crate::keys::Act::ListAccept, t(Text::Open)),
                (crate::keys::Act::ListOpenAside, t(Text::InOtherPane)),
            ],
            view.total,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::base::kit::Zone;
    use grep::ROW;

    #[test]
    fn finder_rows_are_hit_where_they_are_drawn_and_the_window_covers_the_editor() {
        let mut painter = Painter::new();
        let (width, height) = (1300, 800);
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let mut pixels = vec![0; width * height];
        let input = crate::draw::base::Input {
            text: "",
            caret: Some(0),
            selection: None,
        };
        let row = |_| GrepRow::File {
            path: std::path::Path::new("/p/src/a.rs"),
            name: "a.rs",
            dir: "src",
            count: 1,
            checked: Some(true),
        };
        let mut grep = |painter: &mut Painter| {
            let view = GrepView {
                input,
                replace: Some(input),
                on_replace: false,
                switches: [false; 3],
                bad: false,
                focus: true,
                count: 100,
                row_at: &row,
                top: 0.0,
                picked: 0,
                status: "",
                empty: "",
                guess: None,
                more: "",
                place: None,
            };
            painter.begin();
            let mut canvas = Canvas::new(&mut pixels, width, area);
            painter.zone(&canvas, Zone::Pane, Role::Text);
            painter.grep(&mut canvas, 1.0, view);
        };
        let frame = painter.grep_frame(1.0, area);
        let line = ROW as f64;
        let list = f64::from(frame.list.top) + f64::from(LIST_PAD);
        let x = f64::from(frame.list.left) + 50.0;
        let at =
            |painter: &Painter, (x, y): (f64, f64)| painter.hits().at((x, y)).map(|hit| hit.target);
        grep(&mut painter);
        assert_eq!(at(&painter, (x, list + 0.5 * line)), Some(Target::Line(0)));
        // При замене у строки файла - флажок, в шапке - поле замены рядом с полем запроса.
        let check = (f64::from(frame.list.left) + 14.0, list + 1.5 * line);
        assert_eq!(at(&painter, check), Some(Target::Check(1)));
        let (query, replace) = (
            painter.field_spot(0).unwrap(),
            painter.field_spot(1).unwrap(),
        );
        assert!(query.rect.right() < replace.rect.left);
        assert_eq!(query.rect.top, replace.rect.top);
        assert_eq!(at(&painter, (x, list + 1.5 * line)), Some(Target::Line(1)));
        // Шапка - поверхность окна; мимо окна затемнённый редактор не наводится, но остаётся
        // частью окна под указателем.
        let head = (x, f64::from(frame.rect.top) + 5.0);
        assert_eq!(at(&painter, head), Some(Target::Zone(Zone::Float)));
        assert_eq!(at(&painter, (1.0, list)), Some(Target::Nothing));
        assert_eq!(painter.hits().zone((1.0, list)), Some(Zone::Pane));
        assert_eq!(
            painter.hits().at((x, list)).map(|hit| hit.layer),
            Some(Layer::Modal)
        );
        // Окно поиска файла: строки по 36 с промежутком 1.
        let file = |_| FileRow {
            path: std::path::Path::new("/p/src/a.rs"),
            name: "a.rs",
            dir: "src",
            letters: &[],
            place: None,
        };
        let view = FilesView {
            input,
            count: 3,
            row_at: &file,
            top: 0.0,
            picked: 0,
            empty: "",
            total: "",
        };
        painter.begin();
        painter.files(&mut Canvas::new(&mut pixels, width, area), 1.0, view);
        let files = painter.files_frame(1.0, area, 3);
        assert_eq!(files.shown, 3);
        let y = f64::from(files.list) + 37.0 * 1.5;
        let x = f64::from(files.rect.left) + 50.0;
        assert_eq!(at(&painter, (x, y)), Some(Target::Line(1)));
    }
}
