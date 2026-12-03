//! Предпросмотр CSV справа от текста: таблица, строки вровень со строками текста, первая
//! строка - закреплённая шапка.

use std::path::PathBuf;

use pepe_core::Editor;

use super::{Area, Canvas, Painter, blend, chrome::label, draw, line_height};
use crate::syntax::Class;

/// По скольким первым строкам считаются ширины колонок.
const SAMPLE: usize = 2000;
/// Ширина колонки в знаках: не уже и не шире.
const NARROW: usize = 3;
const WIDE: usize = 40;

/// Разметка таблицы для файла и номера его текста: разделитель и ширины колонок в знаках.
#[derive(Default)]
pub struct Table {
    key: Option<(PathBuf, u64)>,
    separator: char,
    widths: Vec<usize>,
}

/// Таблица ли файл: CSV или TSV по расширению.
pub fn is_table(path: &std::path::Path) -> bool {
    (path.extension().and_then(|extension| extension.to_str()))
        .is_some_and(|extension| ["csv", "tsv"].contains(&extension.to_ascii_lowercase().as_str()))
}

/// Разделитель колонок: самый частый вне кавычек знак из `,`, `;`, табуляции и `|` в строке.
fn separator(line: &str) -> char {
    let count = |sign: char| {
        let mut quoted = false;
        line.chars()
            .filter(|&other| {
                quoted ^= other == '"';
                !quoted && other == sign
            })
            .count()
    };

    [',', ';', '\t', '|']
        .into_iter()
        .max_by_key(|&sign| count(sign))
        .filter(|&sign| count(sign) > 0)
        .unwrap_or(',')
}

/// Ячейки строки: кавычки вокруг ячейки снимаются, `""` внутри - одна кавычка.
// ponytail: строка файла - строка таблицы; ячейка в кавычках с переводом строки разорвётся.
pub fn cells(line: &str, separator: char) -> Vec<String> {
    let mut cells = vec![String::new()];
    let (mut quoted, mut signs) = (false, line.chars().peekable());
    while let Some(sign) = signs.next() {
        let cell = cells.last_mut().expect("ячеек всегда хотя бы одна");
        match sign {
            '"' if quoted && signs.peek() == Some(&'"') => {
                cell.push('"');
                signs.next();
            }
            '"' => quoted = !quoted,
            _ if sign == separator && !quoted => cells.push(String::new()),
            '\r' if signs.peek().is_none() => {}
            _ => cell.push(sign),
        }
    }

    cells
}

/// Номер колонки, в которой стоит знак `column` строки.
fn column_of(line: &str, separator: char, column: usize) -> usize {
    let mut quoted = false;
    (line.chars().take(column))
        .filter(|&sign| {
            quoted ^= sign == '"';
            !quoted && sign == separator
        })
        .count()
}

impl Painter {
    /// Рисует таблицу файла `editor` в области `canvas`: строка `n` таблицы стоит там же, где
    /// строка `n` текста, шапка - сверху поверх; строка курсора выделена, таблица сдвинута
    /// вбок так, чтобы колонка курсора была видна.
    pub fn table(&mut self, canvas: &mut Canvas, scale: f32, editor: &Editor) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        canvas.fill(0.0, scale.max(1.0), 0, height, theme.shown);
        let buffer = editor.buffer();
        let line_text = |index: usize| buffer.line(index, 0..buffer.line_len(index)).to_string();
        let key = (buffer.path().to_owned(), buffer.revision());
        if self.table.key.as_ref() != Some(&key) {
            let separator = separator(&line_text(0));
            let mut widths: Vec<usize> = Vec::new();
            for index in 0..buffer.line_count().min(SAMPLE) {
                for (column, cell) in cells(&line_text(index), separator).iter().enumerate() {
                    let size = cell.chars().count().clamp(NARROW, WIDE);
                    match widths.get_mut(column) {
                        Some(width) => *width = (*width).max(size),
                        None => widths.push(size),
                    }
                }
            }
            self.table = Table {
                key: Some(key),
                separator,
                widths,
            };
        }
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let separator = self.table.separator;
        // Первая колонка слева - та, после которой колонка курсора помещается целиком.
        let cursor = editor.cursor();
        let wanted = column_of(&line_text(cursor.line), separator, cursor.column);
        let room = (width as f32 / cell) as usize;
        let mut first = 0;
        let span = |from: usize, to: usize, widths: &[usize]| {
            widths[from..=to.min(widths.len().saturating_sub(1))]
                .iter()
                .map(|width| width + 2)
                .sum::<usize>()
        };
        while first < wanted
            && !self.table.widths.is_empty()
            && span(first, wanted, &self.table.widths) > room
        {
            first += 1;
        }
        let widths = self.table.widths.clone();
        let top = editor.top();
        let offset = (top * line as f64).round() as i64;
        let rows = height.div_ceil(line) + 1;
        let start = (top.floor() as usize).max(1);
        let numeric = theme.syntax[Class::of("constant.numeric").map_or(0, Class::index)];
        let mut row = |canvas: &mut Canvas, index: usize, y: i32, header: bool| {
            if header {
                canvas.fill(0.0, width as f32, y, line, theme.shown);
            } else if index == cursor.line {
                canvas.fill(0.0, width as f32, y, line, theme.selection);
            } else if index.is_multiple_of(2) {
                canvas.fill(
                    0.0,
                    width as f32,
                    y,
                    line,
                    blend(theme.background, theme.shown, 90),
                );
            }
            let mut x = cell;
            for (column, text) in cells(&line_text(index), separator)
                .iter()
                .enumerate()
                .skip(first)
            {
                let size = widths.get(column).copied().unwrap_or(NARROW);
                if x >= width as f32 {
                    break;
                }
                let shown: String = match text.chars().count() > size {
                    true => text.chars().take(size - 1).chain(['…']).collect(),
                    false => text.clone(),
                };
                // Числа - вправо и цветом чисел, как в таблицах.
                let number = !header && !text.is_empty() && text.trim().parse::<f64>().is_ok();
                let laid = label(&mut self.labels, &mut self.fonts, shown, scale);
                let at = match number {
                    true => x + size as f32 * cell - laid.width,
                    false => x,
                };
                let color = match (header, number) {
                    (true, _) => theme.syntax[Class::Keyword.index()],
                    (_, true) => numeric,
                    _ => theme.text,
                };
                draw(
                    canvas,
                    &mut self.fonts,
                    &mut self.glyphs,
                    laid,
                    at,
                    y,
                    color,
                );
                x += (size + 2) as f32 * cell;
                let rule = x - cell;
                canvas.fill(rule, rule + scale.max(1.0), y, line, theme.shown);
            }
        };
        for index in start..(start + rows).min(buffer.line_count()) {
            let y = (index as i64 * line as i64 - offset) as i32;
            if y + line as i32 <= line as i32 {
                continue;
            }
            row(canvas, index, y, false);
        }
        // Шапка - первая строка файла, закреплена сверху.
        if buffer.line_count() > 0 {
            row(canvas, 0, 0, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_drawn_without_panic() {
        let text = "id;имя;сумма\n1;\"Иванов; И.\";10.5\n2;Петров;7\n\n3\n";
        let editor = crate::paint::tests::editor("data.csv", text);
        let mut painter = Painter::new();
        let mut pixels = vec![0; 300 * 200];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 300);
        painter.table(&mut canvas, 1.0, &editor);
        assert_eq!(painter.table.separator, ';');
        assert_eq!(painter.table.widths, [3, 10, 5]);
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
    }

    #[test]
    fn cells_respect_quotes_and_separator_is_guessed() {
        assert_eq!(
            cells("a,\"b,c\",\"d \"\"e\"\"\"", ','),
            ["a", "b,c", "d \"e\""]
        );
        assert_eq!(cells("a;b\r", ';'), ["a", "b"]);
        assert_eq!(separator("id;name;\"x,y\""), ';');
        assert_eq!(separator("a\tb\tc"), '\t');
        assert_eq!(separator("одно"), ',');
        assert_eq!(column_of("a,\"b,c\",d", ',', 8), 2);
    }
}
