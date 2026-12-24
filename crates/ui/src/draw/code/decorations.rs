//! Оформление текста: всё, что другие части редактора показывают поверх кода.

use std::sync::Arc;

use crate::{
    draw::{DocBlock, MethodIcon},
    syntax::FileHighlight,
};

/// Оформление текста файла в одном его состоянии: цвета подсветки, вхождения поиска, значки свёртки
/// и интерфейсов, ссылка, замечания, подпись строки и изменённые строки.
#[derive(Clone, Debug, Default)]
pub struct TextDecorations {
    pub syntax_colors: Option<Arc<FileHighlight>>,
    /// Семантические токены сервера поверх `syntax_colors`: накладываются на рисуемые строки.
    pub tokens: Option<Arc<[crate::semantic::Token]>>,
    /// Вхождения поиска: строка и столбцы начала и конца, по порядку.
    pub search_matches: Arc<Vec<(usize, usize, usize)>>,
    /// Строки, с которых можно свернуть код, и последняя скрываемая строка каждой.
    pub foldable: Arc<Vec<(usize, usize)>>,
    /// Имена интерфейсов и их методов: у строки такого имени стоит значок реализаций.
    pub interface_names: Arc<crate::syntax::InterfaceNames>,
    /// Значки у методов с родителем или наследниками, по порядку строк.
    pub method_icons: Arc<Vec<MethodIcon>>,
    /// Слово, с которого можно перейти к определению: строка и границы в символах.
    pub link: Option<(usize, usize, usize)>,
    /// Места замечаний: строка, начало и конец в символах, ошибка ли это.
    pub problems: Arc<Vec<(usize, usize, usize, bool)>>,
    /// Сколько замечаний-ошибок и сколько прочих: замечание на несколько строк считается один раз.
    pub problem_counts: (usize, usize),
    /// Строки начал замечаний: отметки у полосы прокрутки с подсказкой.
    pub problem_lines: Arc<Vec<ProblemLine>>,
    /// Подпись после конца строки с этим номером.
    pub line_end_note: Option<(usize, String)>,
    /// Изменённые строки, по порядку: их фон подкрашен.
    pub changed_lines: Arc<Vec<usize>>,
    /// Докблоки, которые можно показать оформленными, по порядку. У первой строки каждого стоит
    /// значок переключения вида; свёрнутый высокой строкой рисуется оформленным.
    pub docs: Arc<Vec<DocBlock>>,
}

impl TextDecorations {
    /// Объединяет два оформления: каждый вид берётся из `self`, а если там он пуст - из `other`.
    pub fn merged_with(self, other: &TextDecorations) -> Self {
        fn non_empty<T>(list: Arc<Vec<T>>, other: &Arc<Vec<T>>) -> Arc<Vec<T>> {
            match list.is_empty() {
                true => Arc::clone(other),
                false => list,
            }
        }

        TextDecorations {
            syntax_colors: self.syntax_colors.or_else(|| other.syntax_colors.clone()),
            tokens: self.tokens.or_else(|| other.tokens.clone()),
            search_matches: non_empty(self.search_matches, &other.search_matches),
            foldable: non_empty(self.foldable, &other.foldable),
            interface_names: non_empty(self.interface_names, &other.interface_names),
            method_icons: non_empty(self.method_icons, &other.method_icons),
            link: self.link.or(other.link),
            problems: non_empty(self.problems, &other.problems),
            problem_counts: match self.problem_counts {
                (0, 0) => other.problem_counts,
                counts => counts,
            },
            problem_lines: non_empty(self.problem_lines, &other.problem_lines),
            line_end_note: self.line_end_note.or_else(|| other.line_end_note.clone()),
            changed_lines: non_empty(self.changed_lines, &other.changed_lines),
            docs: non_empty(self.docs, &other.docs),
        }
    }
}

/// Списки сравниваются по адресу: одинаковое содержимое в разных списках считается разным.
impl PartialEq for TextDecorations {
    fn eq(&self, other: &Self) -> bool {
        fn is_same<T: ?Sized>(current: &Option<Arc<T>>, other: &Option<Arc<T>>) -> bool {
            match (current, other) {
                (Some(current), Some(other)) => Arc::ptr_eq(current, other),
                (current, other) => current.is_none() && other.is_none(),
            }
        }

        is_same(&self.syntax_colors, &other.syntax_colors)
            && is_same(&self.tokens, &other.tokens)
            && Arc::ptr_eq(&self.search_matches, &other.search_matches)
            && Arc::ptr_eq(&self.foldable, &other.foldable)
            && Arc::ptr_eq(&self.interface_names, &other.interface_names)
            && Arc::ptr_eq(&self.method_icons, &other.method_icons)
            && Arc::ptr_eq(&self.problems, &other.problems)
            && Arc::ptr_eq(&self.problem_lines, &other.problem_lines)
            && Arc::ptr_eq(&self.changed_lines, &other.changed_lines)
            && Arc::ptr_eq(&self.docs, &other.docs)
            && (self.link, &self.line_end_note) == (other.link, &other.line_end_note)
            && self.problem_counts == other.problem_counts
    }
}

/// Строка, с которой начинаются замечания: есть ли среди них ошибка и их тексты через точку.
#[derive(Clone, Debug, PartialEq)]
pub struct ProblemLine {
    pub line: usize,
    pub is_error: bool,
    pub text: Arc<str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decorations_of_two_owners_are_drawn_together() {
        let search = TextDecorations {
            search_matches: Arc::new(vec![(1, 2, 3)]),
            link: Some((0, 1, 2)),
            ..Default::default()
        };
        let changes = TextDecorations {
            changed_lines: Arc::new(vec![4]),
            link: Some((9, 9, 9)),
            ..Default::default()
        };
        let merged = search.clone().merged_with(&changes);
        assert_eq!(
            (merged.search_matches.len(), merged.changed_lines.len()),
            (1, 1)
        );
        assert_eq!(merged.link, search.link);
        assert!(merged != search && merged == merged.clone());
    }
}
