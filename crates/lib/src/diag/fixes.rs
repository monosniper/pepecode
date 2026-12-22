//! Быстрые исправления сервера (`textDocument/codeAction`, `quickfix`) и правки файла из
//! `WorkspaceEdit`.

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, DocumentChangeOperation, DocumentChanges,
    OneOf, TextDocumentEdit, TextEdit, Uri, WorkspaceEdit,
};
use pepe_core::TextPosition;

use crate::lsp;

/// Быстрое исправление: подпись и само действие сервера.
#[derive(Debug)]
pub struct Fix {
    pub title: String,
    pub action: CodeAction,
}

/// Быстрые исправления из ответа сервера: действия вида `quickfix` и его подвидов, не отключённые
/// сервером; команды без действия и прочие виды не показываются.
pub fn fixes(result: Vec<CodeActionOrCommand>) -> Vec<Fix> {
    let fix = |action: CodeActionOrCommand| {
        let CodeActionOrCommand::CodeAction(action) = action else {
            return None;
        };
        let kind = action.kind.as_ref().map(CodeActionKind::as_str);
        let quick = kind
            .and_then(|kind| kind.strip_prefix(CodeActionKind::QUICKFIX.as_str()))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));

        (quick && action.disabled.is_none()).then(|| Fix {
            title: action.title.clone(),
            action,
        })
    };

    result.into_iter().filter_map(fix).collect()
}

/// Правки файла с адресом `uri` из `edit` (`changes`, `documentChanges` правками или
/// операциями): места в единицах UTF-16 и текст, в порядке сервера.
pub fn text_edits(edit: &WorkspaceEdit, uri: &Uri) -> Vec<(TextPosition, TextPosition, String)> {
    // `documentChanges` заменяет `changes`: по протоколу сервер шлёт одно из двух.
    let changed = (edit.changes.as_ref())
        .filter(|_| edit.document_changes.is_none())
        .and_then(|changes| changes.get(uri));
    let documents: Vec<&TextDocumentEdit> = match &edit.document_changes {
        Some(DocumentChanges::Edits(list)) => list.iter().collect(),
        Some(DocumentChanges::Operations(list)) => (list.iter())
            .filter_map(|operation| match operation {
                DocumentChangeOperation::Edit(edit) => Some(edit),
                DocumentChangeOperation::Op(_) => None,
            })
            .collect(),
        None => Vec::new(),
    };
    let documents = (documents.into_iter())
        .filter(|change| change.text_document.uri == *uri)
        .flat_map(|change| &change.edits)
        .map(|edit| match edit {
            OneOf::Left(edit) => edit,
            OneOf::Right(annotated) => &annotated.text_edit,
        });
    let one = |edit: &TextEdit| {
        let range = edit.range;

        (
            lsp::utf16_position(range.start),
            lsp::utf16_position(range.end),
            edit.new_text.clone(),
        )
    };

    (changed.into_iter().flatten().chain(documents))
        .map(one)
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn problem(code: &str) -> Value {
        let at = json!({"line": 1, "character": 4});

        json!({"range": {"start": at, "end": at}, "message": "m", "code": code})
    }

    fn action(title: &str, kind: &str, code: &str, edits: Value) -> Value {
        json!({"title": title, "kind": kind, "diagnostics": [problem(code)],
               "edit": {"changes": {"file:///p/a.php": edits}}})
    }

    fn insert(line: usize, text: &str) -> Value {
        let at = json!({"line": line, "character": 0});

        json!({"range": {"start": at, "end": at}, "newText": text})
    }

    fn actions(answer: Value) -> Vec<Fix> {
        let parsed = lsp::parse::<lsp_types::request::CodeActionRequest>(answer).flatten();

        fixes(parsed.unwrap_or_default())
    }

    /// Ответ - `CodeAction` и `Command` вперемешку: показываются все исправления вида
    /// `quickfix` и его подвидов при любом коде замечания; команды, другие виды, действия без
    /// вида и отключённые - нет.
    #[test]
    fn every_quick_fix_of_the_server_is_offered() {
        let disabled = json!({"title": "Disabled", "kind": "quickfix",
            "disabled": {"reason": "r"}});
        let answer = json!([
            action("Add import", "quickfix", "a", json!([])),
            action("Make protected", "refactor.rewrite", "", json!([])),
            action("Fix type", "quickfix", "b", json!([])),
            {"title": "By command", "command": "server.do", "arguments": []},
            action("Fix all", "source.fixAll", "", json!([])),
            action("Remove unused", "quickfix.unused", "", json!([])),
            action("Not a fix", "quickfixes", "", json!([])),
            {"title": "No kind"},
            disabled,
        ]);
        let titles: Vec<String> = actions(answer).into_iter().map(|it| it.title).collect();
        assert_eq!(titles, ["Add import", "Fix type", "Remove unused"]);
        assert!(actions(Value::Null).is_empty());
    }

    /// Правки файла приходят в `changes`, в `documentChanges` списком `TextDocumentEdit`
    /// (с `AnnotatedTextEdit`) или операциями; правки других файлов не применяются.
    #[test]
    fn workspace_edit_is_read_in_all_its_shapes() {
        let uri: Uri = "file:///p/a.php".parse().unwrap();
        let edits = |edit: Value| {
            let edit: WorkspaceEdit = serde_json::from_value(edit).unwrap();
            let lines = text_edits(&edit, &uri).into_iter();

            lines
                .map(|(start, _, text)| (start.line, text))
                .collect::<Vec<_>>()
        };
        let document = |uri: &str| json!({"uri": uri, "version": null});
        let annotated = json!({"range": insert(2, "")["range"], "newText": "b",
            "annotationId": "import"});
        let listed = json!({"documentChanges": [
            {"textDocument": document("file:///p/a.php"), "edits": [insert(1, "a"), annotated]},
            {"textDocument": document("file:///p/other.php"), "edits": [insert(0, "x")]},
        ], "changeAnnotations": {"import": {"label": "use"}}});
        assert_eq!(edits(listed), [(1, "a".into()), (2, "b".into())]);
        let operations = json!({"documentChanges": [
            {"kind": "create", "uri": "file:///p/new.php"},
            {"textDocument": document("file:///p/a.php"), "edits": [insert(3, "c")]},
            {"kind": "rename", "oldUri": "file:///p/x.php", "newUri": "file:///p/y.php"},
        ]});
        assert_eq!(edits(operations), [(3, "c".into())]);
        let changes = json!({"changes": {"file:///p/a.php": [insert(4, "d")],
            "file:///p/other.php": [insert(0, "x")]}});
        assert_eq!(edits(changes), [(4, "d".into())]);
        let both = json!({"changes": {"file:///p/a.php": [insert(4, "d")]}, "documentChanges": [
            {"textDocument": document("file:///p/a.php"), "edits": [insert(4, "d")]},
        ]});
        assert_eq!(edits(both), [(4, "d".into())]);
        assert!(edits(json!({})).is_empty());
    }
}
