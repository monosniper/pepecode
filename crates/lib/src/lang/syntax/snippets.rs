//! Цвета кусков кода вне файла (строки поиска по проекту, списка мест) - из разбора всего
//! файла: место куска в строке файла.

use super::Span;

/// Где текст куска лежит в строке файла: байты строки `from..to` стоят в тексте куска
/// с байта `at`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SnippetRange {
    pub from: usize,
    pub to: usize,
    pub at: usize,
}

impl SnippetRange {
    /// Участки строки файла `line`, попавшие в кусок, - в байтах от начала текста куска.
    pub fn cut(self, line: &[Span]) -> Vec<Span> {
        let shift = |byte: usize| (byte - self.from + self.at) as u32;

        (line.iter())
            .filter_map(|&(start, end, class)| {
                let start = (start as usize).max(self.from);
                let end = (end as usize).min(self.to);

                (start < end).then(|| (shift(start), shift(end), class))
            })
            .collect()
    }
}
