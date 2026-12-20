//! Предпросмотр CSV справа от текста: отдельный остров с таблицей - колонка номеров,
//! волосяная сетка, строки 24, первая строка - закреплённая шапка; прокрутка идёт за текстом.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_counts_separators_outside_quotes() {
        assert_eq!(column_of("a,\"b,c\",d", ',', 8), 2);
    }
}
