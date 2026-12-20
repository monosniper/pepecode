//! Выделение в предпросмотре Markdown: место под точкой, слово и абзац под ним, текст между
//! двумя местами.

/// Место в тексте предпросмотра: блок и символ в его тексте (знаки пунктов в текст не входят).
/// Не зависит от ширины и прокрутки: переживает новую раскладку.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MarkdownSpot {
    pub block: usize,
    pub offset: usize,
}
