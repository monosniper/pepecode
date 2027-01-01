//! Варианты языкового сервера: разбор ответа, вставляемый текст и место курсора в шаблоне.

use std::{iter::Peekable, str::Chars};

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

/// Считает, сколько символов за курсором заменяет каждый вариант `items` ответа, который пришёл,
/// когда курсор стоял на символе `column` строки `line`. Набор у курсора этого числа не меняет.
pub fn measure_tails(items: &mut [Candidate], line: &str, column: usize) {
    for item in items {
        let end = item.to.map_or(0, |units| lsp::column(line, units));
        item.tail = end.saturating_sub(column);
    }
}

fn item(item: CompletionItem) -> Candidate {
    // Правка вставки: диапазон замены или пара "вставить/заменить" с общим началом. Вариант
    // заменяет слово целиком, поэтому конец - у замены.
    let (edit, range) = match &item.text_edit {
        Some(CompletionTextEdit::Edit(edit)) => (Some(&edit.new_text), Some(edit.range)),
        Some(CompletionTextEdit::InsertAndReplace(edit)) => {
            (Some(&edit.new_text), Some(edit.replace))
        }
        None => (None, None),
    };
    let template = (edit.or(item.insert_text.as_ref())).unwrap_or(&item.label);
    let (insert_text, caret) = match item.insert_text_format {
        Some(InsertTextFormat::SNIPPET) => snippet(template),
        _ => (template.to_owned(), None),
    };
    let start_column = range.map(|range| lsp::utf16_position(range.start).column);
    let end_column = range.map(|range| lsp::utf16_position(range.end).column);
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
        to: end_column,
        tail: 0,
        keyword: kind == Some(CompletionItemKind::KEYWORD),
        phrase: false,
        kind,
        edits,
    }
}

/// Текст шаблона вставки (`name($1)$0`, `${1:value}`) без меток и место курсора: первая
/// метка по порядку в тексте, с текстом-заполнителем - выделенным. Из выбора `${1|a,b|}` берётся
/// первый вариант, а вместо переменной (`$TM_FILENAME`, `${VAR:текст}`) - её текст по умолчанию.
pub(super) fn snippet(source: &str) -> (String, Option<(usize, usize)>) {
    let mut snippet = SnippetText {
        signs: source.chars().peekable(),
        text: String::new(),
        length: 0,
        caret: None,
    };
    snippet.read(false);
    let SnippetText {
        text,
        length,
        caret,
        ..
    } = snippet;
    // Курсор в самом конце вставки - там, где он и так встанет.
    let caret = caret.filter(|&(start, end)| start != length || end != length);

    (text, caret)
}

/// Разбор шаблона вставки: остаток шаблона и прочитанный текст с его длиной в символах.
struct SnippetText<'a> {
    signs: Peekable<Chars<'a>>,
    text: String,
    length: usize,
    caret: Option<(usize, usize)>,
}

impl SnippetText<'_> {
    fn push(&mut self, sign: char) {
        self.text.push(sign);
        self.length += 1;
    }

    /// Читает шаблон до конца, а внутри метки (`is_nested`) - до её закрывающей скобки.
    fn read(&mut self, is_nested: bool) {
        while let Some(sign) = self.signs.next() {
            match (sign, self.signs.peek()) {
                ('\\', Some(&escaped)) => {
                    self.signs.next();
                    self.push(escaped);
                }
                ('}', _) if is_nested => return,
                ('$', Some('0'..='9')) => {
                    self.skip_name();
                    self.caret.get_or_insert((self.length, self.length));
                }
                // Имена переменных пишутся прописными: `$this` - обычный текст.
                ('$', Some('A'..='Z' | '_')) => self.skip_name(),
                ('$', Some('{')) => {
                    self.signs.next();
                    self.read_mark();
                }
                _ => self.push(sign),
            }
        }
    }

    fn skip_name(&mut self) {
        let is_name = |sign: &char| sign.is_ascii_alphanumeric() || *sign == '_';
        let is_number = self.signs.peek().is_some_and(char::is_ascii_digit);
        while (self.signs)
            .next_if(|sign| is_name(sign) && (!is_number || sign.is_ascii_digit()))
            .is_some()
        {}
    }

    /// Читает метку или переменную от `${` до её закрывающей скобки.
    fn read_mark(&mut self) {
        let is_number = self.signs.peek().is_some_and(char::is_ascii_digit);
        self.skip_name();
        let start = self.length;
        // Место курсора внутри заполнителя не важнее его самого.
        let outer_caret = self.caret;
        match self.signs.next() {
            Some(':') => self.read(true),
            Some('|') => self.read_choice(),
            // Преобразование текста (`${1/образец/замена/}`) в тексте не видно.
            Some('/') => {
                let (text_len, length) = (self.text.len(), self.length);
                self.read(true);
                self.text.truncate(text_len);
                self.length = length;
            }
            _ => {}
        }
        self.caret = match is_number {
            true => outer_caret.or(Some((start, self.length))),
            false => outer_caret.or(self.caret),
        };
    }

    /// Читает варианты `a,b|}` и оставляет первый.
    fn read_choice(&mut self) {
        let mut is_first = true;
        while let Some(sign) = self.signs.next() {
            let sign = match sign {
                '\\' => self.signs.next().unwrap_or(sign),
                '|' => break,
                ',' => {
                    is_first = false;
                    continue;
                }
                sign => sign,
            };
            if is_first {
                self.push(sign);
            }
        }
        self.signs.next_if_eq(&'}');
    }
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

    #[test]
    fn nested_marks_choices_and_variables_leave_no_signs() {
        let text = |source| snippet(source).0;
        assert_eq!(
            snippet("f(${1:a${2:b}c})$0"),
            ("f(abc)".into(), Some((2, 5)))
        );
        assert_eq!(snippet("${1|a\\,b,c|}.x"), ("a,b.x".into(), Some((0, 3))));
        assert_eq!(text("x${2:\\}\\$1}y"), "x}$1y");
        assert_eq!(
            text("$TM_FILENAME${VAR}-${VAR:по ${1:умолчанию}}"),
            "-по умолчанию"
        );
        assert_eq!(text("${1/(.*)/${1:/upcase}/g}z"), "z");
        assert_eq!(text("$this->${1:a}"), "$this->a");
        assert_eq!(text("a$ $"), "a$ $");
        // Оборванный шаблон не теряет уже прочитанного.
        assert_eq!(text("f(${1:a"), "f(a");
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
        let mut candidates = candidates;
        // Курсор за шестым символом; второй символ - суррогатная пара.
        measure_tails(&mut candidates, "a😀 x foo-bar", 5);
        let tails: Vec<usize> = candidates.iter().map(|it| it.tail).collect();
        assert_eq!(tails, [0, 3]);
    }
}
