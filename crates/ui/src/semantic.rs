//! Токены семантической подсветки поверх участков грамматики: строка токенов и перекраска окна
//! строки.

use crate::syntax::{HighlightKind, Span};

/// Токен: строка, начало и длина в единицах UTF-16 (как считает сервер), класс цвета.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub line: usize,
    pub start: usize,
    pub length: usize,
    pub class: HighlightKind,
}

/// Токены строки `line`: токены идут по порядку строк и столбцов (так их отдаёт сервер).
pub fn on_line(tokens: &[Token], line: usize) -> &[Token] {
    let start = tokens.partition_point(|token| token.line < line);
    let count = tokens[start..].partition_point(|token| token.line == line);

    &tokens[start..start + count]
}

/// Участки окна строки с токенами строки `run` поверх: участок токена перекрашивается
/// целиком, участки грамматики `spans` вокруг него обрезаются. Окно - текст `text`, который
/// начинается с байта `base` и столбца UTF-16 `column` строки. Столбцы токенов - в единицах
/// UTF-16 строки, участки и итог - в байтах строки; итог - только в пределах окна.
pub fn apply_tokens(
    spans: &[Span],
    run: &[Token],
    text: &str,
    base: u32,
    column: usize,
) -> Vec<Span> {
    let end = base + text.len() as u32;
    // Байт каждой единицы UTF-16 окна одним проходом по нему.
    let mut stops: Vec<u32> = (text.char_indices())
        .flat_map(|(at, char)| std::iter::repeat_n(base + at as u32, char.len_utf16()))
        .collect();
    let units = stops.len();
    stops.push(end);
    let byte = |at: usize| stops[at.saturating_sub(column).min(units)];
    let edge = |token: &Token| token.start.saturating_add(token.length);
    // Токены не перекрываются: их концы идут по порядку так же, как начала.
    let first = run.partition_point(|token| edge(token) <= column);
    let painted: Vec<(u32, u32, HighlightKind)> = (run[first..].iter())
        .take_while(|token| token.start < column + units)
        .map(|token| (byte(token.start), byte(edge(token)), token.class))
        .filter(|(from, to, _)| from < to)
        .collect();
    let first = spans.partition_point(|span| span.1 <= base);
    let shown: Vec<Span> = (spans[first..].iter())
        .take_while(|span| span.0 < end)
        .map(|&(from, to, class)| (from.max(base), to.min(end), class))
        .collect();

    merge(&shown, &painted)
}

/// Участки `painted` (по порядку, без перекрытий) поверх участков строки `spans`: участки
/// строки вне них остаются, внутри - обрезаются. Один проход по обоим спискам.
fn merge(spans: &[Span], painted: &[(u32, u32, HighlightKind)]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len() + 2 * painted.len());
    // Токен, вышедший за конец предыдущего участка, перекрывает начало следующего: такие
    // остатки отсекаются, порядок сохраняется.
    let mut push = |(start, end, class): Span| {
        let start = out.last().map_or(start, |last: &Span| start.max(last.1));
        if start < end {
            out.push((start, end, class));
        }
    };
    let mut over = painted.iter().peekable();
    for &(mut start, end, kind) in spans {
        // Токены, начинающиеся до конца этого участка: участок режется вокруг них.
        while let Some(&&(from, to, class)) = over.peek() {
            if from >= end {
                break;
            }
            if start < from {
                push((start, from, kind));
            }
            push((from, to, class));
            start = start.max(to);
            over.next();
        }
        if start < end {
            push((start, end, kind));
        }
    }
    over.for_each(|&span| push(span));

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_merge_with_spans_across_borders_and_in_gaps() {
        let spans = [
            (0, 10, HighlightKind::Keyword),
            (10, 20, HighlightKind::String),
            (30, 32, HighlightKind::Tag),
        ];
        let painted = [
            (8, 15, HighlightKind::Type),
            (22, 25, HighlightKind::Function),
            (31, 40, HighlightKind::Constant),
        ];
        assert_eq!(
            merge(&spans, &painted),
            [
                (0, 8, HighlightKind::Keyword),
                (8, 15, HighlightKind::Type),
                (15, 20, HighlightKind::String),
                (22, 25, HighlightKind::Function),
                (30, 31, HighlightKind::Tag),
                (31, 40, HighlightKind::Constant),
            ]
        );
    }

    #[test]
    fn token_repaints_over_grammar_spans() {
        // Токен на символах 1..3 - байты 2..6 кириллицы.
        let token = |line, start, length| Token {
            line,
            start,
            length,
            class: HighlightKind::Type,
        };
        let painted = apply_tokens(
            &[(0, 10, HighlightKind::Keyword)],
            &[token(0, 1, 2)],
            "абвгд",
            0,
            0,
        );
        assert_eq!(
            painted,
            [
                (0, 2, HighlightKind::Keyword),
                (2, 6, HighlightKind::Type),
                (6, 10, HighlightKind::Keyword)
            ]
        );
        // Эмодзи - две единицы UTF-16 и четыре байта: токен после него - байты 4..5.
        let painted = apply_tokens(
            &[(0, 6, HighlightKind::Keyword)],
            &[token(0, 2, 1)],
            "😀ab",
            0,
            0,
        );
        assert_eq!(
            painted,
            [
                (0, 4, HighlightKind::Keyword),
                (4, 5, HighlightKind::Type),
                (5, 6, HighlightKind::Keyword)
            ]
        );
        // Окно "вгд" с байта 4 и столбца 2: участки и токены за ним отсекаются.
        let spans = [
            (0, 2, HighlightKind::Tag),
            (2, 8, HighlightKind::Keyword),
            (8, 10, HighlightKind::String),
        ];
        let run = [token(0, 0, 1), token(0, 1, 2), token(0, 4, 1)];
        assert_eq!(
            apply_tokens(&spans, &run, "вгд", 4, 2),
            [
                (4, 6, HighlightKind::Type),
                (6, 8, HighlightKind::Keyword),
                (8, 10, HighlightKind::Type)
            ]
        );
        let tokens = [
            token(0, 1, 1),
            token(2, 0, 1),
            token(2, 3, 1),
            token(5, 0, 1),
        ];
        assert_eq!(on_line(&tokens, 2), &tokens[1..3]);
        assert!(on_line(&tokens, 1).is_empty() && on_line(&tokens, 9).is_empty());
    }

    #[test]
    fn token_at_the_largest_column_does_not_overflow() {
        let huge = Token {
            line: usize::MAX,
            start: usize::MAX,
            length: 1,
            class: HighlightKind::Type,
        };
        let painted = apply_tokens(&[(0, 3, HighlightKind::Keyword)], &[huge], "abc", 0, 0);
        assert_eq!(painted, [(0, 3, HighlightKind::Keyword)]);
    }
}
