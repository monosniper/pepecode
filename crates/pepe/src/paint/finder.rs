//! Окошко поиска по проекту посреди редактора: строка ввода, список найденных строк
//! и предпросмотр файла выбранной строки.

use super::{
    Area, Canvas, Hover, Painter, blend, draw_tinted, icons, labels::label, line_height,
    text_height,
};

/// Наибольшая ширина окошка в ячейках и поля окошка от краёв редактора в строках.
const WIDTH: usize = 120;
const MARGIN: usize = 2;
/// Строки над списком: заголовок, строка ввода, промежуток.
const HEAD: usize = 3;
/// Доля строк окошка под списком; остальное - предпросмотр и черта между ними.
const LIST_SHARE: f32 = 0.4;

/// Строка списка: найденный текст, где в нём найденное (в символах), имя файла и подпись места.
pub struct Row<'a> {
    pub text: &'a str,
    /// Цвета подсветки синтаксиса текста: участки в байтах.
    pub colors: &'a [crate::syntax::Span],
    pub found: (usize, usize),
    /// Ещё подсвеченные участки текста, номера символов: куски найденного по имени.
    pub pieces: &'a [(usize, usize)],
    pub name: &'a str,
    pub place: &'a str,
}

/// Где стоит окошко: левый край, верх, ширина, сколько строк у списка и у предпросмотра.
pub struct Frame {
    pub left: f32,
    pub top: i32,
    pub width: f32,
    pub rows: usize,
    pub preview: usize,
}

/// Окошко поиска для отрисовки.
pub struct FinderView<'a, 'r> {
    /// Заголовок и состояние поиска справа от него.
    pub title: &'a str,
    pub status: &'a str,
    pub input: super::Input<'a>,
    /// Строк в списке; строку по номеру даёт `row_at`, спрашиваются только видимые.
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> Row<'r>,
    /// Верх списка в строках, дробный: список едет плавно.
    pub top: f64,
    pub picked: usize,
    /// Без предпросмотра файла выбранной строки.
    pub compact: bool,
}

impl Painter {
    /// Место окошка в редакторе `area`; `compact` - окошко без предпросмотра (поиск файла и
    /// символа).
    pub fn finder_frame(&mut self, scale: f32, area: Area, compact: bool) -> Frame {
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let columns = ((area.width as f32 / cell) as usize)
            .saturating_sub(4)
            .min(WIDTH);
        let width = columns as f32 * cell;
        let lines = text_height(area.height, scale) / line;
        let body = lines.saturating_sub(2 * MARGIN + HEAD + 1);
        // Окошко без предпросмотра (поиск файла и символа) - весь его рост под список, но не
        // выше 20 строк.
        let rows = match compact {
            true => body.clamp(1, 20),
            false => ((body as f32 * LIST_SHARE) as usize)
                .max(3)
                .min(body.max(1)),
        };
        let preview = if compact {
            0
        } else {
            body.saturating_sub(rows + 1)
        };

        Frame {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: (MARGIN * line) as i32,
            width,
            rows,
            preview,
        }
    }

    fn finder_height(frame: &Frame) -> usize {
        let preview = if frame.preview > 0 {
            frame.preview + 1
        } else {
            0
        };

        HEAD + frame.rows + preview + 1
    }

    /// Стоит ли точка `point` редактора над предпросмотром окошка поиска по проекту.
    pub fn over_preview(&mut self, point: (f64, f64), scale: f32, area: Area) -> bool {
        let frame = self.finder_frame(scale, area, false);
        let line = line_height(scale) as f64;
        let top = f64::from(frame.top) + (HEAD + frame.rows + 1) as f64 * line;
        let left = f64::from(frame.left);

        frame.preview > 0
            && point.0 >= left
            && point.0 < left + f64::from(frame.width)
            && point.1 >= top
            && point.1 < top + frame.preview as f64 * line
    }

    /// Символ строки ввода окошка под точкой `point`; `None` - мимо строки ввода.
    pub fn finder_input(
        &mut self,
        point: (f64, f64),
        scale: f32,
        (area, compact): (Area, bool),
        input: super::Input,
    ) -> Option<usize> {
        let frame = self.finder_frame(scale, area, compact);
        let (cell, line) = (self.cell_width(scale), line_height(scale) as f64);
        let top = f64::from(frame.top) + line;
        let (x, right) = (frame.left + cell, frame.left + frame.width);
        let inside = point.1 >= top
            && point.1 < top + line
            && point.0 >= f64::from(frame.left)
            && point.0 < f64::from(right);
        let room = ((right - cell - x) / cell) as usize;

        inside.then(|| super::input_at(input, point.0, x, room, cell))
    }

    /// Строка списка (её номер среди видимых) под точкой `point` редактора; `None` - мимо
    /// окошка, `Some(None)` - в окошке, но не на строке списка.
    pub fn finder_at(
        &mut self,
        point: (f64, f64),
        scale: f32,
        (area, compact): (Area, bool),
        scrolled: f64,
    ) -> Option<Option<usize>> {
        let frame = self.finder_frame(scale, area, compact);
        let line = line_height(scale) as f64;
        let (left, top) = (f64::from(frame.left), f64::from(frame.top));
        let height = Self::finder_height(&frame) as f64 * line;
        let inside = point.0 >= left
            && point.0 < left + f64::from(frame.width)
            && point.1 >= top
            && point.1 < top + height;
        if !inside {
            return None;
        }
        let row = ((point.1 - f64::from(frame.top)) / line) as usize;
        let list = point.1 - f64::from(frame.top) - (HEAD as f64) * line;

        Some((row >= HEAD && row < HEAD + frame.rows).then(|| (list / line + scrolled) as usize))
    }

    /// Рисует окошко `view`.
    pub fn finder(&mut self, canvas: &mut Canvas, scale: f32, view: FinderView) {
        let FinderView {
            title,
            status,
            input,
            count,
            row_at,
            top,
            picked,
            compact,
        } = view;
        let theme = self.theme;
        let frame = self.finder_frame(scale, canvas.area, compact);
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let (left, right) = (frame.left, frame.left + frame.width);
        let height = Self::finder_height(&frame) * line;
        canvas.framed((left, right), frame.top, height, theme.dim, theme.chrome);
        let y = |row: usize| frame.top + (row * line) as i32;
        let x = left + cell;
        // Заголовок и состояние поиска справа.
        self.write(canvas, scale, title, (x, y(0)), theme.text);
        let width = self.measure(status, scale);
        let aside = right - width - cell;
        self.write(canvas, scale, status, (aside, y(0)), theme.dim);
        let field = (x - cell / 2.0, right - cell / 2.0);
        canvas.round(field, y(1), line, 4.0 * scale, theme.background);
        let room = ((right - cell - x) / cell) as usize;
        self.input(canvas, scale, (x, y(1)), room, input);
        // Пустой список: на его месте состояние поиска ("ищу…", "ничего не найдено").
        if count == 0 && !status.is_empty() {
            let width = self.measure(status, scale);
            let middle = left + (frame.width - width) / 2.0;
            let row = y(HEAD + frame.rows / 2);
            self.write(canvas, scale, status, (middle, row), theme.dim);
        }
        // Строки - в части окошка под строкой ввода: сдвинутая на долю строки за её края
        // не выходит.
        let (first, hidden) = super::rows_from(top, line);
        let hidden = hidden as i32;
        {
            let mut list = canvas.part(
                0,
                y(HEAD).max(0) as usize,
                canvas.area.width,
                frame.rows * line,
            );
            let canvas = &mut list;
            let shown = first.min(count)..(first + frame.rows + 1).min(count);
            for (place, row) in shown.map(row_at).enumerate() {
                let (index, top) = (first + place, (place * line) as i32 - hidden);
                if index == picked {
                    canvas.fill(left, right, top, line, theme.selection);
                } else if self.hover == Hover::Line(index) {
                    let lit = blend(theme.chrome, theme.selection, super::HOVER_ROW);
                    canvas.fill(left, right, top, line, lit);
                }
                // Справа значок типа файла и подпись места, текст строки - сколько влезет левее.
                let width = self.measure(row.place, scale);
                let file = right - width - cell;
                self.write(canvas, scale, row.place, (file, top), theme.dim);
                let (sign, tint) = icons::file(row.name);
                let sign_at = file - 3.0 * cell;
                self.sign(canvas, scale, sign, sign_at, top, tint.unwrap_or(theme.dim));
                let room = (((sign_at - x) / cell) as usize).saturating_sub(1);
                // Найденное правее края: строка сдвинута влево, чтобы оно было видно.
                let skip = skip(row.found, room);
                let shown: String = row.text.chars().skip(skip).take(room).collect();
                let (from, to) = (row.found.0 - skip, (row.found.1 - skip).min(room));
                let pieces = row.pieces.iter().map(|&(from, to)| {
                    (from.saturating_sub(skip), to.saturating_sub(skip).min(room))
                });
                for (from, to) in std::iter::once((from, to)).chain(pieces) {
                    if to > from {
                        let (from, to) = (x + from as f32 * cell, x + to as f32 * cell);
                        canvas.fill(from, to, top, line, theme.found);
                    }
                }
                let tint = Some((
                    row.colors,
                    crate::fuzzy::byte(row.text, skip),
                    &theme.syntax,
                ));
                let laid = label(&mut self.labels, &mut self.fonts, &shown, scale);
                let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
                draw_tinted(canvas, fonts, glyphs, laid, (x, top), theme.text, tint);
            }
        }
        // Черта между списком и предпросмотром.
        if frame.preview > 0 {
            let rule = y(HEAD + frame.rows) + line as i32 / 2;
            canvas.fill(left, right, rule, scale.max(1.0) as usize, theme.shown);
        }
    }

    /// Область предпросмотра окошка поиска по проекту в редакторе `area` (от его левого
    /// верхнего угла) вместе со строкой под ней: её занимает отступ окошка. `None` - места под
    /// предпросмотр нет.
    pub fn peek_area(&mut self, scale: f32, area: Area) -> Option<Area> {
        let frame = self.finder_frame(scale, area, false);
        let line = line_height(scale);
        let top = frame.top as usize + first_row(&frame) * line;

        (frame.preview > 0).then(|| Area {
            left: frame.left as usize,
            top,
            width: frame.width as usize,
            height: (frame.preview + 1) * line,
        })
    }

    /// Рисует в области предпросмотра редактор `editor`: тот же текст, номера строк и курсор
    /// (`caret`), что в основном редакторе.
    pub fn peek(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (editor, decor): (&pepe_core::Editor, &super::Decor),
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
        let line = line_height(scale);
        let mut part = canvas.part(left, top, width, height - line);
        part.fill(0.0, width as f32, 0, height - line, background);
        let mut part = canvas.part(left, top, width, height);
        self.swap_peek();
        self.text(&mut part, scale, editor, decor, caret);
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

/// Строка окошка, с которой начинается предпросмотр.
fn first_row(frame: &Frame) -> usize {
    HEAD + frame.rows + 1
}

/// Сколько символов строки пропустить слева, чтобы найденное `found` поместилось в `room`
/// ячеек вместе с десятком символов после него; начало найденного не пропускается.
fn skip(found: (usize, usize), room: usize) -> usize {
    if found.1 <= room {
        return 0;
    }

    (found.1 + 10).saturating_sub(room).min(found.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_row_follows_the_fractional_scroll() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 1000,
            height: 700,
        };
        let frame = painter.finder_frame(1.0, area, false);
        let line = line_height(1.0) as f64;
        let list = f64::from(frame.top) + HEAD as f64 * line;
        let x = f64::from(frame.left) + 50.0;
        let mut at = |y: f64, top| painter.finder_at((x, list + y), 1.0, (area, false), top);
        assert_eq!(at(0.5 * line, 0.0), Some(Some(0)));
        assert_eq!(at(1.5 * line, 0.0), Some(Some(1)));
        // Прокрутка на 2.5 строки: под той же точкой - строка на 2.5 ниже.
        assert_eq!(at(0.6 * line, 2.5), Some(Some(3)));
        // Строка ввода окошка - в окошке, но не строка списка; мимо окошка - `None`.
        assert_eq!(at(-0.5 * line, 0.0), Some(None));
        assert_eq!(
            painter.finder_at((1.0, list), 1.0, (area, false), 0.0),
            None
        );
    }

    #[test]
    fn far_match_shifts_the_line_into_view() {
        assert_eq!(skip((5, 10), 80), 0);
        assert_eq!(skip((100, 110), 80), 40);
        // Найденное длиннее места: видно его начало.
        assert_eq!(skip((100, 300), 80), 100);
        assert_eq!(crate::fuzzy::byte("аб", 1), 2);
    }
}
