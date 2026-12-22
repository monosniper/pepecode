//! Семантическая подсветка от языкового сервера (`textDocument/semanticTokens/full`): сервер
//! знает типы и точно говорит, где класс, метод, свойство или константа. Его токены
//! перекрашивают поверх подсветки по правилам грамматики.

use lsp_types::SemanticToken;

use crate::lang::syntax::HighlightKind;
pub use pepe_ui::semantic::Token;

/// Вид подсветки токена из протокола LSP; переменные и параметры остаются за грамматикой:
/// она различает `$this`, параметры и свойства не хуже.
pub fn highlight_kind(kind: &str) -> Option<HighlightKind> {
    HighlightKind::of(match kind {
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

/// Разбирает сжатый ответ сервера: место каждого токена записано сдвигом от прошлого - на сколько
/// строк ниже и на сколько правее, если строка та же. Токены, виду которых в `legend` не
/// сопоставлена подсветка, пропускаются.
pub fn decode(data: &[SemanticToken], legend: &[Option<HighlightKind>]) -> Vec<Token> {
    let (mut line, mut start) = (0usize, 0usize);
    let mut tokens = Vec::with_capacity(data.len());
    for token in data {
        let (line_shift, start_shift, length, kind_index) = (
            token.delta_line as usize,
            token.delta_start as usize,
            token.length as usize,
            token.token_type as usize,
        );
        if line_shift > 0 {
            (line, start) = (line.saturating_add(line_shift), start_shift);
        } else {
            start = start.saturating_add(start_shift);
        }
        if let Some(Some(highlight)) = legend.get(kind_index) {
            tokens.push(Token {
                line,
                start,
                length,
                class: *highlight,
            });
        }
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::SemanticTokensResult;
    use serde_json::json;

    /// Токены ответа `{"data": [...]}` на `semanticTokens/full`.
    fn tokens(data: &[u32]) -> Vec<SemanticToken> {
        let answer = json!({"resultId": "1", "data": data});
        let parsed = crate::lsp::parse::<lsp_types::request::SemanticTokensFullRequest>(answer);
        match parsed.flatten() {
            Some(SemanticTokensResult::Tokens(tokens)) => tokens.data,
            other => panic!("не токены: {other:?}"),
        }
    }

    #[test]
    fn tokens_are_decoded_relative_to_the_previous_one() {
        let legend = [
            Some(HighlightKind::Type),
            None,
            Some(HighlightKind::Function),
        ];
        // Строка 2, столбец 4; там же столбец 10; строка 5, столбец 1 - вид без цвета.
        let data = tokens(&[2, 4, 3, 0, 0, 0, 6, 5, 2, 0, 3, 1, 2, 1, 0]);
        let token = |line, start, length, class| Token {
            line,
            start,
            length,
            class,
        };
        assert_eq!(
            decode(&data, &legend),
            [
                token(2, 4, 3, HighlightKind::Type),
                token(2, 10, 5, HighlightKind::Function)
            ]
        );
    }

    #[test]
    fn huge_numbers_from_the_server_do_not_overflow() {
        let legend = [Some(HighlightKind::Type)];
        let data = tokens(&[u32::MAX, u32::MAX, u32::MAX, 0, 0, 0, u32::MAX, 1, 0, 0]);
        let tokens = decode(&data, &legend);
        assert_eq!(tokens.len(), 2);
        let huge = Token {
            line: u32::MAX as usize,
            start: 2 * u32::MAX as usize,
            length: 1,
            class: HighlightKind::Type,
        };
        assert_eq!(tokens[1], huge);
    }
}
