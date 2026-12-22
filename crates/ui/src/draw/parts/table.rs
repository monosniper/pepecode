//! Предпросмотр CSV справа от текста: таблица с колонкой номеров, волосяной сеткой и закреплённой
//! шапкой из первой строки. Прокручивается вместе с текстом.

use super::Painter;
use crate::{
    draw::{Face, PixelRect, geom::scaled},
    syntax::HighlightKind,
    table::{NARROW, TableColumns, cells},
};

/// Текст, который показан таблицей: его строки, ряды экрана, курсор и прокрутка.
pub struct TableText<'a> {
    pub shape: &'a TableColumns,
    /// Число строк в тексте.
    pub lines: usize,
    /// Текст строки.
    pub line: &'a dyn Fn(usize) -> String,
    /// Число рядов в тексте.
    pub rows: usize,
    /// Какая строка начинается в ряду; `None` - ряд продолжает перенесённую строку.
    pub first: &'a dyn Fn(usize) -> Option<usize>,
    /// Строка и символ курсора.
    pub position: (usize, usize),
    /// До какого ряда прокручен текст.
    pub top: f64,
}

impl Painter<'_> {
    /// Рисует панель таблицы размера `(width, height)` на фоне окна. Ряд `n` таблицы соответствует
    /// ряду текста `n`. Поверх стоит шапка, слева - колонка номеров строк на `inset`. Строка
    /// курсора выделена, а таблица прокручена вбок так, чтобы была видна колонка курсора.
    pub fn table(&mut self, (width, height): (usize, usize), text: &TableText) {
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        self.out.fill((0.0, width as f32), 0, height, theme.chrome);
        let radius = PANE_RADIUS * scale;
        let panel_edges = (0.0, width as f32);
        self.out
            .round(panel_edges, (0, height), radius, theme.background);
        // Таблица обведена волосяной линией и отстоит от края панели на `PANE_PAD`.
        let (padding, border) = (scaled(PANE_PAD, scale), scaled(1.0, scale));
        let table_size = (
            width.saturating_sub(2 * (padding + border)),
            height.saturating_sub(2 * (padding + border)),
        );
        let (left, top) = (padding + border, padding + border);
        let edges = (left as f32, (left + table_size.0) as f32);
        self.out.fill(
            (edges.0 - 1.0, edges.1 + 1.0),
            top as i32 - 1,
            table_size.1 + 2,
            theme.hair,
        );
        self.out
            .fill(edges, top as i32, table_size.1, theme.background);
        let rect = PixelRect {
            left,
            top,
            width: table_size.0,
            height: table_size.1,
        };
        self.part(rect, |painter| painter.table_rows(table_size, text));
    }

    fn table_rows(&mut self, (width, height): (usize, usize), text: &TableText) {
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        let (cell, row_height) = (self.width(Face::Mono, "0"), scaled(ROW, scale));
        let digits = text.lines.max(1).ilog10() as usize + 1;
        let numbers_width = digits as f32 * cell + 2.0 * CELL_PAD * scale;
        let TableColumns { separator, widths } = text.shape;
        let separator = *separator;
        // Таблица начинается с первой колонки, при которой колонка курсора ещё помещается целиком.
        let (caret_line, column) = text.position;
        let caret_column = match caret_line < text.lines {
            true => column_of(&(text.line)(caret_line), separator, column),
            false => 0,
        };
        let cell_padding = 2.0 * CELL_PAD * scale / cell;
        let visible_cells = ((width as f32 - numbers_width) / cell) as usize;
        let mut first_column = 0;
        let columns_width = |from: usize, to: usize, widths: &[usize]| {
            widths[from..=to.min(widths.len().saturating_sub(1))]
                .iter()
                .map(|width| *width as f32 + cell_padding)
                .sum::<f32>() as usize
        };
        while first_column < caret_column
            && !widths.is_empty()
            && columns_width(first_column, caret_column, widths) > visible_cells
        {
            first_column += 1;
        }
        let offset = (text.top * row_height as f64).round() as i64;
        let rows = height.div_ceil(row_height) + 1;
        self.out.fill((0.0, numbers_width), 0, height, theme.inset);
        // Ряды те же, что у текста: свёрнутые строки в них уже пропущены.
        let first_row = (text.top.floor() as usize).max(1);
        for row in first_row..(first_row + rows).min(text.rows) {
            let row_top = (row as i64 * row_height as i64 - offset) as i32;
            if row_top <= 0 {
                continue;
            }
            // Перенесённая строка текста - одна строка таблицы, она стоит в своём первом ряду.
            let Some(index) = (text.first)(row) else {
                continue;
            };
            let line_text = (text.line)(index);
            let columns = (text.shape, first_column, numbers_width);
            self.table_row(
                (width, cell),
                (&line_text, index, row_top),
                columns,
                caret_line,
            );
        }
        // Шапка - это первая строка файла; она закреплена сверху.
        if text.lines > 0 {
            let header = (text.line)(0);
            let columns = (text.shape, first_column, numbers_width);
            self.table_row((width, cell), (&header, 0, 0), columns, usize::MAX);
        }
        let border = scaled(1.0, scale);
        self.out.fill(
            (numbers_width, numbers_width + border as f32),
            0,
            height,
            theme.hair,
        );
    }

    /// Рисует строку таблицы `index` с текстом `text` и верхом `row_top`. Колонки, начиная с
    /// `first_column`, идут правее колонки номеров шириной `numbers_width`. Строка `0` - шапка
    /// (`ui-label`, без номера). Строка курсора `caret_line` - на `current` с чертой `accent`
    /// слева. Ячейки - `code-small`, числа прижаты вправо и другого цвета.
    fn table_row(
        &mut self,
        (width, cell): (usize, f32),
        (text, index, row_top): (&str, usize, i32),
        (table_columns, first_column, numbers_width): (&TableColumns, usize, f32),
        caret_line: usize,
    ) {
        let theme = self.style.theme;
        let scale = self.style.scale;
        let width = width as f32;
        let row_height = scaled(ROW, scale.ui);
        let border = scaled(1.0, scale.ui);
        let is_header = index == 0;
        let padding = CELL_PAD * scale.ui;
        let fill = match () {
            _ if is_header => Some(theme.background),
            _ if index == caret_line => Some(theme.current),
            _ => None,
        };
        if let Some(fill) = fill {
            self.out.fill((0.0, width), row_top, row_height, fill);
        }
        let (numbers_fill, number_color) = match index == caret_line {
            true => (theme.current, theme.accent),
            false => (theme.inset, theme.dim),
        };
        self.out
            .fill((0.0, numbers_width), row_top, row_height, numbers_fill);
        if index == caret_line {
            let bar_width = scaled(CARET_BAR, scale.ui) as f32;
            self.out
                .fill((0.0, bar_width), row_top, row_height, theme.accent);
        }
        if !is_header {
            let number = index.to_string();
            let number_width = self.width(Face::Small, &number);
            let at = (
                numbers_width - padding - number_width,
                scale.centered(Face::Small, row_top, row_height),
            );
            self.write(Face::Small, &number, at, number_color);
        }
        let border_top = row_top + row_height as i32 - border as i32;
        self.out
            .fill((numbers_width, width), border_top, border, theme.hair);
        let face = if is_header { Face::Label } else { Face::Mono };
        let text_top = scale.centered(face, row_top, row_height);
        let mut cell_left = numbers_width + padding;
        for (column, value) in cells(text, table_columns.separator)
            .iter()
            .enumerate()
            .skip(first_column)
        {
            if cell_left >= width {
                break;
            }
            let max_chars = table_columns.widths.get(column).copied().unwrap_or(NARROW);
            let shown_text: String = match value.chars().count() > max_chars {
                true => value.chars().take(max_chars - 1).chain(['…']).collect(),
                false => value.clone(),
            };
            let is_number = !is_header && !value.is_empty() && value.trim().parse::<f64>().is_ok();
            let text_left = match is_number {
                true => cell_left + max_chars as f32 * cell - self.width(face, &shown_text),
                false => cell_left,
            };
            let color = match (is_header, is_number) {
                (true, _) => theme.muted,
                (_, true) => theme.syntax[HighlightKind::NUMBER.index()],
                _ => theme.text,
            };
            self.write(face, &shown_text, (text_left, text_top), color);
            cell_left += max_chars as f32 * cell + 2.0 * padding;
            let border_left = cell_left - padding;
            self.out.fill(
                (border_left, border_left + border as f32),
                row_top,
                row_height,
                theme.hair,
            );
        }
    }
}

/// Номер колонки, к которой относится символ `column` строки.
pub(crate) fn column_of(line: &str, separator: char, column: usize) -> usize {
    let mut is_quoted = false;
    (line.chars().take(column))
        .filter(|&ch| {
            is_quoted ^= ch == '"';
            !is_quoted && ch == separator
        })
        .count()
}

/// Поля ячейки и колонки номеров по бокам, при масштабе 1.
pub(crate) const CELL_PAD: f32 = 8.0;
/// Толщина черты у левого края строки курсора.
pub(crate) const CARET_BAR: f32 = 2.0;
/// Высота строки таблицы (`size-row`), скругление панели (`radius-xl`) и поле вокруг таблицы.
pub(crate) const ROW: f32 = 24.0;
pub(crate) const PANE_RADIUS: f32 = 12.0;
pub(crate) const PANE_PAD: f32 = 6.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_counts_separators_outside_quotes() {
        assert_eq!(column_of("a,\"b,c\",d", ',', 8), 2);
    }
}
