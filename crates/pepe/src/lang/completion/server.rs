//! Варианты языкового сервера: разбор ответа, вставляемый текст и место курсора в шаблоне.

use pepe_core::Cursor;
use serde_json::Value;

use super::Item;

/// Варианты из ответа языкового сервера на `textDocument/completion`: список или объект со
/// списком в `items`, по порядку `sortText`.
pub(super) fn items(result: &Value) -> Vec<Item> {
    let list = result
        .get("items")
        .unwrap_or(result)
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut sorted: Vec<&Value> = list.iter().collect();
    let order = |item: &Value| {
        let text = item.get("sortText").or_else(|| item.get("label"));

        text.and_then(Value::as_str).unwrap_or_default().to_owned()
    };
    sorted.sort_by_cached_key(|item| order(item));

    sorted.into_iter().filter_map(item).collect()
}

fn item(value: &Value) -> Option<Item> {
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    let label = text("label")?.to_owned();
    let edit = value.get("textEdit");
    let raw = edit
        .and_then(|edit| edit.get("newText"))
        .and_then(Value::as_str)
        .or_else(|| text("insertText"))
        .unwrap_or(&label);
    let (insert, caret) = match value.get("insertTextFormat").and_then(Value::as_u64) {
        Some(2) => snippet(raw),
        _ => (raw.to_owned(), None),
    };
    let range = |range: &Value| {
        let point = |name: &str| {
            let point = range.get(name)?;
            let number = |key: &str| Some(point.get(key)?.as_u64()? as usize);

            Some(Cursor {
                line: number("line")?,
                column: number("character")?,
            })
        };

        Some((point("start")?, point("end")?))
    };
    let from = edit
        .and_then(|edit| edit.get("range").or_else(|| edit.get("insert")))
        .and_then(range)
        .map(|(start, _)| start.column);
    let edits = value
        .get("additionalTextEdits")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|edit| {
            // Диапазон с концом раньше начала сервер прислать не вправе: такая правка отброшена.
            let (start, end) = range(edit.get("range")?).filter(|(start, end)| start <= end)?;

            Some((start, end, edit.get("newText")?.as_str()?.to_owned()))
        })
        .collect();
    // У класса, интерфейса и перечисления пояснение - пространство имён, у остальных - тип.
    let kind = value.get("kind").and_then(Value::as_u64);
    let space = value
        .pointer("/labelDetails/description")
        .and_then(Value::as_str)
        .filter(|_| matches!(kind, Some(7 | 8 | 13 | 22)));
    let hint: String = space
        .or_else(|| text("detail"))
        .unwrap_or_default()
        .chars()
        .take(40)
        .collect();

    Some(Item {
        filter: text("filterText").unwrap_or(&label).to_owned(),
        label,
        hint,
        text: insert,
        caret,
        from,
        // Вид 14 - ключевое слово.
        keyword: kind == Some(14),
        phrase: false,
        kind,
        edits,
    })
}

/// Текст шаблона вставки (`name($1)$0`, `${1:value}`) без меток и место курсора: первая
/// метка по порядку в тексте, с текстом-заполнителем - выделенным.
pub(super) fn snippet(source: &str) -> (String, Option<(usize, usize)>) {
    let mut text = String::new();
    let mut caret = None;
    let mut signs = source.chars().peekable();
    let mut count = 0;
    while let Some(sign) = signs.next() {
        match sign {
            '\\' => {
                if let Some(next) = signs.next() {
                    text.push(next);
                    count += 1;
                }
            }
            '$' if signs.peek().is_some_and(char::is_ascii_digit) => {
                while signs.next_if(char::is_ascii_digit).is_some() {}
                caret.get_or_insert((count, count));
            }
            '$' if signs.peek() == Some(&'{') => {
                signs.next();
                while signs.next_if(char::is_ascii_digit).is_some() {}
                signs.next_if_eq(&':');
                let begin = count;
                // Заполнитель до закрывающей скобки; вложенные метки не разбираются.
                for inner in signs.by_ref() {
                    if inner == '}' {
                        break;
                    }
                    text.push(inner);
                    count += 1;
                }
                caret.get_or_insert((begin, count));
            }
            _ => {
                text.push(sign);
                count += 1;
            }
        }
    }
    // Курсор в самом конце вставки - там, где он и так встанет.
    let caret = caret.filter(|&(from, to)| from != count || to != count);

    (text, caret)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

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
    fn server_answer_keeps_its_order_and_imports() {
        let answer = json!({"isIncomplete": true, "items": [
            {"label": "PublicIp", "kind": 7, "sortText": "b2", "insertText": "PublicIp",
             "labelDetails": {"description": "Integration\\Hook"},
             "additionalTextEdits": [{"range": {"start": {"line": 7, "character": 0},
                 "end": {"line": 7, "character": 0}}, "newText": "use Integration\\Hook\\PublicIp;\n"}]},
            {"label": "public", "kind": 14, "sortText": "3_043_public", "insertText": "public"},
        ]});
        let found = items(&answer);
        assert_eq!(found[0].label, "public");
        assert!(found[0].keyword);
        assert_eq!(found[1].hint, "Integration\\Hook");
        assert_eq!(found[1].edits[0].0, Cursor { line: 7, column: 0 });
        let backwards = json!({"items": [{"label": "A", "additionalTextEdits": [
            {"range": {"start": {"line": 7, "character": 0}, "end": {"line": 6, "character": 0}},
             "newText": "use A;\n"}]}]});
        assert!(items(&backwards)[0].edits.is_empty());
    }
}
