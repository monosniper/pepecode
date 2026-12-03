//! Окошко поиска по проекту посреди редактора: строка ввода, список найденных строк
//! и предпросмотр файла выбранной строки.

use super::{
    Area, Canvas, Hover, Painter, blend, chrome::label, draw, draw_tinted, icons, line_height,
    shape, text_height,
};
use crate::syntax::Colors;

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
    pub name: &'a str,
    pub place: String,
}

/// Предпросмотр: строки файла, их цвета, строка с найденным и где в ней найденное.
pub struct Preview<'a> {
    pub lines: &'a [String],
    pub colors: Option<&'a Colors>,
    pub line: usize,
    pub found: (usize, usize),
    /// Сдвиг колесом от места, где строка с найденным стоит в трети сверху, в строках.
    pub shift: isize,
    /// Первый видимый символ строк, заданный колесом вбок; `None` - сдвиг к найденному.
    pub left: Option<usize>,
}

/// Где стоит окошко: левый край, верх, ширина, сколько строк у списка и у предпросмотра.
pub struct Frame {
    pub left: f32,
    pub top: i32,
    pub width: f32,
    pub rows: usize,
    pub preview: usize,
}

impl Painter {
    /// Место окошка в редакторе `area`.
    pub fn finder_frame(&mut self, scale: f32, area: Area) -> Frame {
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let columns = ((area.width as f32 / cell) as usize)
            .saturating_sub(4)
            .min(WIDTH);
        let width = columns as f32 * cell;
        let lines = text_height(area.height, scale) / line;
        let body = lines.saturating_sub(2 * MARGIN + HEAD + 1);
        let rows = ((body as f32 * LIST_SHARE) as usize)
            .max(3)
            .min(body.max(1));
        let preview = body.saturating_sub(rows + 1);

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

    /// Стоит ли точка `point` редактора над предпросмотром.
    pub fn over_preview(&mut self, point: (f64, f64), scale: f32, area: Area) -> bool {
        let frame = self.finder_frame(scale, area);
        let line = line_height(scale) as f64;
        let top = f64::from(frame.top) + (HEAD + frame.rows + 1) as f64 * line;
        let left = f64::from(frame.left);

        frame.preview > 0
            && point.0 >= left
            && point.0 < left + f64::from(frame.width)
            && point.1 >= top
            && point.1 < top + frame.preview as f64 * line
    }

    /// Строка списка (её номер среди видимых) под точкой `point` редактора; `None` - мимо
    /// окошка, `Some(None)` - в окошке, но не на строке списка.
    pub fn finder_at(
        &mut self,
        point: (f64, f64),
        scale: f32,
        area: Area,
    ) -> Option<Option<usize>> {
        let frame = self.finder_frame(scale, area);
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
        let row = ((point.1 - top) / line) as usize;

        Some(row.checked_sub(HEAD).filter(|&row| row < frame.rows))
    }

    /// Рисует окошко: `title` и `status` в заголовке, набранное `text`, строки `rows` начиная
    /// с `top`, выбранная `picked`, и предпросмотр её файла.
    #[allow(clippy::too_many_arguments)]
    pub fn finder(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (title, status): (&str, &str),
        text: &str,
        rows: &[Row],
        (top, picked): (usize, usize),
        preview: Option<Preview>,
    ) {
        let theme = self.theme;
        let frame = self.finder_frame(scale, canvas.area);
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let (left, right) = (frame.left, frame.left + frame.width);
        let height = Self::finder_height(&frame) * line;
        canvas.fill(
            left - 1.0,
            right + 1.0,
            frame.top - 1,
            height + 2,
            theme.dim,
        );
        canvas.fill(left, right, frame.top, height, theme.chrome);
        let y = |row: usize| frame.top + (row * line) as i32;
        let x = left + cell;
        // Заголовок и состояние поиска справа.
        let laid = label(&mut self.labels, &mut self.fonts, title, scale);
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            x,
            y(0),
            theme.text,
        );
        let laid = label(&mut self.labels, &mut self.fonts, status, scale);
        let aside = right - laid.width - cell;
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            aside,
            y(0),
            theme.dim,
        );
        // Строка ввода с курсором в конце.
        let field = (x - cell / 2.0, right - cell / 2.0);
        canvas.round(field, y(1), line, 4.0 * scale, theme.background);
        let laid = label(&mut self.labels, &mut self.fonts, text, scale);
        let caret = x + laid.width;
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            x,
            y(1),
            theme.text,
        );
        canvas.fill(caret, caret + scale.max(1.0), y(1), line, theme.cursor);
        // Пустой список: на его месте состояние поиска ("ищу…", "ничего не найдено").
        if rows.is_empty() && !status.is_empty() {
            let laid = label(&mut self.labels, &mut self.fonts, status, scale);
            let middle = left + (frame.width - laid.width) / 2.0;
            let row = y(HEAD + frame.rows / 2);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                middle,
                row,
                theme.dim,
            );
        }
        for (place, row) in rows.iter().skip(top).take(frame.rows).enumerate() {
            let (index, top) = (top + place, y(HEAD + place));
            if index == picked {
                canvas.fill(left, right, top, line, theme.selection);
            } else if self.hover == Hover::Line(index) {
                let lit = blend(theme.chrome, theme.selection, 110);
                canvas.fill(left, right, top, line, lit);
            }
            // Справа значок типа файла и подпись места, текст строки - сколько влезет левее.
            let laid = label(&mut self.labels, &mut self.fonts, row.place.as_str(), scale);
            let file = right - laid.width - cell;
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                file,
                top,
                theme.dim,
            );
            let (sign, tint) = icons::file(row.name);
            let sign_at = file - 3.0 * cell;
            self.sign(canvas, scale, sign, sign_at, top, tint.unwrap_or(theme.dim));
            let room = (((sign_at - x) / cell) as usize).saturating_sub(1);
            // Найденное правее края: строка сдвинута влево, чтобы оно было видно.
            let skip = skip(row.found, room);
            let shown: String = row.text.chars().skip(skip).take(room).collect();
            let (from, to) = (row.found.0 - skip, (row.found.1 - skip).min(room));
            if to > from {
                let (from, to) = (x + from as f32 * cell, x + to as f32 * cell);
                canvas.fill(from, to, top, line, theme.found);
            }
            let laid = shape(&mut self.fonts, &shown, scale);
            let tint = Some((row.colors, byte(row.text, skip), &theme.syntax));
            let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
            draw_tinted(canvas, fonts, glyphs, &laid, (x, top), theme.text, tint);
        }
        let Some(preview) = preview.filter(|_| frame.preview > 0) else {
            return;
        };
        // Черта между списком и предпросмотром.
        let rule = y(HEAD + frame.rows) + line as i32 / 2;
        canvas.fill(left, right, rule, scale.max(1.0) as usize, theme.shown);
        let first = HEAD + frame.rows + 1;
        // Строка с найденным - в трети предпросмотра сверху.
        let start = preview_start(&frame, &preview);
        let (digits, _) = preview_room(&frame, cell, preview.lines.len());
        let code = x + (digits + 2) as f32 * cell;
        // Все строки предпросмотра сдвинуты одинаково: столбцы остаются друг под другом.
        let (auto, most) = self.preview_left(scale, canvas.area, &preview);
        let skip = preview.left.map_or(auto, |left| left.min(most.max(auto)));
        let room = preview_room(&frame, cell, preview.lines.len()).1;
        for row in 0..frame.preview {
            let (index, top) = (start + row, y(first + row));
            let Some(source) = preview.lines.get(index) else {
                break;
            };
            if index == preview.line {
                canvas.fill(left, right, top, line, theme.shown);
                let (from, to) = (preview.found.0 - skip, (preview.found.1 - skip).min(room));
                if to > from {
                    let (from, to) = (code + from as f32 * cell, code + to as f32 * cell);
                    canvas.fill(from, to, top, line, theme.found);
                }
            }
            let number = format!("{:>digits$}", index + 1);
            let laid = label(&mut self.labels, &mut self.fonts, number, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                x,
                top,
                theme.dim,
            );
            // Строка обрезана по краю окошка; участки цветов считаются в байтах от её начала.
            let shown: String = source.chars().skip(skip).take(room).collect();
            let laid = shape(&mut self.fonts, &shown, scale);
            let spans = preview.colors.and_then(|colors| colors.get(index));
            let tint = spans.map(|spans| (&spans[..], byte(source, skip), &theme.syntax));
            let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
            draw_tinted(canvas, fonts, glyphs, &laid, (code, top), theme.text, tint);
        }
    }
}

/// Первая показанная строка предпросмотра: строка с найденным в трети сверху, сдвинутая
/// колесом, не дальше начала и конца файла.
fn preview_start(frame: &Frame, preview: &Preview) -> usize {
    let last = preview.lines.len().saturating_sub(frame.preview) as isize;
    let start = preview.line as isize - (frame.preview / 3) as isize + preview.shift;

    start.clamp(0, last.max(0)) as usize
}

/// Ширина колонки номеров и сколько символов строки помещается в предпросмотре файла из
/// `lines` строк.
fn preview_room(frame: &Frame, cell: f32, lines: usize) -> (usize, usize) {
    let digits = lines.max(1).to_string().len();
    let code = (digits + 3) as f32 * cell;

    (
        digits,
        ((frame.width - cell - code) / cell).max(0.0) as usize,
    )
}

impl Painter {
    /// Первый видимый символ строк предпросмотра файла из `lines` строк, когда он сдвинут
    /// к найденному `found`.
    /// Сдвиг строк предпросмотра вбок: с каким первым символом они показаны сами (к найденному)
    /// и наибольший сдвиг, при котором самая длинная из видимых строк ещё не ушла за край.
    pub fn preview_left(&mut self, scale: f32, area: Area, preview: &Preview) -> (usize, usize) {
        let frame = self.finder_frame(scale, area);
        let (_, room) = preview_room(&frame, self.cell_width(scale), preview.lines.len());
        let start = preview_start(&frame, preview);
        let widest = (preview.lines.iter().skip(start).take(frame.preview))
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);

        (skip(preview.found, room), widest.saturating_sub(room))
    }
}

/// Сколько символов строки пропустить слева, чтобы найденное `found` поместилось в `room`
/// ячеек вместе с десятком символов после него; начало найденного не пропускается.
fn skip(found: (usize, usize), room: usize) -> usize {
    if found.1 <= room {
        return 0;
    }

    (found.1 + 10).saturating_sub(room).min(found.0)
}

/// Байт, с которого начинается символ номер `index` строки `text`.
fn byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_match_shifts_the_line_into_view() {
        assert_eq!(skip((5, 10), 80), 0);
        assert_eq!(skip((100, 110), 80), 40);
        // Найденное длиннее места: видно его начало.
        assert_eq!(skip((100, 300), 80), 100);
        assert_eq!(byte("аб", 1), 2);
    }
}
