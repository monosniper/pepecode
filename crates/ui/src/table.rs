//! Таблица CSV и TSV: ширины колонок и разбор строки на ячейки.

use pepe_core::{TAB_WIDTH, cells::advance};

/// Наименьшая ширина колонки в клетках.
pub const NARROW: usize = 3;
/// Ширина колонки, которой не было в измеренных строках.
pub(crate) const UNMEASURED: usize = 16;

/// Разделители колонок, какие бывают в таблицах.
pub const SEPARATORS: [char; 4] = [',', ';', '\t', '|'];

/// Разделитель, ширины колонок таблицы в клетках и продолжения ячеек. Считаются в фоне по тексту
/// файла, а рисование берёт готовые.
#[derive(Debug, Default, PartialEq)]
pub struct TableColumns {
    pub separator: char,
    pub widths: Vec<usize>,
    /// Строки, которые начинаются внутри ячейки в кавычках, по порядку, и колонка этой ячейки.
    pub continued_columns: Vec<(usize, usize)>,
}

impl TableColumns {
    /// Колонка ячейки, которую продолжает строка `line`.
    pub(crate) fn continued_column(&self, line: usize) -> Option<usize> {
        let index = self
            .continued_columns
            .binary_search_by_key(&line, |entry| entry.0);

        index.ok().map(|index| self.continued_columns[index].1)
    }

    pub(crate) fn width(&self, column: usize) -> usize {
        self.widths.get(column).copied().unwrap_or(UNMEASURED)
    }
}

/// Сколько клеток занимает текст: широкий знак - две.
pub fn width(text: &str) -> usize {
    advance(text, 0, TAB_WIDTH)
}

/// Чем оказался знак строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    /// Знак ячейки.
    Cell,
    /// Кавычка, которая в ячейку не входит.
    Quote,
    Separator,
}

/// Разбирает строку по знакам. Кавычка открывается только в начале ячейки, а `""` внутри кавычек -
/// это одна кавычка.
#[derive(Clone, Copy, Debug)]
pub struct CellReader<'a> {
    separators: &'a [char],
    pub is_quoted: bool,
    is_cell_blank: bool,
    is_escaped: bool,
}

impl<'a> CellReader<'a> {
    /// `is_quoted` - строка начинается внутри ячейки в кавычках.
    pub fn new(separators: &'a [char], is_quoted: bool) -> Self {
        CellReader {
            separators,
            is_quoted,
            is_cell_blank: !is_quoted,
            is_escaped: false,
        }
    }

    /// Знаки строки `line` и чем они оказались.
    pub fn signs(&mut self, line: &str) -> impl Iterator<Item = (char, Sign)> {
        let mut chars = line.chars().peekable();

        std::iter::from_fn(move || {
            let sign = chars.next()?;

            Some((sign, self.next(sign, chars.peek().copied())))
        })
    }

    /// Чем оказался следующий знак `sign`, за которым стоит `following`.
    pub fn next(&mut self, sign: char, following: Option<char>) -> Sign {
        if std::mem::take(&mut self.is_escaped) {
            return Sign::Cell;
        }
        match sign {
            '"' if self.is_quoted && following == Some('"') => {
                self.is_escaped = true;

                Sign::Quote
            }
            '"' if self.is_quoted || self.is_cell_blank => {
                self.is_quoted = !self.is_quoted;
                self.is_cell_blank = false;

                Sign::Quote
            }
            _ if !self.is_quoted && self.separators.contains(&sign) => {
                self.is_cell_blank = true;

                Sign::Separator
            }
            _ => {
                self.is_cell_blank &= sign.is_whitespace();

                Sign::Cell
            }
        }
    }
}

/// Ячейки строки, без кавычек вокруг них. `continued_column` - колонка ячейки, внутри которой
/// строка начинается: ячейки до неё пусты.
pub fn cells(line: &str, separator: char, continued_column: Option<usize>) -> Vec<String> {
    let mut cells = vec![String::new(); continued_column.unwrap_or(0) + 1];
    let separators = [separator];
    let mut reader = CellReader::new(&separators, continued_column.is_some());
    for (sign, kind) in reader.signs(line) {
        match kind {
            Sign::Cell => cells
                .last_mut()
                .expect("ячеек всегда хотя бы одна")
                .push(sign),
            Sign::Quote => {}
            Sign::Separator => cells.push(String::new()),
        }
    }

    cells
}
