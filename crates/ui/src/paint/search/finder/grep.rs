//! Окно поиска по проекту: строка запроса с переключателями (при замене - и поле замены с
//! кнопкой), список найденного по файлам (при замене - с флажками файлов и заменой в строках)
//! и предпросмотр файла выбранной строки.

use std::borrow::Cow;

use super::LIST_PAD;
use crate::paint::search::switches::switches_width;
use crate::paint::{
    Face, Painter, Rect,
    kit::{
        Area, CHECK, Canvas, Elevation, FOOT, Icon, Layer, ListRow, ListSurface, Mark, Role, Size,
        Target, Zone, list_part, visible_rows,
    },
    size,
};
use crate::text::{Phrase, Text, t};

/// Окно поиска по проекту при масштабе 1: наибольшие ширина и высота, поле от краёв области,
/// шапка, поле запроса и полоса вокруг него, ширина списка, строка списка, шапка
/// предпросмотра, колонка номеров строк.
const GREP_WIDTH: f32 = 1160.0;
const GREP_HEIGHT: f32 = 740.0;
const GREP_MARGIN: f32 = 12.0;
pub(super) const HEAD: f32 = 36.0;
const FIELD: f32 = 32.0;
const FIELD_BAND: f32 = 44.0;
const LIST_WIDTH: f32 = 464.0;
pub(super) const ROW: f32 = 24.0;
const PEEK_HEAD: f32 = 32.0;
const NUMBER: f32 = 36.0;

/// Строка списка поиска по проекту.
pub enum GrepRow<'a> {
    /// Файл: путь (по нему цвет имени), имя, каталог, сколько в нём найдено и, при замене,
    /// отмечен ли он к замене.
    File {
        path: &'a std::path::Path,
        name: &'a str,
        dir: &'a str,
        count: usize,
        checked: Option<bool>,
    },
    /// Найденная строка: номер, текст (при замене - с заменой на месте найденного), цвета
    /// подсветки (байты) и найденное или замена (символы).
    Hit {
        line: usize,
        text: Cow<'a, str>,
        colors: Cow<'a, [crate::syntax::Span]>,
        found: (usize, usize),
    },
}

/// Окно поиска по проекту для отрисовки.
pub struct GrepView<'a, 'r> {
    pub input: crate::paint::Input<'a>,
    /// Поле замены, если окно открыто заменой; клавиши у него - `on_replace`.
    pub replace: Option<crate::paint::Input<'a>>,
    pub on_replace: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Ошибка в выражении - красным вместо сводки.
    pub bad: bool,
    /// Клавиши у поля запроса, а не у предпросмотра.
    pub focus: bool,
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> GrepRow<'r>,
    pub top: f64,
    pub picked: usize,
    /// Сводка справа в поле запроса ("13 совпадений · 7 файлов", "ищу…").
    pub status: &'a str,
    /// Надпись на месте пустого списка и близкое имя, которое можно искать вместо набранного.
    pub empty: &'a str,
    pub guess: Option<&'a str>,
    /// Подвал справа: найдено больше показанного.
    pub more: &'a str,
    /// Файл предпросмотра: каталог, имя и номер строки.
    pub place: Option<(&'a str, &'a str, usize)>,
}

/// Строк списка окошка поиска по проекту в области текста высотой `height`.
pub fn grep_rows(scale: f32, height: usize) -> usize {
    let pad = size(LIST_PAD, scale);

    (grep_body(scale, height).saturating_sub(2 * pad) / size(ROW, scale)).max(1)
}

/// Высота тела окошка поиска по проекту (список и предпросмотр) в области высотой `height`.
fn grep_body(scale: f32, height: usize) -> usize {
    let margin = size(GREP_MARGIN, scale);
    let height = size(GREP_HEIGHT, scale).min(height.saturating_sub(2 * margin));
    let taken = size(HEAD, scale) + size(FIELD_BAND, scale) + size(FOOT, scale);

    height.saturating_sub(taken)
}

/// Место окна поиска по проекту.
pub(super) struct GrepFrame {
    pub(super) rect: Rect,
    pub(super) field: Rect,
    /// Левый край и ширина текста поля.
    pub(super) text: (f32, f32),
    pub(super) list: Rect,
    pub(super) rows: usize,
    peek_head: Rect,
    peek: Rect,
    foot: Rect,
}

impl Painter {
    /// Место окна поиска по проекту в редакторе `area`.
    pub(super) fn grep_frame(&mut self, scale: f32, area: Area) -> GrepFrame {
        let margin = size(GREP_MARGIN, scale);
        let width = (GREP_WIDTH * scale).min(area.width.saturating_sub(2 * margin) as f32);
        let height = size(GREP_HEIGHT, scale).min(area.height.saturating_sub(2 * margin));
        let left = ((area.width as f32 - width) / 2.0).max(0.0);
        let top = ((area.height as i32 - height as i32) / 2).max(0);
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        let pad = 12.0 * scale;
        let field_top = top + size(HEAD, scale) as i32;
        // Справа от поля - переключатели.
        let field = Rect {
            left: left + pad,
            top: field_top,
            width: width - 2.0 * pad - switches_width(scale) - 8.0 * scale,
            height: size(FIELD, scale),
        };
        let status = self.measure(
            Face::Small,
            Phrase::MatchesInFiles {
                matches: 99_999,
                more: true,
                files: 9_999,
            }
            .to_string(),
            scale,
        );
        let text_left = field.left + 32.0 * scale;
        let text = (
            text_left,
            (field.right() - status - 20.0 * scale - text_left).max(0.0),
        );
        let body = field_top + size(FIELD_BAND, scale) as i32;
        let foot = size(FOOT, scale);
        let bottom = top + height.saturating_sub(foot) as i32;
        let body_height = grep_body(scale, area.height);
        // На узком окне список - две пятых ширины.
        let list_width = (LIST_WIDTH * scale).min(width * 0.4).max(0.0);
        let list = Rect {
            left,
            top: body,
            width: list_width,
            height: body_height,
        };
        let rows = grep_rows(scale, area.height);
        let peek_left = left + list_width;
        let head = size(PEEK_HEAD, scale).min(body_height);
        let peek_head = Rect {
            left: peek_left,
            top: body,
            width: rect.right() - peek_left,
            height: head,
        };
        let peek = Rect {
            top: body + head as i32,
            height: body_height - head,
            ..peek_head
        };

        GrepFrame {
            rect,
            field,
            text,
            list,
            rows,
            peek_head,
            peek,
            foot: Rect {
                top: bottom,
                height: foot,
                ..rect
            },
        }
    }

    /// Область текста предпросмотра окна поиска по проекту в редакторе `area` (от его левого
    /// верхнего угла). `None` - места под предпросмотр нет.
    pub fn peek_area(&mut self, scale: f32, area: Area) -> Option<Area> {
        let peek = self.grep_frame(scale, area).peek;

        (peek.height >= crate::paint::line_height(scale) && peek.width >= 1.0).then(|| Area {
            left: peek.left as usize,
            top: peek.top.max(0) as usize,
            width: peek.width as usize,
            height: peek.height,
        })
    }

    /// Затемняет всё окно `whole`, кроме окна поиска по проекту в редакторе `pane` (области
    /// внутри `whole`); рисуется после всех частей окна.
    pub fn grep_scrim(&mut self, whole: &mut Canvas, scale: f32, pane: Area) {
        let mut rect = self.grep_frame(scale, pane).rect;
        rect.left += pane.left as f32 - whole.area.left as f32;
        rect.top += pane.top as i32 - whole.area.top as i32;
        self.scrim(whole, scale, Some((rect, Elevation::High)));
    }

    /// Рисует окно поиска по проекту `view`; предпросмотр рисует `peek`, затемнение -
    /// `grep_scrim`.
    /// В карте попаданий: строки - `Target::Line` (`Item`), остальное окно - `Target::Nothing`
    /// (`Area`).
    pub fn grep(&mut self, canvas: &mut Canvas, scale: f32, view: GrepView) {
        let theme = self.theme;
        let frame = self.grep_frame(scale, canvas.area);
        let rect = frame.rect;
        let canvas = &mut canvas.above(Layer::Modal);
        // Затемнённый редактор вокруг окна не наводится; нажатие мимо окна закрывает его и
        // срабатывает как обычное.
        let whole = canvas.whole();
        self.hit(canvas, whole, Target::Nothing, Role::Area);
        self.float(canvas, scale, rect, Elevation::High);
        self.grep_head(canvas, scale, &frame, &view);
        let ring = size(1.0, scale);
        // Тело: черта сверху, список слева, предпросмотр справа.
        let list = frame.list;
        let hair = self.raised_hair();
        canvas.fill(rect.left, rect.right(), list.top, ring, hair);
        let peek_left = frame.peek_head.left;
        canvas.fill(
            peek_left,
            peek_left + ring as f32,
            list.top,
            list.height,
            hair,
        );
        let inset = theme.inset;
        let head = frame.peek_head;
        canvas.fill(
            head.left + ring as f32,
            head.right(),
            head.top + ring as i32,
            head.height,
            inset,
        );
        canvas.fill(
            head.left + ring as f32,
            head.right(),
            head.top + (head.height - ring) as i32,
            ring,
            hair,
        );
        if let Some((dir, name, line)) = view.place {
            let x = head.left + 12.0 * scale;
            let top = Face::Mono.centered(head.top, head.height, scale);
            let mut x = x + self.write(canvas, scale, Face::Mono, dir, (x, top), theme.dim);
            x += self.write(canvas, scale, Face::Mono, name, (x, top), theme.text) + 4.0 * scale;
            let line = format!(":{line}");
            let top = Face::Small.centered(head.top, head.height, scale);
            self.write(canvas, scale, Face::Small, &line, (x, top), theme.dim);
            let note = t(Text::EditsSaveToFile);
            let width = self.measure(Face::Caption, note, scale);
            let top = Face::Caption.centered(head.top, head.height, scale);
            let at = (head.right() - 12.0 * scale - width, top);
            self.write(canvas, scale, Face::Caption, note, at, theme.dim);
        }
        let row = size(ROW, scale);
        let pad = size(LIST_PAD, scale);
        let sides = (list.left + pad as f32, list.right() - pad as f32);
        if view.count == 0 {
            self.grep_empty(
                canvas,
                scale,
                (sides, list.top + pad as i32),
                (view.empty, view.guess),
            );
        }
        let canvas_list = &mut list_part(canvas, list.top + pad as i32, frame.rows * row);
        for (index, y) in visible_rows(view.top, row, frame.rows * row, view.count) {
            let hit = Rect {
                top: y,
                height: row,
                ..list
            };
            let fill = Rect {
                left: sides.0,
                width: sides.1 - sides.0,
                ..hit
            };
            let mark = match index == view.picked {
                true => Mark::Picked,
                false => Mark::Plain,
            };
            let ink = self.list_row(
                canvas_list,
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
            match (view.row_at)(index) {
                GrepRow::File {
                    path,
                    name,
                    dir,
                    count,
                    checked,
                } => {
                    let mut x = sides.0 + 4.0 * scale;
                    // Флажок замены: файл без него не правится.
                    if let Some(on) = checked {
                        let check = size(CHECK, scale);
                        let target = Target::Check(index);
                        let place = Rect {
                            left: x,
                            top: y,
                            width: check as f32 + 4.0 * scale,
                            height: row,
                        };
                        self.hit(canvas_list, place, target, Role::Toggle);
                        let lit = self.hover == target;
                        let top = y + (row as i32 - check as i32) / 2;
                        self.check_box(canvas_list, scale, (x, top), (on, lit), ink.fill);
                        x += check as f32 + 6.0 * scale;
                    }
                    let (sign, color) = self.file_sign(name, faint);
                    let x = self.row_icon(canvas_list, scale, sign, (x, y, row), color);
                    let count = count.to_string();
                    let right = (sides.1 - 8.0 * scale, y, row);
                    let count_at =
                        self.row_aside(canvas_list, scale, (Face::Small, &count), right, faint);
                    let small = Face::Small.centered(y, row, scale);
                    let top = Face::Strong.centered(y, row, scale);
                    let room = count_at - 8.0 * scale - x;
                    let name = self.fit(Face::Strong, name, room, scale);
                    let color = self.name_color(path, false, theme.text);
                    let wrote =
                        self.write(canvas_list, scale, Face::Strong, &*name, (x, top), color);
                    let from = x + wrote + 8.0 * scale;
                    let dir =
                        self.fit_start(Face::Small, dir, count_at - 8.0 * scale - from, scale);
                    self.write(canvas_list, scale, Face::Small, &*dir, (from, small), faint);
                }
                GrepRow::Hit {
                    line,
                    text,
                    colors,
                    found,
                } => {
                    let number = (line + 1).to_string();
                    let width = self.measure(Face::Small, &number, scale);
                    let column = sides.0 + 4.0 * scale + NUMBER * scale;
                    let small = Face::Small.centered(y, row, scale);
                    let at = (column - 12.0 * scale - width, small);
                    self.write(canvas_list, scale, Face::Small, &number, at, faint);
                    let room = sides.1 - 8.0 * scale - column;
                    let top = Face::Mono.centered(y, row, scale);
                    let code = (&*text, &*colors, found);
                    self.code_in_row(canvas_list, scale, code, (column, top), room);
                }
            }
        }
        let aside = view.more;
        self.list_foot(
            canvas,
            scale,
            frame.foot,
            &[
                (crate::keys::Act::ListAccept, t(Text::Open)),
                (crate::keys::Act::ListOpenAside, t(Text::InOtherPane)),
            ],
            aside,
        );
    }

    /// Пустой список поиска по проекту: надпись, а при близком имени - подсказка искать его.
    fn grep_empty(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        ((left, right), top): ((f32, f32), i32),
        (empty, guess): (&str, Option<&str>),
    ) {
        let theme = self.theme;
        let Some(guess) = guess else {
            let place = ((left, right), top, size(ROW, scale));
            self.list_empty(canvas, scale, place, empty);
            return;
        };
        // Подсказка (`pc-pal-hint`): значок, текст, близкое имя и действие.
        let height = size(32.0, scale);
        let place = Rect {
            left,
            top,
            width: right - left,
            height,
        };
        self.hit(canvas, place, Target::Line(0), Role::Item);
        let fill = match self.hover == Target::Line(0) {
            true => self.raised_active(),
            false => self.raised_hover(),
        };
        canvas.round((left, right), top, height, 6.0 * scale, fill);
        let x = left + 12.0 * scale;
        let icon_top = Size::S16.top(top, height, scale);
        self.icons.draw(
            canvas,
            scale,
            Icon::Info,
            Size::S16,
            (x, icon_top),
            theme.dim,
        );
        let caption = Face::Caption.centered(top, height, scale);
        let x = x + 24.0 * scale;
        let x = x + self.write(
            canvas,
            scale,
            Face::Caption,
            t(Text::NothingFoundLooksLike),
            (x, caption),
            theme.muted,
        );
        let mono = Face::Mono.centered(top, height, scale);
        self.write(canvas, scale, Face::Mono, guess, (x, mono), theme.text);
        let action = t(Text::SearchForIt);
        let width = self.measure(Face::Caption, action, scale)
            + self.kbd_width(crate::keys::Act::ListAccept, scale)
            + 6.0 * scale;
        let at = right - 12.0 * scale - width;
        let wrote = self.kbd(
            canvas,
            scale,
            crate::keys::Act::ListAccept,
            (at, top, height),
            None,
        );
        let at = at + wrote + 6.0 * scale;
        self.write(
            canvas,
            scale,
            Face::Caption,
            action,
            (at, caption),
            theme.text,
        );
    }

    /// Рисует в области предпросмотра редактор `editor`: тот же текст, номера строк и курсор
    /// (`caret`), что в основном редакторе.
    /// В карте попаданий: вся область - `Target::Peek` (`Text`), символ под точкой - `peek_locate`.
    pub fn peek(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (editor, decor): (&pepe_core::Editor, &crate::paint::TextDecorations),
        caret: bool,
    ) {
        let Some(Area {
            left,
            top,
            width,
            height,
        }) = self.peek_area(scale, canvas.area)
        else {
            return;
        };
        let background = self.theme.background;
        // Нижние углы предпросмотра - углы окна.
        let mut above = canvas.above(Layer::Modal);
        let mut part = above.part(left, top, width, height);
        part.fill(0.0, width as f32, 0, height, background);
        self.zone(&part, Zone::Pane, Role::Text);
        let whole = Rect {
            left: 0.0,
            top: 0,
            width: width as f32,
            height,
        };
        self.hit(&part, whole, Target::Peek, Role::Text);
        self.swap_peek();
        self.mute = true;
        self.text(&mut part, scale, editor, decor, caret);
        self.mute = false;
        self.swap_peek();
    }

    /// Меняет местами разложенные строки основного редактора и предпросмотра.
    fn swap_peek(&mut self) {
        std::mem::swap(&mut self.rows, &mut self.peek_rows.0);
        std::mem::swap(&mut self.rows_for, &mut self.peek_rows.1);
    }

    /// Место и символ в тексте предпросмотра под точкой `x`, `y` его области высотой `height`.
    pub fn peek_locate(
        &mut self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &pepe_core::Editor,
    ) -> (Option<pepe_core::Cursor>, Option<pepe_core::Cursor>) {
        self.swap_peek();
        let found = (
            self.locate(x, y, height, scale, editor),
            self.cell(x, y, height, scale, editor),
        );
        self.swap_peek();

        found
    }
}

#[cfg(test)]
mod tests {
    use crate::paint::{Area, Painter};

    #[test]
    fn peek_area_of_a_pane_lower_than_the_window_is_none() {
        let mut painter = Painter::new();
        for height in [0, 1, 20, 60] {
            let area = Area {
                left: 0,
                top: 0,
                width: 800,
                height,
            };
            assert!(painter.peek_area(1.0, area).is_none(), "{height}");
        }
    }
}
