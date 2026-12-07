//! Предпросмотр CSV справа от текста: таблица, строки вровень со строками текста, первая
//! строка - закреплённая шапка.

use pepe_core::Editor;

use super::{Area, Canvas, Face, Painter, blend, line_height};
use crate::{
    preview::{NARROW, Shape, cells},
    syntax::Class,
};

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
    pub fn table(&mut self, canvas: &mut Canvas, scale: f32, editor: &Editor, shape: &Shape) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        canvas.fill(0.0, scale.max(1.0), 0, height, theme.shown);
        let buffer = editor.buffer();
        let line_text = |index: usize| buffer.line(index, 0..buffer.line_len(index)).to_string();
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let Shape { separator, widths } = shape;
        let separator = *separator;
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
        while first < wanted && !widths.is_empty() && span(first, wanted, widths) > room {
            first += 1;
        }
        let top = editor.top();
        let offset = (top * line as f64).round() as i64;
        let rows = height.div_ceil(line) + 1;
        // Видимые ряды, как у текста: свёрнутые строки пропущены.
        let start = (top.floor() as usize).max(1);
        for row in start..(start + rows).min(editor.rows()) {
            let y = (row as i64 * line as i64 - offset) as i32;
            if y <= 0 {
                continue;
            }
            let index = editor.line_at(row);
            let text = line_text(index);
            self.table_row(
                canvas,
                scale,
                (&text, index, y),
                (shape, first),
                cursor.line,
            );
        }
        // Шапка - первая строка файла, закреплена сверху.
        if buffer.line_count() > 0 {
            let header = line_text(0);
            self.table_row(canvas, scale, (&header, 0, 0), (shape, first), usize::MAX);
        }
    }

    /// Строка таблицы `index` с текстом `text` и верхом `y`, с колонки `first`: строка `0` -
    /// шапка, строка курсора `cursor` выделена, чётные - на лёгкой подложке. Числа - вправо
    /// и цветом чисел, как в таблицах.
    fn table_row(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (text, index, y): (&str, usize, i32),
        (shape, first): (&Shape, usize),
        cursor: usize,
    ) {
        let theme = self.theme;
        let width = canvas.area.width as f32;
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let header = index == 0;
        let fill = match () {
            _ if header => Some(theme.shown),
            _ if index == cursor => Some(theme.selection),
            _ if index.is_multiple_of(2) => Some(blend(theme.background, theme.shown, 90)),
            _ => None,
        };
        if let Some(fill) = fill {
            canvas.fill(0.0, width, y, line, fill);
        }
        let mut x = cell;
        for (column, value) in cells(text, shape.separator).iter().enumerate().skip(first) {
            if x >= width {
                break;
            }
            let size = shape.widths.get(column).copied().unwrap_or(NARROW);
            let shown: String = match value.chars().count() > size {
                true => value.chars().take(size - 1).chain(['…']).collect(),
                false => value.clone(),
            };
            let number = !header && !value.is_empty() && value.trim().parse::<f64>().is_ok();
            let at = match number {
                true => x + size as f32 * cell - self.measure(Face::Code, &shown, scale),
                false => x,
            };
            let color = match (header, number) {
                (true, _) => theme.syntax[Class::Keyword.index()],
                (_, true) => theme.syntax[Class::NUMBER.index()],
                _ => theme.text,
            };
            self.write(canvas, scale, Face::Code, &shown, (at, y), color);
            x += (size + 2) as f32 * cell;
            let rule = x - cell;
            canvas.fill(rule, rule + scale.max(1.0), y, line, theme.shown);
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
        let shape = crate::preview::measure(text);
        assert_eq!(shape.separator, ';');
        assert_eq!(shape.widths, [3, 10, 5]);
        painter.table(&mut canvas, 1.0, &editor, &shape);
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
    }

    #[test]
    fn column_counts_separators_outside_quotes() {
        assert_eq!(column_of("a,\"b,c\",d", ',', 8), 2);
    }
}
