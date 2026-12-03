//! Семантическая подсветка от языкового сервера (`textDocument/semanticTokens/full`): сервер
//! знает типы и точно говорит, где класс, метод, свойство или константа. Его токены
//! перекрашивают поверх подсветки по правилам грамматики.

use crate::syntax::{Class, Colors, Span};

/// Токен: строка, начало и длина в символах, класс цвета.
pub type Token = (usize, usize, usize, Class);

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
// ponytail: позиции в единицах UTF-16 берутся как символы; расходятся только у строк со знаками
// вне основной плоскости (эмодзи).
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
            tokens.push((line, start, length, *class));
        }
    }

    tokens
}

/// Цвета `colors` с токенами поверх: участок токена перекрашивается целиком, участки грамматики
/// вокруг него обрезаются. `line` - текст строки по номеру: столбцы токенов в символах,
/// участки цветов - в байтах.
pub fn overlay<'a>(
    colors: &Colors,
    tokens: &[Token],
    line: impl Fn(usize) -> std::borrow::Cow<'a, str>,
) -> Colors {
    let mut colors = colors.clone();
    for &(index, start, length, class) in tokens {
        let Some(spans) = colors.get_mut(index) else {
            continue;
        };
        let text = line(index);
        let byte = |column: usize| {
            text.char_indices()
                .nth(column)
                .map_or(text.len(), |(at, _)| at) as u32
        };
        let (from, to) = (byte(start), byte(start + length));
        if from >= to {
            continue;
        }
        paint(spans, from, to, class);
    }

    colors
}

/// Красит байты строки от `from` до `to` классом `class` поверх участков `spans`, которые
/// идут по порядку и не перекрываются.
fn paint(spans: &mut Vec<Span>, from: u32, to: u32, class: Class) {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len() + 2);
    for &(start, end, kind) in spans.iter() {
        if end <= from || start >= to {
            out.push((start, end, kind));
            continue;
        }
        if start < from {
            out.push((start, from, kind));
        }
        if end > to {
            out.push((to, end, kind));
        }
    }
    out.push((from, to, class));
    out.sort_by_key(|&(start, ..)| start);
    *spans = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_decoded_relative_to_the_previous_one() {
        let legend = [Some(Class::Type), None, Some(Class::Function)];
        // Строка 2, столбец 4; там же столбец 10; строка 5, столбец 1 - вид без цвета.
        let data = [2, 4, 3, 0, 0, 0, 6, 5, 2, 0, 3, 1, 2, 1, 0];
        assert_eq!(
            decode(&data, &legend),
            [(2, 4, 3, Class::Type), (2, 10, 5, Class::Function)]
        );
    }

    #[test]
    fn token_repaints_over_grammar_spans() {
        let colors = vec![vec![(0, 10, Class::Keyword)]];
        let lines = ["абвгд"];
        // Токен на символах 1..3 - байты 2..6 кириллицы.
        let painted = overlay(&colors, &[(0, 1, 2, Class::Type)], |index| {
            lines[index].into()
        });
        assert_eq!(
            painted[0],
            [
                (0, 2, Class::Keyword),
                (2, 6, Class::Type),
                (6, 10, Class::Keyword)
            ]
        );
    }
}
