//! Предпросмотр CSV справа от текста: отдельный остров с таблицей - колонка номеров,
//! волосяная сетка, строки 24, первая строка - закреплённая шапка; прокрутка идёт за текстом.

use pepe_core::Editor;

use crate::draw::base::{
    Face, Painter,
    kit::{Area, Canvas},
    size,
};
use crate::{
    syntax::Class,
    table::{NARROW, Shape, cells},
};

/// Номер колонки, в которой стоит знак `column` строки.
pub(crate) fn column_of(line: &str, separator: char, column: usize) -> usize {
    let mut quoted = false;
    (line.chars().take(column))
        .filter(|&sign| {
            quoted ^= sign == '"';
            !quoted && sign == separator
        })
        .count()
}

/// Поля ячейки и колонки номеров строк по бокам, в пикселях при масштабе 1.
pub(crate) const CELL_PAD: f32 = 8.0;
/// Черта строки курсора у левого края.
pub(crate) const CARET_BAR: f32 = 2.0;
/// Строка таблицы (`size-row`), скругление острова (`radius-xl`) и поле таблицы в нём.
pub(crate) const ROW: f32 = 24.0;
pub(crate) const ISLAND_RADIUS: f32 = 12.0;
pub(crate) const ISLAND_PAD: f32 = 6.0;

impl Painter {
    /// Рисует остров таблицы файла `editor` в области `island` (на раме): ряд `n` таблицы -
    /// строка текста `n`, прокрутка - строками текста; шапка сверху поверх; слева колонка
    /// номеров строк на `inset`, между ячейками волосяные черты, строка курсора выделена,
    /// таблица сдвинута вбок так, чтобы колонка курсора была видна.
    pub fn table(&mut self, island: &mut Canvas, scale: f32, editor: &Editor, shape: &Shape) {
        let theme = self.theme;
        let Area { width, height, .. } = island.area;
        island.fill(0.0, width as f32, 0, height, theme.chrome);
        let radius = ISLAND_RADIUS * scale;
        island.round((0.0, width as f32), 0, height, radius, theme.background);
        // Таблица в волосяной рамке с полем `ISLAND_PAD` от края острова.
        let (pad, hair) = (size(ISLAND_PAD, scale), size(1.0, scale));
        let inner = (
            width.saturating_sub(2 * (pad + hair)),
            height.saturating_sub(2 * (pad + hair)),
        );
        let (left, top) = (pad + hair, pad + hair);
        let edges = (left as f32, (left + inner.0) as f32);
        island.framed(edges, top as i32, inner.1, theme.hair, theme.background);
        let mut canvas = island.part(left, top, inner.0, inner.1);
        let canvas = &mut canvas;
        let Area { width, height, .. } = canvas.area;
        let buffer = editor.buffer();
        let line_text = |index: usize| buffer.line(index, 0..buffer.line_len(index)).to_string();
        let (cell, line) = (self.measure(Face::Mono, "0", scale), size(ROW, scale));
        let digits = buffer.line_count().max(1).ilog10() as usize + 1;
        let numbers = digits as f32 * cell + 2.0 * CELL_PAD * scale;
        let Shape { separator, widths } = shape;
        let separator = *separator;
        // Первая колонка слева - та, после которой колонка курсора помещается целиком.
        let cursor = editor.cursor();
        let wanted = column_of(&line_text(cursor.line), separator, cursor.column);
        let pad = 2.0 * CELL_PAD * scale / cell;
        let room = ((width as f32 - numbers) / cell) as usize;
        let mut first = 0;
        let span = |from: usize, to: usize, widths: &[usize]| {
            widths[from..=to.min(widths.len().saturating_sub(1))]
                .iter()
                .map(|width| *width as f32 + pad)
                .sum::<f32>() as usize
        };
        while first < wanted && !widths.is_empty() && span(first, wanted, widths) > room {
            first += 1;
        }
        let top = editor.top();
        let offset = (top * line as f64).round() as i64;
        let rows = height.div_ceil(line) + 1;
        canvas.fill(0.0, numbers, 0, height, theme.inset);
        let hair = size(1.0, scale);
        // Видимые ряды, как у текста: свёрнутые строки пропущены.
        let start = (top.floor() as usize).max(1);
        for row in start..(start + rows).min(editor.rows()) {
            let y = (row as i64 * line as i64 - offset) as i32;
            if y <= 0 {
                continue;
            }
            let index = editor.line_at(row);
            // Перенесённая строка - строкой таблицы в своём первом ряду.
            if editor.row_of(index) != row {
                continue;
            }
            let text = line_text(index);
            self.table_row(
                canvas,
                scale,
                (&text, index, y),
                (shape, first, numbers),
                cursor.line,
            );
        }
        // Шапка - первая строка файла, закреплена сверху.
        if buffer.line_count() > 0 {
            let header = line_text(0);
            let at = (shape, first, numbers);
            self.table_row(canvas, scale, (&header, 0, 0), at, usize::MAX);
        }
        canvas.fill(numbers, numbers + hair as f32, 0, height, theme.hair);
    }

    /// Строка таблицы `index` с текстом `text` и верхом `y`, с колонки `first` правее колонки
    /// номеров шириной `numbers`: строка `0` - шапка (`ui-label`, без номера), строка курсора
    /// `cursor` - на `current` с чертой `accent` слева. Ячейки - `code-small`, числа вправо
    /// и цветом чисел.
    fn table_row(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (text, index, y): (&str, usize, i32),
        (shape, first, numbers): (&Shape, usize, f32),
        cursor: usize,
    ) {
        let theme = self.theme;
        let width = canvas.area.width as f32;
        let (cell, line) = (self.measure(Face::Mono, "0", scale), size(ROW, scale));
        let hair = size(1.0, scale);
        let header = index == 0;
        let pad = CELL_PAD * scale;
        let fill = match () {
            _ if header => Some(theme.background),
            _ if index == cursor => Some(theme.current),
            _ => None,
        };
        if let Some(fill) = fill {
            canvas.fill(0.0, width, y, line, fill);
        }
        let (numbers_fill, number_color) = match index == cursor {
            true => (theme.current, theme.accent),
            false => (theme.inset, theme.dim),
        };
        canvas.fill(0.0, numbers, y, line, numbers_fill);
        if index == cursor {
            canvas.fill(0.0, size(CARET_BAR, scale) as f32, y, line, theme.accent);
        }
        if !header {
            let number = index.to_string();
            let wide = self.measure(Face::Small, &number, scale);
            let at = (numbers - pad - wide, Face::Small.centered(y, line, scale));
            self.write(canvas, scale, Face::Small, &number, at, number_color);
        }
        canvas.fill(
            numbers,
            width,
            y + line as i32 - hair as i32,
            hair,
            theme.hair,
        );
        let face = if header { Face::Label } else { Face::Mono };
        let text_top = face.centered(y, line, scale);
        let mut x = numbers + pad;
        for (column, value) in cells(text, shape.separator).iter().enumerate().skip(first) {
            if x >= width {
                break;
            }
            let size_of = shape.widths.get(column).copied().unwrap_or(NARROW);
            let shown: String = match value.chars().count() > size_of {
                true => value.chars().take(size_of - 1).chain(['…']).collect(),
                false => value.clone(),
            };
            let number = !header && !value.is_empty() && value.trim().parse::<f64>().is_ok();
            let at = match number {
                true => x + size_of as f32 * cell - self.measure(face, &shown, scale),
                false => x,
            };
            let color = match (header, number) {
                (true, _) => theme.muted,
                (_, true) => theme.syntax[Class::NUMBER.index()],
                _ => theme.text,
            };
            self.write(canvas, scale, face, &shown, (at, text_top), color);
            x += size_of as f32 * cell + 2.0 * pad;
            let rule = x - pad;
            canvas.fill(rule, rule + hair as f32, y, line, theme.hair);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_drawn_without_panic() {
        let text = "id;имя;сумма\n1;\"Иванов; И.\";10.5\n2;Петров;7\n\n3\n";
        let editor = crate::draw::base::tests::editor("data.csv", text);
        let mut painter = Painter::new();
        let mut pixels = vec![0; 300 * 200];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, 300);
        let shape = Shape {
            separator: ';',
            widths: vec![3, 10, 5],
        };
        painter.table(&mut canvas, 1.0, &editor, &shape);
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
    }

    #[test]
    fn column_counts_separators_outside_quotes() {
        assert_eq!(column_of("a,\"b,c\",d", ',', 8), 2);
    }
}
