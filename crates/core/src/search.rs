//! Искомая строка и её вхождения в строку и в снимок текста.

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

    /// Важен ли регистр.
    pub fn is_exact(&self) -> bool {
        self.exact
    }

    /// Первое вхождение в строку без перевода строки: столбцы начала и конца в символах;
    /// `signs` - буфер под знаки строки, общий для всех строк одного прохода.
    pub fn first(&self, line: &str, signs: &mut Vec<char>) -> Option<(usize, usize)> {
        let mut first = None;
        self.scan(line.chars(), signs, |start, end| {
            first = Some((start, end));
            false
        });

        first
    }

    /// Отдаёт `found` вхождения в строку из знаков `line`, пока она отвечает `true`. Вхождения
    /// не перекрываются; пустая искомая строка не находится нигде. `signs` - буфер под знаки
    /// строки, общий для всех строк одного прохода.
    fn scan(
        &self,
        line: impl Iterator<Item = char>,
        signs: &mut Vec<char>,
        mut found: impl FnMut(usize, usize) -> bool,
    ) {
        let length = self.signs.len();
        let Some(&first) = self.signs.first() else {
            return;
        };
        signs.clear();
        signs.extend(line.map(|sign| fold(sign, self.exact)));
        let mut at = 0;
        while at + length <= signs.len() {
            if signs[at] == first && signs[at..at + length] == self.signs[..] {
                if !found(at, at + length) {
                    return;
                }
                at += length;
            } else {
                at += 1;
            }
        }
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
    /// Все вхождения в текст: строка и столбцы начала и конца, по порядку. Поиск бросается
    /// с `None`, как только `wanted` перестаёт его ждать; спрашивает раз на 1024 строки.
    pub fn find(
        &self,
        query: &Query,
        wanted: impl Fn() -> bool,
    ) -> Option<Vec<(usize, usize, usize)>> {
        let (mut found, mut signs) = (Vec::new(), Vec::new());
        for (index, line) in self.text.lines().enumerate() {
            if index % 1024 == 0 && !wanted() {
                return None;
            }
            if line.len_chars() < query.signs.len() {
                continue;
            }
            query.scan(line.chars(), &mut signs, |start, end| {
                found.push((index, start, end));
                true
            });
        }

        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{buffer::tests::buffer, editor::Editor};

    #[test]
    fn case_matters_only_for_a_query_with_a_capital() {
        let found = |query: &str, line: &str| {
            let mut found = Vec::new();
            Query::new(query).scan(line.chars(), &mut Vec::new(), |start, end| {
                found.push((start, end));
                true
            });

            found
        };

        assert_eq!(found("аб", "АБ аб Аб"), [(0, 2), (3, 5), (6, 8)]);
        assert_eq!(found("Аб", "АБ аб Аб"), [(6, 8)]);
        assert_eq!(found("aa", "aaaaa"), [(0, 2), (2, 4)]);
        assert_eq!(found("", "текст"), []);
        assert_eq!(found("длиннее", "кор"), []);
        let mut signs = Vec::new();
        assert_eq!(Query::new("aa").first("baaaa", &mut signs), Some((1, 3)));
        assert_eq!(Query::new("x").first("baaaa", &mut signs), None);
    }

    #[test]
    fn snapshot_is_searched_line_by_line() {
        let mut editor = Editor::new(buffer("find", "let a = 1;\r\nпусто\nlet b = a;"));
        let found = editor.snapshot().find(&Query::new("a"), || true);

        assert_eq!(found.unwrap(), [(0, 4, 5), (2, 8, 9)]);
        let found = editor.snapshot().find(&Query::new("a;\nlet"), || true);
        assert_eq!(found.unwrap(), []);
        // Поиск, которого больше не ждут, бросается.
        assert_eq!(editor.snapshot().find(&Query::new("a"), || false), None);
    }
}
