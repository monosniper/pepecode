//! Семантическая подсветка от языкового сервера (`textDocument/semanticTokens/full`): сервер
//! знает типы и точно говорит, где класс, метод, свойство или константа. Его токены
//! перекрашивают поверх подсветки по правилам грамматики.

use crate::syntax::{Class, Span};

/// Токен: строка, начало и длина в единицах UTF-16 (как считает сервер), класс цвета.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub line: usize,
    pub start: usize,
    pub length: usize,
    pub class: Class,
}

/// Вид подсветки токена из протокола LSP; переменные и параметры остаются за грамматикой:
/// она различает `$this`, параметры и свойства не хуже.
pub fn class(kind: &str) -> Option<Class> {
    Class::of(match kind {
        "namespace" => "namespace",
        "class" | "interface" | "enum" | "type" | "struct" => "type",
        "typeParameter" => "type.parameter",
        "property" => "variable.other.member",
        "decorator" => "attribute",
        "enumMember" => "type.enum.variant",
        "number" => "constant.numeric",
        "function" => "function",
        "method" => "function.method",
        "macro" => "function.macro",
        "keyword" | "modifier" => "keyword",
        "comment" => "comment",
        "string" => "string",
        "regexp" => "string.regexp",
        _ => return None,
    })
}

/// Токены из сжатого ответа сервера: по пять чисел - сдвиг строки, сдвиг начала (от прошлого
/// токена в той же строке), длина, вид и модификаторы. Виды без класса цвета пропускаются.
pub fn decode(data: &[u64], legend: &[Option<Class>]) -> Vec<Token> {
    let (mut line, mut start) = (0usize, 0usize);
    let mut tokens = Vec::with_capacity(data.len() / 5);
    for &[shift, step, length, kind, _] in data.as_chunks::<5>().0 {
        let (shift, step, length, kind) = (
            shift as usize,
            step as usize,
            length as usize,
            kind as usize,
        );
        if shift > 0 {
            (line, start) = (line.saturating_add(shift), step);
        } else {
            start = start.saturating_add(step);
        }
        if let Some(Some(class)) = legend.get(kind) {
            tokens.push(Token {
                line,
                start,
                length,
                class: *class,
            });
        }
    }

    tokens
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
pub fn overlay(spans: &[Span], run: &[Token], text: &str, base: u32, column: usize) -> Vec<Span> {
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
    let painted: Vec<(u32, u32, Class)> = (run[first..].iter())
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
fn merge(spans: &[Span], painted: &[(u32, u32, Class)]) -> Vec<Span> {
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
    fn tokens_are_decoded_relative_to_the_previous_one() {
        let legend = [Some(Class::Type), None, Some(Class::Function)];
        // Строка 2, столбец 4; там же столбец 10; строка 5, столбец 1 - вид без цвета.
        let data = [2, 4, 3, 0, 0, 0, 6, 5, 2, 0, 3, 1, 2, 1, 0];
        let token = |line, start, length, class| Token {
            line,
            start,
            length,
            class,
        };
        assert_eq!(
            decode(&data, &legend),
            [
                token(2, 4, 3, Class::Type),
                token(2, 10, 5, Class::Function)
            ]
        );
    }

    #[test]
    fn huge_numbers_from_the_server_do_not_overflow() {
        let legend = [Some(Class::Type)];
        let data = [u64::MAX, u64::MAX, u64::MAX, 0, 0, 0, u64::MAX, 1, 0, 0];
        let tokens = decode(&data, &legend);
        assert_eq!(tokens.len(), 2);
        assert_eq!((tokens[1].line, tokens[1].start), (usize::MAX, usize::MAX));
        let painted = overlay(&[(0, 3, Class::Keyword)], &tokens[1..], "abc", 0, 0);
        assert_eq!(painted, [(0, 3, Class::Keyword)]);
    }

    #[test]
    fn tokens_merge_with_spans_across_borders_and_in_gaps() {
        let spans = [
            (0, 10, Class::Keyword),
            (10, 20, Class::String),
            (30, 32, Class::Tag),
        ];
        let painted = [
            (8, 15, Class::Type),
            (22, 25, Class::Function),
            (31, 40, Class::Constant),
        ];
        assert_eq!(
            merge(&spans, &painted),
            [
                (0, 8, Class::Keyword),
                (8, 15, Class::Type),
                (15, 20, Class::String),
                (22, 25, Class::Function),
                (30, 31, Class::Tag),
                (31, 40, Class::Constant),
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
            class: Class::Type,
        };
        let painted = overlay(&[(0, 10, Class::Keyword)], &[token(0, 1, 2)], "абвгд", 0, 0);
        assert_eq!(
            painted,
            [
                (0, 2, Class::Keyword),
                (2, 6, Class::Type),
                (6, 10, Class::Keyword)
            ]
        );
        // Эмодзи - две единицы UTF-16 и четыре байта: токен после него - байты 4..5.
        let painted = overlay(&[(0, 6, Class::Keyword)], &[token(0, 2, 1)], "😀ab", 0, 0);
        assert_eq!(
            painted,
            [
                (0, 4, Class::Keyword),
                (4, 5, Class::Type),
                (5, 6, Class::Keyword)
            ]
        );
        // Окно "вгд" с байта 4 и столбца 2: участки и токены за ним отсекаются.
        let spans = [
            (0, 2, Class::Tag),
            (2, 8, Class::Keyword),
            (8, 10, Class::String),
        ];
        let run = [token(0, 0, 1), token(0, 1, 2), token(0, 4, 1)];
        assert_eq!(
            overlay(&spans, &run, "вгд", 4, 2),
            [
                (4, 6, Class::Type),
                (6, 8, Class::Keyword),
                (8, 10, Class::Type)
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
}
