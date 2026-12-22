//! Оформление текста: что о нём знают другие части редактора.

use std::sync::Arc;

use crate::{
    draw::{DocBlock, MethodIcon},
    syntax::FileHighlight,
};

/// Оформление текста файла по его состоянию: цвета подсветки, вхождения поиска, значки свёртки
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
    /// Строки начал замечаний: отметки у полосы прокрутки с подсказкой.
    pub problem_lines: Arc<Vec<ProblemLine>>,
    /// Подпись после конца строки с этим номером.
    pub line_end_note: Option<(usize, String)>,
    /// Изменённые строки, по порядку: их фон подкрашен.
    pub changed_lines: Arc<Vec<usize>>,
    /// Докблоки, которые показываются оформленными, по порядку: у первой строки каждого значок
    /// переключения вида, а свёрнутый высокой строкой рисуется оформленным.
    pub docs: Arc<Vec<DocBlock>>,
}

impl TextDecorations {
    /// Своё и чужое вместе: по каждому виду оформления - своё, если оно есть.
    pub fn merged_with(self, other: &TextDecorations) -> Self {
        fn list<T>(own: Arc<Vec<T>>, other: &Arc<Vec<T>>) -> Arc<Vec<T>> {
            match own.is_empty() {
                true => Arc::clone(other),
                false => own,
            }
        }

        TextDecorations {
            syntax_colors: self.syntax_colors.or_else(|| other.syntax_colors.clone()),
            tokens: self.tokens.or_else(|| other.tokens.clone()),
            search_matches: list(self.search_matches, &other.search_matches),
            foldable: list(self.foldable, &other.foldable),
            interface_names: list(self.interface_names, &other.interface_names),
            method_icons: list(self.method_icons, &other.method_icons),
            link: self.link.or(other.link),
            problems: list(self.problems, &other.problems),
            problem_lines: list(self.problem_lines, &other.problem_lines),
            line_end_note: self.line_end_note.or_else(|| other.line_end_note.clone()),
            changed_lines: list(self.changed_lines, &other.changed_lines),
            docs: list(self.docs, &other.docs),
        }
    }
}

/// Большое сравнивается по адресу: тот же список - то же оформление.
impl PartialEq for TextDecorations {
    fn eq(&self, other: &Self) -> bool {
        fn same<T: ?Sized>(own: &Option<Arc<T>>, other: &Option<Arc<T>>) -> bool {
            match (own, other) {
                (Some(own), Some(other)) => Arc::ptr_eq(own, other),
                (own, other) => own.is_none() && other.is_none(),
            }
        }

        same(&self.syntax_colors, &other.syntax_colors)
            && same(&self.tokens, &other.tokens)
            && Arc::ptr_eq(&self.search_matches, &other.search_matches)
            && Arc::ptr_eq(&self.foldable, &other.foldable)
            && Arc::ptr_eq(&self.interface_names, &other.interface_names)
            && Arc::ptr_eq(&self.method_icons, &other.method_icons)
            && Arc::ptr_eq(&self.problems, &other.problems)
            && Arc::ptr_eq(&self.problem_lines, &other.problem_lines)
            && Arc::ptr_eq(&self.changed_lines, &other.changed_lines)
            && Arc::ptr_eq(&self.docs, &other.docs)
            && (self.link, &self.line_end_note) == (other.link, &other.line_end_note)
    }
}

/// Строка, с которой начинаются замечания: среди них есть ошибка, их тексты через точку.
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
        let found = TextDecorations {
            search_matches: Arc::new(vec![(1, 2, 3)]),
            link: Some((0, 1, 2)),
            ..Default::default()
        };
        let changed = TextDecorations {
            changed_lines: Arc::new(vec![4]),
            link: Some((9, 9, 9)),
            ..Default::default()
        };
        let both = found.clone().merged_with(&changed);
        assert_eq!(
            (both.search_matches.len(), both.changed_lines.len()),
            (1, 1)
        );
        assert_eq!(both.link, found.link);
        assert!(both != found && both == both.clone());
    }
}
