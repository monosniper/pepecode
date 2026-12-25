//! Семантическая подсветка: находит токены строки и перекрашивает ими участки, раскрашенные
//! грамматикой.

use crate::syntax::{HighlightKind, Span};

/// Токен: строка, начало и длина в единицах UTF-16 (так считает сервер) и вид подсветки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub line: usize,
    pub start: usize,
    pub length: usize,
    pub class: HighlightKind,
}

/// Токены строки `line`. Токены упорядочены по строкам и столбцам: так их отдаёт сервер.
pub fn on_line(tokens: &[Token], line: usize) -> &[Token] {
    let start = tokens.partition_point(|token| token.line < line);
    let count = tokens[start..].partition_point(|token| token.line == line);

    &tokens[start..start + count]
}

/// Накладывает токены строки `line_tokens` на участки грамматики `spans`. Участок токена
/// перекрашивается целиком, а участки вокруг него обрезаются. Обрабатывается только окно строки:
/// его текст - `text`, он начинается с байта `base` и столбца UTF-16 `column`. Столбцы токенов даны
/// в единицах UTF-16 строки, участки - в байтах строки. Возвращаются только участки внутри окна.
pub fn apply_tokens(
    spans: &[Span],
    line_tokens: &[Token],
    text: &str,
    base: u32,
    column: usize,
) -> Vec<Span> {
    let window_end = base + text.len() as u32;
    // Для каждой единицы UTF-16 окна - её байт в строке. Считается за один проход.
    let mut unit_bytes: Vec<u32> = (text.char_indices())
        .flat_map(|(byte, ch)| std::iter::repeat_n(base + byte as u32, ch.len_utf16()))
        .collect();
    let unit_count = unit_bytes.len();
    unit_bytes.push(window_end);
    let byte_of = |unit: usize| unit_bytes[unit.saturating_sub(column).min(unit_count)];
    let token_end = |token: &Token| token.start.saturating_add(token.length);
    // Токены не перекрываются, поэтому их концы идут в том же порядке, что и начала.
    let first_token = line_tokens.partition_point(|token| token_end(token) <= column);
    let token_spans: Vec<(u32, u32, HighlightKind)> = (line_tokens[first_token..].iter())
        .take_while(|token| token.start < column + unit_count)
        .map(|token| (byte_of(token.start), byte_of(token_end(token)), token.class))
        .filter(|(start, end, _)| start < end)
        .collect();
    let first_span = spans.partition_point(|span| span.1 <= base);
    let window_spans: Vec<Span> = (spans[first_span..].iter())
        .take_while(|span| span.0 < window_end)
        .map(|&(start, end, kind)| (start.max(base), end.min(window_end), kind))
        .collect();

    merge(&window_spans, &token_spans)
}

/// Накладывает участки `painted` (по порядку, без перекрытий) на участки строки `spans`: вне них
/// участки строки остаются, а внутри обрезаются. Оба списка проходятся один раз.
fn merge(spans: &[Span], painted: &[(u32, u32, HighlightKind)]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len() + 2 * painted.len());
    // Токен может закончиться дальше участка, в котором начался, и закрыть начало следующего.
    // Закрытая часть отсекается, и порядок сохраняется.
    let mut push = |(start, end, kind): Span| {
        let start = out.last().map_or(start, |last: &Span| start.max(last.1));
        if start < end {
            out.push((start, end, kind));
        }
    };
    let mut remaining_tokens = painted.iter().peekable();
    for &(mut start, end, kind) in spans {
        // Токены, которые начинаются до конца этого участка: он режется вокруг них.
        while let Some(&&(from, to, token_kind)) = remaining_tokens.peek() {
            if from >= end {
                break;
            }
            if start < from {
                push((start, from, kind));
            }
            push((from, to, token_kind));
            start = start.max(to);
            remaining_tokens.next();
        }
        if start < end {
            push((start, end, kind));
        }
    }
    remaining_tokens.for_each(|&span| push(span));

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
        // Токен занимает символы 1..3, то есть байты 2..6 кириллицы.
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
        // Эмодзи - это две единицы UTF-16 и четыре байта, поэтому токен после него занимает байты
        // 4..5.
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
        // Окно "вгд" начинается с байта 4 и столбца 2: участки и токены за его пределами
        // отсекаются.
        let spans = [
            (0, 2, HighlightKind::Tag),
            (2, 8, HighlightKind::Keyword),
            (8, 10, HighlightKind::String),
        ];
        let line_tokens = [token(0, 0, 1), token(0, 1, 2), token(0, 4, 1)];
        assert_eq!(
            apply_tokens(&spans, &line_tokens, "вгд", 4, 2),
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
        let far_token = Token {
            line: usize::MAX,
            start: usize::MAX,
            length: 1,
            class: HighlightKind::Type,
        };
        let painted = apply_tokens(&[(0, 3, HighlightKind::Keyword)], &[far_token], "abc", 0, 0);
        assert_eq!(painted, [(0, 3, HighlightKind::Keyword)]);
    }
}
