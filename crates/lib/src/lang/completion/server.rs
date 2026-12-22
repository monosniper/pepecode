//! Варианты языкового сервера: разбор ответа, вставляемый текст и место курсора в шаблоне.

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit, InsertTextFormat,
};

use super::Candidate;
use crate::lsp;

/// Варианты из ответа языкового сервера на `textDocument/completion`: список или
/// `CompletionList` со списком в `items`, по порядку `sortText`.
pub fn items(result: Option<CompletionResponse>) -> Vec<Candidate> {
    let mut list = match result {
        Some(CompletionResponse::Array(list)) => list,
        Some(CompletionResponse::List(list)) => list.items,
        None => Vec::new(),
    };
    let sort_text =
        |item: &CompletionItem| item.sort_text.clone().unwrap_or_else(|| item.label.clone());
    list.sort_by_cached_key(sort_text);

    list.into_iter().map(item).collect()
}

fn item(item: CompletionItem) -> Candidate {
    // Правка вставки: диапазон замены или пара "вставить/заменить" - от начала вставки.
    let (edit, range) = match &item.text_edit {
        Some(CompletionTextEdit::Edit(edit)) => (Some(&edit.new_text), Some(edit.range)),
        Some(CompletionTextEdit::InsertAndReplace(edit)) => {
            (Some(&edit.new_text), Some(edit.insert))
        }
        None => (None, None),
    };
    let template = (edit.or(item.insert_text.as_ref())).unwrap_or(&item.label);
    let (insert_text, caret) = match item.insert_text_format {
        Some(InsertTextFormat::SNIPPET) => snippet(template),
        _ => (template.to_owned(), None),
    };
    let start_column = range.map(|range| lsp::utf16_position(range.start).column);
    let edits = (item.additional_text_edits.into_iter().flatten())
        .filter_map(|edit| {
            let (start, end) = (
                lsp::utf16_position(edit.range.start),
                lsp::utf16_position(edit.range.end),
            );
            // Диапазон с концом раньше начала сервер прислать не вправе: такая правка отброшена.
            (start <= end).then_some((start, end, edit.new_text))
        })
        .collect();
    // У класса, интерфейса и перечисления пояснение - пространство имён, у остальных - тип.
    let kind = item.kind;
    let namespace = (item.label_details.and_then(|details| details.description)).filter(|_| {
        matches!(
            kind,
            Some(
                CompletionItemKind::CLASS
                    | CompletionItemKind::INTERFACE
                    | CompletionItemKind::ENUM
                    | CompletionItemKind::STRUCT
            )
        )
    });
    let hint: String = (namespace.or(item.detail))
        .unwrap_or_default()
        .chars()
        .take(40)
        .collect();

    Candidate {
        filter: item.filter_text.unwrap_or_else(|| item.label.clone()),
        label: item.label,
        hint,
        text: insert_text,
        caret,
        from: start_column,
        keyword: kind == Some(CompletionItemKind::KEYWORD),
        phrase: false,
        kind,
        edits,
    }
}

/// Текст шаблона вставки (`name($1)$0`, `${1:value}`) без меток и место курсора: первая
/// метка по порядку в тексте, с текстом-заполнителем - выделенным.
pub(super) fn snippet(source: &str) -> (String, Option<(usize, usize)>) {
    let mut text = String::new();
    let mut caret = None;
    let mut signs = source.chars().peekable();
    let mut length = 0;
    while let Some(sign) = signs.next() {
        match sign {
            '\\' => {
                if let Some(escaped) = signs.next() {
                    text.push(escaped);
                    length += 1;
                }
            }
            '$' if signs.peek().is_some_and(char::is_ascii_digit) => {
                while signs.next_if(char::is_ascii_digit).is_some() {}
                caret.get_or_insert((length, length));
            }
            '$' if signs.peek() == Some(&'{') => {
                signs.next();
                while signs.next_if(char::is_ascii_digit).is_some() {}
                signs.next_if_eq(&':');
                let placeholder_start = length;
                // Заполнитель до закрывающей скобки; вложенные метки не разбираются.
                for inner in signs.by_ref() {
                    if inner == '}' {
                        break;
                    }
                    text.push(inner);
                    length += 1;
                }
                caret.get_or_insert((placeholder_start, length));
            }
            _ => {
                text.push(sign);
                length += 1;
            }
        }
    }
    // Курсор в самом конце вставки - там, где он и так встанет.
    let caret = caret.filter(|&(start, end)| start != length || end != length);

    (text, caret)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use pepe_core::TextPosition;

    #[test]
    fn snippet_marks_become_text_and_a_caret() {
        assert_eq!(snippet("getAccountId()$0"), ("getAccountId()".into(), None));
        assert_eq!(snippet("send($1)$0"), ("send()".into(), Some((5, 5))));
        assert_eq!(
            snippet("push(${1:value})"),
            ("push(value)".into(), Some((5, 10)))
        );
        assert_eq!(snippet("a\\$b"), ("a$b".into(), None));
    }

    fn read(answer: serde_json::Value) -> Vec<Candidate> {
        items(crate::lsp::parse::<lsp_types::request::Completion>(answer).flatten())
    }

    #[test]
    fn server_answer_keeps_its_order_and_imports() {
        let answer = json!({"isIncomplete": true, "items": [
            {"label": "PublicIp", "kind": 7, "sortText": "b2", "insertText": "PublicIp",
             "labelDetails": {"description": "Integration\\Hook"},
             "additionalTextEdits": [{"range": {"start": {"line": 7, "character": 0},
                 "end": {"line": 7, "character": 0}}, "newText": "use Integration\\Hook\\PublicIp;\n"}]},
            {"label": "public", "kind": 14, "sortText": "3_043_public", "insertText": "public"},
        ]});
        let candidates = read(answer);
        assert_eq!(candidates[0].label, "public");
        assert!(candidates[0].keyword);
        assert_eq!(candidates[1].hint, "Integration\\Hook");
        assert_eq!(
            candidates[1].edits[0].0,
            TextPosition { line: 7, column: 0 }
        );
        let backwards = json!({"items": [{"label": "A", "additionalTextEdits": [
            {"range": {"start": {"line": 7, "character": 0}, "end": {"line": 6, "character": 0}},
             "newText": "use A;\n"}]}], "isIncomplete": false});
        assert!(read(backwards)[0].edits.is_empty());
        assert!(read(serde_json::Value::Null).is_empty());
    }

    /// Ответ - просто массив `CompletionItem`; `textEdit` - `TextEdit` или `InsertReplaceEdit`,
    /// текст - шаблон (`insertTextFormat` 2).
    #[test]
    fn plain_list_and_both_edit_shapes_are_read() {
        let range = |start: u32, end: u32| json!({"start": {"line": 2, "character": start}, "end": {"line": 2, "character": end}});
        let answer = json!([
            {"label": "send", "insertTextFormat": 2,
             "textEdit": {"range": range(4, 6), "newText": "send($1)$0"}},
            {"label": "sort", "detail": "fn sort(&mut self)",
             "textEdit": {"newText": "sort", "insert": range(5, 6), "replace": range(5, 9)}},
        ]);
        let candidates = read(answer);
        assert_eq!(candidates[0].text, "send()");
        assert_eq!(candidates[0].caret, Some((5, 5)));
        assert_eq!(candidates[0].from, Some(4));
        assert_eq!(
            (candidates[1].from, candidates[1].hint.as_str()),
            (Some(5), "fn sort(&mut self)")
        );
    }
}
