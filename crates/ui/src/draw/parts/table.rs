//! Предпросмотр CSV справа от текста: отдельная панель с таблицей - колонка номеров, волосяная
//! сетка, первая строка - закреплённая шапка; прокрутка идёт за текстом.

use super::Painter;
use crate::{
    draw::{Face, PixelRect, geom::scaled},
    syntax::HighlightKind,
    table::{NARROW, TableColumns, cells},
};

/// Текст под таблицей: строки, ряды экрана, курсор и прокрутка.
pub struct TableText<'a> {
    pub shape: &'a TableColumns,
    /// Строк в тексте.
    pub lines: usize,
    /// Текст строки.
    pub line: &'a dyn Fn(usize) -> String,
    /// Рядов в тексте.
    pub rows: usize,
    /// Строка, которая начинается в ряду; продолжение перенесённой строки - `None`.
    pub first: &'a dyn Fn(usize) -> Option<usize>,
    /// Строка и символ курсора.
    pub position: (usize, usize),
    /// Верх текста в рядах.
    pub top: f64,
}

impl Painter<'_> {
    /// Панель таблицы в месте `room` на фоне окна: ряд `n` таблицы - ряд текста `n`; шапка сверху
    /// поверх; слева колонка номеров строк на `inset`, строка курсора выделена, таблица сдвинута
    /// вбок так, чтобы колонка курсора была видна.
    pub fn table(&mut self, (width, height): (usize, usize), text: &TableText) {
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        self.out.fill((0.0, width as f32), 0, height, theme.chrome);
        let radius = PANE_RADIUS * scale;
        let whole = (0.0, width as f32);
        self.out.round(whole, (0, height), radius, theme.background);
        // Таблица в волосяной рамке с полем `PANE_PAD` от края панели.
        let (pad, hair) = (scaled(PANE_PAD, scale), scaled(1.0, scale));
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
        let rect = PixelRect {
            left,
            top,
            width: inner.0,
            height: inner.1,
        };
        self.part(rect, |painter| painter.table_rows(inner, text));
    }

    fn table_rows(&mut self, (width, height): (usize, usize), text: &TableText) {
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        let (cell, line) = (self.width(Face::Mono, "0"), scaled(ROW, scale));
        let digits = text.lines.max(1).ilog10() as usize + 1;
        let numbers = digits as f32 * cell + 2.0 * CELL_PAD * scale;
        let TableColumns { separator, widths } = text.shape;
        let separator = *separator;
        // Первая колонка слева - та, после которой колонка курсора помещается целиком.
        let (position, column) = text.position;
        let wanted = match position < text.lines {
            true => column_of(&(text.line)(position), separator, column),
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
            self.table_row((width, cell), (&shown, index, y), at, position);
        }
        // Шапка - первая строка файла, закреплена сверху.
        if text.lines > 0 {
            let header = (text.line)(0);
            let at = (text.shape, first, numbers);
            self.table_row((width, cell), (&header, 0, 0), at, usize::MAX);
        }
        let hair = scaled(1.0, scale);
        self.out
            .fill((numbers, numbers + hair as f32), 0, height, theme.hair);
    }

    /// Строка таблицы `index` с текстом `text` и верхом `y`, с колонки `first` правее колонки
    /// номеров шириной `numbers`: строка `0` - шапка (`ui-label`, без номера), строка курсора
    /// `position` - на `current` с чертой `accent` слева. Ячейки - `code-small`, числа вправо
    /// и цветом чисел.
    fn table_row(
        &mut self,
        (width, cell): (usize, f32),
        (text, index, y): (&str, usize, i32),
        (shape, first, numbers): (&TableColumns, usize, f32),
        position: usize,
    ) {
        let theme = self.style.theme;
        let scale = self.style.scale;
        let width = width as f32;
        let line = scaled(ROW, scale.ui);
        let hair = scaled(1.0, scale.ui);
        let header = index == 0;
        let pad = CELL_PAD * scale.ui;
        let fill = match () {
            _ if header => Some(theme.background),
            _ if index == position => Some(theme.current),
            _ => None,
        };
        if let Some(fill) = fill {
            self.out.fill((0.0, width), y, line, fill);
        }
        let (numbers_fill, number_color) = match index == position {
            true => (theme.current, theme.accent),
            false => (theme.inset, theme.dim),
        };
        self.out.fill((0.0, numbers), y, line, numbers_fill);
        if index == position {
            let bar = scaled(CARET_BAR, scale.ui) as f32;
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
                (_, true) => theme.syntax[HighlightKind::NUMBER.index()],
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

/// Номер колонки, в которой стоит символ `column` строки.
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
/// Строка таблицы (`size-row`), скругление панели (`radius-xl`) и поле таблицы в ней.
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
