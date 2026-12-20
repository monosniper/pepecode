//! Оформление текста: что о нём знают другие части редактора.

use std::sync::Arc;

use crate::{
    draw::{DocBlock, MethodSign},
    syntax::Colors,
};

/// Оформление текста файла по его состоянию: цвета подсветки, вхождения поиска, знаки свёртки
/// и интерфейсов, ссылка, замечания, подпись строки и изменённые строки.
#[derive(Clone, Debug, Default)]
pub struct TextDecorations {
    pub tints: Option<Arc<Colors>>,
    /// Семантические токены сервера поверх `tints`: накладываются на рисуемые строки.
    pub tokens: Option<Arc<[crate::semantic::Token]>>,
    /// Вхождения поиска: строка и столбцы начала и конца, по порядку.
    pub marks: Arc<Vec<(usize, usize, usize)>>,
    /// Строки, с которых можно свернуть код, и последняя скрываемая строка каждой.
    pub foldable: Arc<Vec<(usize, usize)>>,
    /// Имена интерфейсов и их методов: у строки такого имени стоит знак реализаций.
    pub contracts: Arc<crate::syntax::Contracts>,
    /// Знаки у методов с родителем или наследниками, по порядку строк.
    pub method_signs: Arc<Vec<MethodSign>>,
    /// Слово, с которого можно перейти к определению: строка и границы в символах.
    pub link: Option<(usize, usize, usize)>,
    /// Места замечаний: строка, начало и конец в символах, ошибка ли это.
    pub problems: Arc<Vec<(usize, usize, usize, bool)>>,
    /// Строки начал замечаний: отметки у полосы прокрутки с подсказкой.
    pub starts: Arc<Vec<Start>>,
    /// Подпись после конца строки с этим номером.
    pub note: Option<(usize, String)>,
    /// Изменённые строки, по порядку: их фон подкрашен.
    pub changed: Arc<Vec<usize>>,
    /// Докблоки, которые показываются оформленными, по порядку: у первой строки каждого знак
    /// переключения вида, а свёрнутый высокой строкой рисуется оформленным.
    pub docs: Arc<Vec<DocBlock>>,
}

impl TextDecorations {
    /// Своё и чужое вместе: по каждому виду оформления - своё, если оно есть.
    pub fn or(self, other: &TextDecorations) -> Self {
        fn list<T>(own: Arc<Vec<T>>, other: &Arc<Vec<T>>) -> Arc<Vec<T>> {
            match own.is_empty() {
                true => Arc::clone(other),
                false => own,
            }
        }

        TextDecorations {
            tints: self.tints.or_else(|| other.tints.clone()),
            tokens: self.tokens.or_else(|| other.tokens.clone()),
            marks: list(self.marks, &other.marks),
            foldable: list(self.foldable, &other.foldable),
            contracts: list(self.contracts, &other.contracts),
            method_signs: list(self.method_signs, &other.method_signs),
            link: self.link.or(other.link),
            problems: list(self.problems, &other.problems),
            starts: list(self.starts, &other.starts),
            note: self.note.or_else(|| other.note.clone()),
            changed: list(self.changed, &other.changed),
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

        same(&self.tints, &other.tints)
            && same(&self.tokens, &other.tokens)
            && Arc::ptr_eq(&self.marks, &other.marks)
            && Arc::ptr_eq(&self.foldable, &other.foldable)
            && Arc::ptr_eq(&self.contracts, &other.contracts)
            && Arc::ptr_eq(&self.method_signs, &other.method_signs)
            && Arc::ptr_eq(&self.problems, &other.problems)
            && Arc::ptr_eq(&self.starts, &other.starts)
            && Arc::ptr_eq(&self.changed, &other.changed)
            && Arc::ptr_eq(&self.docs, &other.docs)
            && (self.link, &self.note) == (other.link, &other.note)
    }
}

/// Строка, с которой начинаются замечания: среди них есть ошибка, их тексты через точку.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub line: usize,
    pub error: bool,
    pub text: Arc<str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decorations_of_two_owners_are_drawn_together() {
        let found = TextDecorations {
            marks: Arc::new(vec![(1, 2, 3)]),
            link: Some((0, 1, 2)),
            ..Default::default()
        };
        let changed = TextDecorations {
            changed: Arc::new(vec![4]),
            link: Some((9, 9, 9)),
            ..Default::default()
        };
        let both = found.clone().or(&changed);
        assert_eq!((both.marks.len(), both.changed.len()), (1, 1));
        assert_eq!(both.link, found.link);
        assert!(both != found && both == both.clone());
    }
}
