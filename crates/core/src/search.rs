use std::borrow::Cow;

use crate::buffer::Snapshot;

/// Искомая строка. Регистр важен, только если в ней есть заглавная буква.
pub struct Query {
    signs: Vec<char>,
    exact: bool,
}

impl Query {
    pub fn new(text: &str) -> Self {
        let exact = text.chars().any(char::is_uppercase);
        let signs = text.chars().map(|sign| fold(sign, exact)).collect();

        Self { signs, exact }
    }

    /// Вхождения в строку без перевода строки: столбцы начала и конца в символах.
    /// Вхождения не перекрываются; пустая искомая строка не находится нигде.
    pub fn matches(&self, line: &str) -> Vec<(usize, usize)> {
        let line: Vec<char> = line.chars().map(|sign| fold(sign, self.exact)).collect();
        let length = self.signs.len();
        let (mut found, mut at) = (Vec::new(), 0);
        while length > 0 && at + length <= line.len() {
            if line[at..at + length] == self.signs[..] {
                found.push((at, at + length));
                at += length;
            } else {
                at += 1;
            }
        }

        found
    }
}

/// Знак для сравнения: без учёта регистра - его строчная форма из одного знака.
fn fold(sign: char, exact: bool) -> char {
    if exact {
        sign
    } else {
        sign.to_lowercase().next().unwrap_or(sign)
    }
}

impl Snapshot {
    /// Все вхождения в текст: строка и столбцы начала и конца, по порядку.
    pub fn find(&self, query: &Query) -> Vec<(usize, usize, usize)> {
        let lines = self.text.lines().enumerate();

        lines
            .flat_map(|(index, line)| {
                let found = query.matches(&Cow::from(line));

                found
                    .into_iter()
                    .map(move |(start, end)| (index, start, end))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{buffer::tests::buffer, editor::Editor};

    #[test]
    fn case_matters_only_for_a_query_with_a_capital() {
        let found = |query: &str, line: &str| Query::new(query).matches(line);

        assert_eq!(found("аб", "АБ аб Аб"), [(0, 2), (3, 5), (6, 8)]);
        assert_eq!(found("Аб", "АБ аб Аб"), [(6, 8)]);
        assert_eq!(found("aa", "aaaaa"), [(0, 2), (2, 4)]);
        assert_eq!(found("", "текст"), []);
        assert_eq!(found("длиннее", "кор"), []);
    }

    #[test]
    fn snapshot_is_searched_line_by_line() {
        let mut editor = Editor::new(buffer("find", "let a = 1;\r\nпусто\nlet b = a;"));
        let found = editor.snapshot().find(&Query::new("a"));

        assert_eq!(found, [(0, 4, 5), (2, 8, 9)]);
        assert_eq!(editor.snapshot().find(&Query::new("a;\nlet")), []);
    }
}
