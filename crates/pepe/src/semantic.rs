//! Семантическая подсветка от языкового сервера (`textDocument/semanticTokens/full`): сервер
//! знает типы и точно говорит, где класс, метод, свойство или константа. Его токены
//! перекрашивают поверх подсветки по правилам грамматики.

use crate::syntax::{Class, Colors, Span};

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
    let (mut line, mut start) = (0, 0);
    let mut tokens = Vec::with_capacity(data.len() / 5);
    for &[shift, step, length, kind, _] in data.as_chunks::<5>().0 {
        let (shift, step, length, kind) = (
            shift as usize,
            step as usize,
            length as usize,
            kind as usize,
        );
        if shift > 0 {
            (line, start) = (line + shift, step);
        } else {
            start += step;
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

/// Цвета `colors` с токенами поверх: участок токена перекрашивается целиком, участки грамматики
/// вокруг него обрезаются. `line` - текст строки по номеру: столбцы токенов в единицах
/// UTF-16, участки цветов - в байтах. Токены идут по порядку строк и столбцов (так их отдаёт сервер):
/// строка текста берётся один раз, участки строки сливаются с её токенами за один проход.
/// Строки без токенов не копируются: общий с `colors` участок под `Arc`.
pub fn overlay<'a>(
    colors: &Colors,
    tokens: &[Token],
    line: impl Fn(usize) -> std::borrow::Cow<'a, str>,
) -> Colors {
    let mut colors = colors.clone();
    for run in tokens.chunk_by(|a, b| a.line == b.line) {
        let index = run[0].line;
        let Some(spans) = colors.get_mut(index) else {
            continue;
        };
        let text = line(index);
        // Байт каждой единицы UTF-16 одним проходом по строке.
        let mut stops: Vec<u32> = (text.char_indices())
            .flat_map(|(at, char)| std::iter::repeat_n(at as u32, char.len_utf16()))
            .collect();
        stops.push(text.len() as u32);
        let byte = |column: usize| stops.get(column).copied().unwrap_or(text.len() as u32);
        let painted: Vec<(u32, u32, Class)> = run
            .iter()
            .map(|token| {
                (
                    byte(token.start),
                    byte(token.start + token.length),
                    token.class,
                )
            })
            .filter(|(from, to, _)| from < to)
            .collect();
        let mut merged = spans.to_vec();
        merge(&mut merged, &painted);
        *spans = merged.into();
    }

    colors
}

/// Кладёт участки `painted` (по порядку, без перекрытий) поверх участков строки `spans`:
/// участки строки вне них остаются, внутри - обрезаются. Один проход по обоим спискам.
fn merge(spans: &mut Vec<Span>, painted: &[(u32, u32, Class)]) {
    if painted.is_empty() {
        return;
    }
    let mut out: Vec<Span> = Vec::with_capacity(spans.len() + 2 * painted.len());
    let mut over = painted.iter().peekable();
    for &(mut start, end, kind) in spans.iter() {
        // Токены, начинающиеся до конца этого участка: участок режется вокруг них.
        while let Some(&&(from, to, class)) = over.peek() {
            if from >= end {
                break;
            }
            if start < from {
                out.push((start, from, kind));
            }
            out.push((from, to, class));
            start = start.max(to);
            over.next();
        }
        if start < end {
            out.push((start, end, kind));
        }
    }
    out.extend(over.copied());
    // Токен, вышедший за конец предыдущего участка, перекрывает начало следующего: такие
    // остатки отсекаются, порядок сохраняется.
    let mut tidy: Vec<Span> = Vec::with_capacity(out.len());
    for span in out {
        let start = tidy.last().map_or(span.0, |last: &Span| span.0.max(last.1));
        if start < span.1 {
            tidy.push((start, span.1, span.2));
        }
    }
    *spans = tidy;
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
    fn tokens_merge_with_spans_across_borders_and_in_gaps() {
        let mut spans = vec![
            (0, 10, Class::Keyword),
            (10, 20, Class::String),
            (30, 32, Class::Tag),
        ];
        let painted = [
            (8, 15, Class::Type),
            (22, 25, Class::Function),
            (31, 40, Class::Constant),
        ];
        merge(&mut spans, &painted);
        assert_eq!(
            spans,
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
        let untouched: std::sync::Arc<[Span]> = [(0, 3, Class::Type)].into();
        let colors = vec![[(0, 10, Class::Keyword)].into(), untouched.clone()];
        let lines = ["абвгд", "abc"];
        // Токен на символах 1..3 - байты 2..6 кириллицы.
        let token = Token {
            line: 0,
            start: 1,
            length: 2,
            class: Class::Type,
        };
        let painted = overlay(&colors, &[token], |index| lines[index].into());
        assert_eq!(
            *painted[0],
            [
                (0, 2, Class::Keyword),
                (2, 6, Class::Type),
                (6, 10, Class::Keyword)
            ]
        );
        // Строка без токенов - тот же участок, без копии.
        assert!(std::sync::Arc::ptr_eq(&painted[1], &untouched));
        // Эмодзи - две единицы UTF-16 и четыре байта: токен после него - байты 4..5.
        let colors = vec![[(0, 6, Class::Keyword)].into()];
        let token = Token {
            line: 0,
            start: 2,
            length: 1,
            class: Class::Type,
        };
        let painted = overlay(&colors, &[token], |_| "😀ab".into());
        assert_eq!(
            *painted[0],
            [
                (0, 4, Class::Keyword),
                (4, 5, Class::Type),
                (5, 6, Class::Keyword)
            ]
        );
    }
}
