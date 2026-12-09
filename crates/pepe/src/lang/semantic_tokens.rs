//! Семантическая подсветка от языкового сервера (`textDocument/semanticTokens/full`): сервер
//! знает типы и точно говорит, где класс, метод, свойство или константа. Его токены
//! перекрашивают поверх подсветки по правилам грамматики.

use crate::lang::syntax::Class;
pub use pepe_ui::semantic::Token;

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
        let huge = Token {
            line: usize::MAX,
            start: usize::MAX,
            length: 1,
            class: Class::Type,
        };
        assert_eq!(tokens[1], huge);
    }
}
