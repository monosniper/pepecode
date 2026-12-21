//! Разметка таблицы CSV и TSV для отрисовки: ширины колонок и ячейки строки.

/// Ширина колонки в символах: не уже и не шире.
pub const NARROW: usize = 3;

/// Разметка таблицы: разделитель и ширины колонок в символах. Считается в фоне по тексту
/// файла (`measure`), отрисовка берёт готовую.
#[derive(Debug, Default, PartialEq)]
pub struct TableColumns {
    pub separator: char,
    pub widths: Vec<usize>,
}

/// Ячейки строки: кавычки вокруг ячейки снимаются, `""` внутри - одна кавычка.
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
            _ => cell.push(sign),
        }
    }

    cells
}
