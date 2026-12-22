//! Цвета кусков кода, показанных вне файла: строк поиска по проекту и списка мест. Кусок берёт
//! цвета из разбора всего файла, для этого он помнит своё место в строке файла.

use super::Span;

/// Где текст куска лежит в строке файла: байты строки `start..end` стоят в тексте куска с байта
/// `snippet_start`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SnippetRange {
    pub start: usize,
    pub end: usize,
    pub snippet_start: usize,
}

impl SnippetRange {
    /// Участки строки файла `line`, попавшие в кусок, - в байтах от начала текста куска.
    pub fn cut(self, line: &[Span]) -> Vec<Span> {
        let byte_in_snippet = |byte: usize| (byte - self.start + self.snippet_start) as u32;

        (line.iter())
            .filter_map(|&(start, end, class)| {
                let start = (start as usize).max(self.start);
                let end = (end as usize).min(self.end);

                (start < end).then(|| (byte_in_snippet(start), byte_in_snippet(end), class))
            })
            .collect()
    }
}
