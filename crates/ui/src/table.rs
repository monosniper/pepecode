//! Таблица CSV и TSV: ширины колонок и разбор строки на ячейки.

/// Наименьшая ширина колонки в символах.
pub const NARROW: usize = 3;

/// Разделитель и ширины колонок таблицы в символах. Считаются в фоне по тексту файла, а рисование
/// берёт готовые.
#[derive(Debug, Default, PartialEq)]
pub struct TableColumns {
    pub separator: char,
    pub widths: Vec<usize>,
}

/// Ячейки строки. Кавычки вокруг ячейки снимаются, а `""` внутри неё - это одна кавычка.
pub fn cells(line: &str, separator: char) -> Vec<String> {
    let mut cells = vec![String::new()];
    let (mut is_quoted, mut chars) = (false, line.chars().peekable());
    while let Some(ch) = chars.next() {
        let cell = cells.last_mut().expect("ячеек всегда хотя бы одна");
        match ch {
            '"' if is_quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => is_quoted = !is_quoted,
            _ if ch == separator && !is_quoted => cells.push(String::new()),
            _ => cell.push(ch),
        }
    }

    cells
}
