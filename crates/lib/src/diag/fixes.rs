//! Быстрые исправления сервера (ответ на `textDocument/codeAction` с видом `quickfix`) и правки
//! файла, взятые из `WorkspaceEdit`.

use std::{cmp::Reverse, collections::HashMap};

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, OneOf, TextDocumentEdit, TextEdit,
};
use pepe_core::{Snapshot, TextPosition};

use super::marks::chars;
use crate::lsp;

/// Быстрое исправление: подпись и само действие сервера.
#[derive(Debug)]
pub struct Fix {
    pub title: String,
    pub action: CodeAction,
}

/// Отбирает быстрые исправления из ответа сервера: действия вида `quickfix` и его подвидов, которые
/// сервер не отключил. Прочие виды и то, что делает только команда, отбрасываются: команд сервера
/// редактор не исполняет.
pub fn fixes(result: Vec<CodeActionOrCommand>) -> Vec<Fix> {
    let fix = |action: CodeActionOrCommand| {
        let CodeActionOrCommand::CodeAction(action) = action else {
            return None;
        };
        let kind = action.kind.as_ref().map(CodeActionKind::as_str);
        let is_quick_fix = kind
            .and_then(|kind| kind.strip_prefix(CodeActionKind::QUICKFIX.as_str()))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));

        // Правок, которых в действии ещё нет, сервер досылает по его данным.
        let is_command_only =
            action.command.is_some() && action.edit.is_none() && action.data.is_none();

        (is_quick_fix && !is_command_only && action.disabled.is_none()).then(|| Fix {
            title: action.title.clone(),
            action,
        })
    };

    result.into_iter().filter_map(fix).collect()
}

/// Правки файла из записи `documentChanges` о нём.
pub(crate) fn edits_of_document(change: &TextDocumentEdit) -> impl Iterator<Item = &TextEdit> {
    change.edits.iter().map(|edit| match edit {
        OneOf::Left(edit) => edit,
        OneOf::Right(annotated) => &annotated.text_edit,
    })
}

/// Начало и конец правки в единицах UTF-16 и новый текст.
pub(crate) fn edit_parts(edit: &TextEdit) -> (TextPosition, TextPosition, String) {
    let range = edit.range;

    (
        lsp::utf16_position(range.start),
        lsp::utf16_position(range.end),
        edit.new_text.clone(),
    )
}

/// Правки `edits` в символах текста `snapshot`, от конца текста к началу: так их принимает
/// `Command::ReplaceElsewhere`. Стоящие на одном месте остаются в порядке сервера.
pub fn edits_from_end(
    snapshot: &Snapshot,
    edits: Vec<(TextPosition, TextPosition, String)>,
) -> Vec<(TextPosition, TextPosition, String)> {
    let mut lines = HashMap::new();
    let mut to_chars = |position: TextPosition| chars(snapshot, position, &mut lines);
    let edits = edits.into_iter();
    let edits = edits.map(|(start, end, text)| (to_chars(start), to_chars(end), text));
    let mut edits: Vec<(usize, (TextPosition, TextPosition, String))> = edits.enumerate().collect();
    edits.sort_by_key(|(index, (start, ..))| Reverse((*start, *index)));

    edits.into_iter().map(|(_, edit)| edit).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn problem(code: &str) -> Value {
        let position = json!({"line": 1, "character": 4});

        json!({"range": {"start": position, "end": position}, "message": "m", "code": code})
    }

    fn action(title: &str, kind: &str, code: &str, edits: Value) -> Value {
        json!({"title": title, "kind": kind, "diagnostics": [problem(code)],
               "edit": {"changes": {"file:///p/a.php": edits}}})
    }

    fn actions(answer: Value) -> Vec<Fix> {
        let parsed = lsp::parse::<lsp_types::request::CodeActionRequest>(answer).flatten();

        fixes(parsed.unwrap_or_default())
    }

    /// В ответе `CodeAction` и `Command` идут вперемешку. Показываются все исправления вида
    /// `quickfix` и его подвидов при любом коде замечания, а команды, в том числе в обёртке
    /// действия, другие виды, действия без вида и отключённые - нет.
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
            {"title": "Install types", "kind": "quickfix",
             "command": {"title": "", "command": "server.install"}},
            {"title": "Resolved later", "kind": "quickfix", "data": 1,
             "command": {"title": "", "command": "server.count"}},
            disabled,
        ]);
        let titles: Vec<String> = actions(answer).into_iter().map(|it| it.title).collect();
        assert_eq!(
            titles,
            ["Add import", "Fix type", "Remove unused", "Resolved later"]
        );
        assert!(actions(Value::Null).is_empty());
    }
}
