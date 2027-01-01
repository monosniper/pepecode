//! Предпросмотр CSV справа от текста: таблица с колонкой номеров, волосяной сеткой и закреплённой
//! шапкой из первой строки. Прокручивается вместе с текстом.

use super::{Painter, Run};
use crate::{
    draw::{Align, Face, Fit, PixelRect, Row, geom::scaled},
    syntax::HighlightKind,
    table::{self, CellReader, Sign, TableColumns},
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
    /// До какого ряда прокручена таблица.
    pub top: f64,
}

/// Сколько целых рядов таблицы вместе с шапкой помещается в панели высотой `height`.
pub fn table_page_rows(height: usize, scale: f32) -> usize {
    let frame = 2 * (scaled(PANE_PAD, scale) + scaled(1.0, scale));

    height.saturating_sub(frame) / scaled(ROW, scale)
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
        self.viewport(rect, |painter| painter.table_rows(table_size, text));
    }

    fn table_rows(&mut self, (width, height): (usize, usize), text: &TableText) {
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        let (cell, row_height) = (self.width(Face::Mono, "0"), scaled(ROW, scale));
        let digits = text.lines.max(1).ilog10() as usize + 1;
        let numbers_width = digits as f32 * cell + 2.0 * CELL_PAD * scale;
        // Таблица начинается с первой колонки, при которой колонка курсора ещё помещается целиком.
        let (caret_line, column) = text.position;
        let caret_column = match caret_line < text.lines {
            true => {
                let continued_column = text.shape.continued_column(caret_line);

                column_of(
                    &(text.line)(caret_line),
                    (text.shape.separator, continued_column),
                    column,
                )
            }
            false => 0,
        };
        let cell_padding = 2.0 * CELL_PAD * scale / cell;
        let visible_cells = ((width as f32 - numbers_width) / cell) as usize;
        let column_width = |column| text.shape.width(column) as f32 + cell_padding;
        let first_column = first_shown_column(caret_column, visible_cells, column_width);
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
            let row = ((padding, numbers_width - padding), row_top, row_height);
            self.cell((Face::Small, &number), row, Align::Right, number_color);
        }
        let border_top = row_top + row_height as i32 - border as i32;
        self.out
            .fill((numbers_width, width), border_top, border, theme.hair);
        let face = if is_header { Face::Label } else { Face::Mono };
        let mut cell_left = numbers_width + padding;
        let continued_column = table_columns.continued_column(index);
        for (column, value) in table::cells(text, table_columns.separator, continued_column)
            .iter()
            .enumerate()
            .skip(first_column)
        {
            if cell_left >= width {
                break;
            }
            let cell_right = cell_left + table_columns.width(column) as f32 * cell;
            let is_number = !is_header && !value.is_empty() && value.trim().parse::<f64>().is_ok();
            let align = if is_number { Align::Right } else { Align::Left };
            let color = match (is_header, is_number) {
                (true, _) => theme.muted,
                (_, true) => theme.syntax[HighlightKind::NUMBER.index()],
                _ => theme.text,
            };
            let row = ((cell_left, cell_right), row_top, row_height);
            self.cell((face, value), row, align, color);
            cell_left = cell_right + 2.0 * padding;
            let border_left = cell_left - padding;
            self.out.fill(
                (border_left, border_left + border as f32),
                row_top,
                row_height,
                theme.hair,
            );
        }
    }

    /// Рисует текст ячейки, прижатый к `align` её полосы `row`: длинный кончается многоточием.
    fn cell(&mut self, (face, text): Run, row: Row, align: Align, color: u32) {
        let scale = self.style.scale;
        let frame = scale.row_frame(face, row);
        let label = self.fonts.label(face, text, frame, Fit::CutEnd, scale);
        self.out.text(&label.aligned(align), color);
    }
}

/// Номер колонки, к которой относится символ `column` строки. `continued_column` - колонка ячейки,
/// внутри которой строка начинается.
pub(crate) fn column_of(
    line: &str,
    (separator, continued_column): (char, Option<usize>),
    column: usize,
) -> usize {
    let separators = [separator];
    let mut reader = CellReader::new(&separators, continued_column.is_some());
    let signs = reader.signs(line).take(column);

    continued_column.unwrap_or(0) + signs.filter(|(_, sign)| *sign == Sign::Separator).count()
}

/// Поля ячейки и колонки номеров по бокам, при масштабе 1.
pub(crate) const CELL_PAD: f32 = 8.0;
/// Толщина черты у левого края строки курсора.
pub(crate) const CARET_BAR: f32 = 2.0;
/// Высота строки таблицы (`size-row`), скругление панели (`radius-xl`) и поле вокруг таблицы.
pub(crate) const ROW: f32 = 24.0;
pub(crate) const PANE_RADIUS: f32 = 12.0;
pub(crate) const PANE_PAD: f32 = 6.0;

/// Первая колонка, при которой вместе с ней целиком видна и колонка `caret_column`: сколько их
/// помещается в `visible_cells` клетках, считается от неё влево. Колонок бывают десятки тысяч, и до
/// невидимых счёт не доходит.
fn first_shown_column(
    caret_column: usize,
    visible_cells: usize,
    column_width: impl Fn(usize) -> f32,
) -> usize {
    let mut width = column_width(caret_column);
    let is_shown = |column: &usize| {
        width += column_width(*column);

        width as usize <= visible_cells
    };

    (0..caret_column)
        .rev()
        .take_while(is_shown)
        .last()
        .unwrap_or(caret_column)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Каретка в конце строки из десятков тысяч колонок: ширины спрашиваются только у видимых.
    #[test]
    fn first_shown_column_is_found_without_the_hidden_ones() {
        const COLUMNS: usize = 40_000;
        let asked_count = std::cell::Cell::new(0);
        let width = |column: usize| {
            asked_count.set(asked_count.get() + 1);

            (3 + column % 5) as f32
        };
        // Последние колонки шириной 7, 6, 5, 4, 3, 7...: в 30 клеток их помещается шесть.
        let first_column = first_shown_column(COLUMNS - 1, 32, width);
        assert_eq!(first_column, COLUMNS - 6);
        assert!(asked_count.get() < 10, "{}", asked_count.get());
        assert_eq!(first_shown_column(3, 1000, width), 0, "видны все");
        assert_eq!(first_shown_column(3, 2, width), 3, "не помещается и одна");
        assert_eq!(first_shown_column(0, 2, width), 0);
    }

    #[test]
    fn column_counts_separators_outside_quotes() {
        let column =
            |line, continued_column, column| column_of(line, (',', continued_column), column);
        assert_eq!(column("a,\"b,c\",d", None, 8), 2);
        assert_eq!(column("5\" труба,10", None, 10), 1);
        // Строка начинается внутри ячейки второй колонки.
        assert_eq!(column("b, c\",d", Some(1), 3), 1);
        assert_eq!(column("b, c\",d", Some(1), 7), 2);
    }

    /// Левый край и текст ячеек таблицы, у которой измерены первые колонки.
    fn drawn_cells(
        lines: &[&str],
        shape: &TableColumns,
        position: (usize, usize),
    ) -> Vec<(f32, String)> {
        let (mut out, fonts) = (crate::draw::DrawList::default(), crate::draw::Fonts::new());
        let mut painter = Painter {
            out: &mut out,
            style: &crate::draw::DEFAULT_STYLE,
            fonts: &fonts,
        };
        let text = TableText {
            shape,
            lines: lines.len(),
            line: &|index| lines[index].to_owned(),
            rows: lines.len(),
            first: &Some,
            position,
            top: 0.0,
        };
        painter.table((900, 300), &text);
        let texts = out.texts().into_iter();

        texts.map(|it| (it.left, it.text.to_owned())).collect()
    }

    #[test]
    fn unmeasured_column_and_continued_cell_are_readable() {
        let shape = TableColumns {
            separator: ',',
            widths: vec![4, 5],
            continued_columns: vec![(2, 1)],
        };
        let lines = ["id,text", "1,\"один", "два\",поздняя колонка"];
        let texts = drawn_cells(&lines, &shape, (0, 0));
        let left = |text: &str| texts.iter().find(|it| it.1 == text).unwrap().0;
        assert_eq!(left("один"), left("два"), "{texts:?}");
        assert!(left("поздняя колонка") > left("два"));
    }
}
