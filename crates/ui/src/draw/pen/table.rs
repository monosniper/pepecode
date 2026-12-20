//! Предпросмотр CSV справа от текста: отдельный остров с таблицей - колонка номеров, волосяная
//! сетка, первая строка - закреплённая шапка; прокрутка идёт за текстом.

use super::Pen;
use crate::{
    draw::base::{
        size,
        viewers::table::{CARET_BAR, CELL_PAD, ISLAND_PAD, ISLAND_RADIUS, ROW, column_of},
    },
    draw::{Area, Face},
    syntax::Class,
    table::{NARROW, Shape, cells},
};

/// Текст под таблицей: строки, ряды экрана, курсор и прокрутка.
pub struct TableText<'a> {
    pub shape: &'a Shape,
    /// Строк в тексте.
    pub lines: usize,
    /// Текст строки.
    pub line: &'a dyn Fn(usize) -> String,
    /// Рядов в тексте.
    pub rows: usize,
    /// Строка, которая начинается в ряду; продолжение перенесённой строки - `None`.
    pub first: &'a dyn Fn(usize) -> Option<usize>,
    /// Строка и символ курсора.
    pub cursor: (usize, usize),
    /// Верх текста в рядах.
    pub top: f64,
}

impl Pen<'_> {
    /// Остров таблицы в месте `room` на раме: ряд `n` таблицы - ряд текста `n`; шапка сверху
    /// поверх; слева колонка номеров строк на `inset`, строка курсора выделена, таблица сдвинута
    /// вбок так, чтобы колонка курсора была видна.
    pub fn table(&mut self, (width, height): (usize, usize), text: &TableText) {
        let theme = self.look.theme;
        let scale = self.look.scale.ui;
        self.out.fill((0.0, width as f32), 0, height, theme.chrome);
        let radius = ISLAND_RADIUS * scale;
        let whole = (0.0, width as f32);
        self.out.round(whole, (0, height), radius, theme.background);
        // Таблица в волосяной рамке с полем `ISLAND_PAD` от края острова.
        let (pad, hair) = (size(ISLAND_PAD, scale), size(1.0, scale));
        let inner = (
            width.saturating_sub(2 * (pad + hair)),
            height.saturating_sub(2 * (pad + hair)),
        );
        let (left, top) = (pad + hair, pad + hair);
        let edges = (left as f32, (left + inner.0) as f32);
        let (l, r) = edges;
        self.out
            .fill((l - 1.0, r + 1.0), top as i32 - 1, inner.1 + 2, theme.hair);
        self.out.fill(edges, top as i32, inner.1, theme.background);
        let area = Area {
            left,
            top,
            width: inner.0,
            height: inner.1,
        };
        self.part(area, |pen| pen.table_rows(inner, text));
    }

    fn table_rows(&mut self, (width, height): (usize, usize), text: &TableText) {
        let theme = self.look.theme;
        let scale = self.look.scale.ui;
        let (cell, line) = (self.width(Face::Mono, "0"), size(ROW, scale));
        let digits = text.lines.max(1).ilog10() as usize + 1;
        let numbers = digits as f32 * cell + 2.0 * CELL_PAD * scale;
        let Shape { separator, widths } = text.shape;
        let separator = *separator;
        // Первая колонка слева - та, после которой колонка курсора помещается целиком.
        let (cursor, column) = text.cursor;
        let wanted = match cursor < text.lines {
            true => column_of(&(text.line)(cursor), separator, column),
            false => 0,
        };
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
        let offset = (text.top * line as f64).round() as i64;
        let rows = height.div_ceil(line) + 1;
        self.out.fill((0.0, numbers), 0, height, theme.inset);
        // Видимые ряды, как у текста: свёрнутые строки пропущены.
        let start = (text.top.floor() as usize).max(1);
        for row in start..(start + rows).min(text.rows) {
            let y = (row as i64 * line as i64 - offset) as i32;
            if y <= 0 {
                continue;
            }
            // Перенесённая строка - строкой таблицы в своём первом ряду.
            let Some(index) = (text.first)(row) else {
                continue;
            };
            let shown = (text.line)(index);
            let at = (text.shape, first, numbers);
            self.table_row((width, cell), (&shown, index, y), at, cursor);
        }
        // Шапка - первая строка файла, закреплена сверху.
        if text.lines > 0 {
            let header = (text.line)(0);
            let at = (text.shape, first, numbers);
            self.table_row((width, cell), (&header, 0, 0), at, usize::MAX);
        }
        let hair = size(1.0, scale);
        self.out
            .fill((numbers, numbers + hair as f32), 0, height, theme.hair);
    }

    /// Строка таблицы `index` с текстом `text` и верхом `y`, с колонки `first` правее колонки
    /// номеров шириной `numbers`: строка `0` - шапка (`ui-label`, без номера), строка курсора
    /// `cursor` - на `current` с чертой `accent` слева. Ячейки - `code-small`, числа вправо
    /// и цветом чисел.
    fn table_row(
        &mut self,
        (width, cell): (usize, f32),
        (text, index, y): (&str, usize, i32),
        (shape, first, numbers): (&Shape, usize, f32),
        cursor: usize,
    ) {
        let theme = self.look.theme;
        let scale = self.look.scale;
        let width = width as f32;
        let line = size(ROW, scale.ui);
        let hair = size(1.0, scale.ui);
        let header = index == 0;
        let pad = CELL_PAD * scale.ui;
        let fill = match () {
            _ if header => Some(theme.background),
            _ if index == cursor => Some(theme.current),
            _ => None,
        };
        if let Some(fill) = fill {
            self.out.fill((0.0, width), y, line, fill);
        }
        let (numbers_fill, number_color) = match index == cursor {
            true => (theme.current, theme.accent),
            false => (theme.inset, theme.dim),
        };
        self.out.fill((0.0, numbers), y, line, numbers_fill);
        if index == cursor {
            let bar = size(CARET_BAR, scale.ui) as f32;
            self.out.fill((0.0, bar), y, line, theme.accent);
        }
        if !header {
            let number = index.to_string();
            let wide = self.width(Face::Small, &number);
            let at = (numbers - pad - wide, scale.centered(Face::Small, y, line));
            self.write(Face::Small, &number, at, number_color);
        }
        let below = y + line as i32 - hair as i32;
        self.out.fill((numbers, width), below, hair, theme.hair);
        let face = if header { Face::Label } else { Face::Mono };
        let text_top = scale.centered(face, y, line);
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
                true => x + size_of as f32 * cell - self.width(face, &shown),
                false => x,
            };
            let color = match (header, number) {
                (true, _) => theme.muted,
                (_, true) => theme.syntax[Class::NUMBER.index()],
                _ => theme.text,
            };
            self.write(face, &shown, (at, text_top), color);
            x += size_of as f32 * cell + 2.0 * pad;
            let rule = x - pad;
            self.out
                .fill((rule, rule + hair as f32), y, line, theme.hair);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{draw::base::tests::editor, draw::pen::tests::same_in};

    #[test]
    fn table_is_drawn_as_by_the_painter() {
        let text = "id;имя;сумма\n1;\"Иванов; И.\";10.5\n2;Петров;7\n\n3\n4;очень длинное имя;1\n";
        let shape = Shape {
            separator: ';',
            widths: vec![3, 10, 5],
        };
        for (top, line) in [(0.0, 0), (2.0, 2), (0.0, 5)] {
            let mut text_editor = editor("data.csv", text);
            text_editor.apply(pepe_core::Command::Scroll(top));
            let cursor = pepe_core::Cursor { line, column: 3 };
            text_editor.apply(pepe_core::Command::Place {
                cursor,
                select: false,
            });
            let buffer = text_editor.buffer();
            let lines = |index: usize| buffer.line(index, 0..buffer.line_len(index)).to_string();
            let first = |row: usize| {
                let index = text_editor.line_at(row);
                (text_editor.row_of(index) == row).then_some(index)
            };
            let cursor = text_editor.cursor();
            let sheet = TableText {
                shape: &shape,
                lines: buffer.line_count(),
                line: &lines,
                rows: text_editor.rows(),
                first: &first,
                cursor: (cursor.line, cursor.column),
                top: text_editor.top(),
            };
            same_in(
                (300, 200),
                |painter, canvas, ui| painter.table(canvas, ui, &text_editor, &shape),
                |pen| pen.table((300, 200), &sheet),
            );
        }
    }
}
