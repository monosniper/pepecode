//! Переименование символа: что сервер предлагает переименовать и какие правки файлов он прислал.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use lsp_types::{
    DocumentChangeOperation, DocumentChanges, PrepareRenameResponse, Range, TextDocumentEdit,
    TextEdit, WorkspaceEdit,
};
use pepe_core::TextPosition;

use super::utf16_position;
use crate::diag::fixes::{edit_parts, edits_of_document};

/// Что переименует сервер в спрошенном месте.
#[derive(Clone, Debug, PartialEq)]
pub enum RenameTarget {
    /// Текст от `start` до `end` в единицах UTF-16. `placeholder` - имя, с которого начинают
    /// правку; без него это сам текст.
    Range {
        start: TextPosition,
        end: TextPosition,
        placeholder: Option<String>,
    },
    /// Слово в этом месте.
    Word,
    Nothing,
}

pub fn rename_target(response: Option<PrepareRenameResponse>) -> RenameTarget {
    let range_target = |range: Range, placeholder| RenameTarget::Range {
        start: utf16_position(range.start),
        end: utf16_position(range.end),
        placeholder,
    };
    match response {
        None => RenameTarget::Nothing,
        Some(PrepareRenameResponse::Range(range)) => range_target(range, None),
        Some(PrepareRenameResponse::RangeWithPlaceholder { range, placeholder }) => {
            range_target(range, Some(placeholder))
        }
        Some(PrepareRenameResponse::DefaultBehavior { default_behavior }) => match default_behavior
        {
            true => RenameTarget::Word,
            false => RenameTarget::Nothing,
        },
    }
}

/// Правки одного файла: начало и конец в единицах UTF-16 и новый текст.
#[derive(Clone, Debug, PartialEq)]
pub struct FileEdits {
    pub path: PathBuf,
    pub edits: Vec<(TextPosition, TextPosition, String)>,
}

/// Почему правки сервера не применить.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsupportedEdit {
    /// Создать, переименовать или удалить файл.
    FileOperation,
    /// Правка не файла этой машины.
    NotFile,
}

/// Правки файлов по порядку путей; один файл бывает записан адресами по-разному (`%20` и пробел).
/// Повторы одной замены убираются. Если применить можно не всё, не возвращается ничего:
/// переименованное наполовину имя ломает код.
pub fn file_edits<'edit>(edit: &'edit WorkspaceEdit) -> Result<Vec<FileEdits>, UnsupportedEdit> {
    // Правки по адресам файлов; об одном файле бывает несколько записей.
    let mut edits_by_uri: BTreeMap<&str, Vec<&TextEdit>> = BTreeMap::new();
    let mut add_document = |document: &'edit TextDocumentEdit| {
        let edits = edits_by_uri.entry(document.text_document.uri.as_str());

        edits.or_default().extend(edits_of_document(document));
    };
    match &edit.document_changes {
        Some(DocumentChanges::Edits(documents)) => documents.iter().for_each(add_document),
        Some(DocumentChanges::Operations(operations)) => {
            for operation in operations {
                match operation {
                    DocumentChangeOperation::Edit(document) => add_document(document),
                    DocumentChangeOperation::Op(_) => return Err(UnsupportedEdit::FileOperation),
                }
            }
        }
        None => {
            for (uri, edits) in edit.changes.iter().flatten() {
                edits_by_uri.entry(uri.as_str()).or_default().extend(edits);
            }
        }
    }
    let mut files: BTreeMap<PathBuf, Vec<&TextEdit>> = BTreeMap::new();
    for (uri, edits) in edits_by_uri {
        let path = super::path(uri).ok_or(UnsupportedEdit::NotFile)?;
        files.entry(path).or_default().extend(edits);
    }
    let without_repeats = |edits: Vec<&TextEdit>| {
        let mut replacements = BTreeSet::new();

        (edits.into_iter())
            .map(edit_parts)
            .filter(|edit| edit.0 == edit.1 || replacements.insert(edit.clone()))
            .collect::<Vec<_>>()
    };
    let files = (files.into_iter()).map(|(path, edits)| (path, without_repeats(edits)));
    let files = files.filter(|(_, edits)| !edits.is_empty());

    Ok(files
        .map(|(path, edits)| FileEdits { path, edits })
        .collect())
}

#[cfg(test)]
mod tests {
    use lsp_types::request::PrepareRenameRequest;
    use serde_json::{Value, json};

    use super::*;

    fn range(line: usize, start: usize, end: usize) -> Value {
        json!({"start": {"line": line, "character": start},
               "end": {"line": line, "character": end}})
    }

    fn position(line: usize, column: usize) -> TextPosition {
        TextPosition { line, column }
    }

    #[test]
    fn target_is_read_in_all_its_shapes() {
        let target = |answer: Value| {
            rename_target(crate::lsp::parse::<PrepareRenameRequest>(answer).flatten())
        };
        let range_target = |placeholder: Option<&str>| RenameTarget::Range {
            start: position(1, 2),
            end: position(1, 5),
            placeholder: placeholder.map(str::to_owned),
        };
        assert_eq!(target(range(1, 2, 5)), range_target(None));
        assert_eq!(
            target(json!({"range": range(1, 2, 5), "placeholder": "имя"})),
            range_target(Some("имя"))
        );
        assert_eq!(target(json!({"defaultBehavior": true})), RenameTarget::Word);
        assert_eq!(
            target(json!({"defaultBehavior": false})),
            RenameTarget::Nothing
        );
        assert_eq!(target(Value::Null), RenameTarget::Nothing);
    }

    #[test]
    fn edits_are_grouped_by_file_and_repeats_are_dropped() {
        let parse = |edit: Value| file_edits(&serde_json::from_value(edit).unwrap());
        let edit = |start: usize| json!({"range": range(0, start, start + 1), "newText": "b"});
        let of_file = |path: &str, starts: &[usize]| FileEdits {
            path: path.into(),
            edits: (starts.iter())
                .map(|&start| (position(0, start), position(0, start + 1), "b".to_owned()))
                .collect(),
        };
        let expected = Ok(vec![
            of_file("/p/a b.rs", &[4]),
            of_file("/p/c.rs", &[1, 7]),
        ]);
        let changes = json!({"changes": {
            "file:///p/c.rs": [edit(1), edit(7), edit(1)],
            "file:///p/a%20b.rs": [edit(4)],
            "file:///p/empty.rs": [],
        }});
        assert_eq!(parse(changes), expected);
        let document = |uri: &str, edits: Value| {
            json!({"textDocument": {"uri": uri, "version": null},
                   "edits": edits})
        };
        let documents = json!([
            document("file:///p/c.rs", json!([edit(1)])),
            document("file:///p/a%20b.rs", json!([edit(4)])),
            document("file:///p/c.rs", json!([edit(7)])),
        ]);
        assert_eq!(parse(json!({"documentChanges": documents})), expected);
        let operation = json!({"kind": "rename", "oldUri": "file:///p/c.rs",
            "newUri": "file:///p/d.rs"});
        let mut with_operation = documents.as_array().unwrap().clone();
        with_operation.push(operation);
        assert_eq!(
            parse(json!({"documentChanges": with_operation})),
            Err(UnsupportedEdit::FileOperation)
        );
        assert_eq!(
            parse(json!({"changes": {"untitled:x": [edit(1)]}})),
            Err(UnsupportedEdit::NotFile)
        );
        assert_eq!(parse(json!({})), Ok(Vec::new()));
    }

    /// Правки файла приходят в `changes` или в `documentChanges`: списком документов (с
    /// `AnnotatedTextEdit`) либо операциями. Если есть оба поля, берётся второе.
    #[test]
    fn edits_are_read_in_all_their_shapes() {
        let edit = |start: usize| json!({"range": range(0, start, start + 1), "newText": "b"});
        let starts = |edit: Value| -> Vec<usize> {
            let files = file_edits(&serde_json::from_value(edit).unwrap()).unwrap();
            let edits = files.into_iter().flat_map(|file| file.edits);

            edits.map(|(start, ..)| start.column).collect()
        };
        let document = |edits: Value| json!({"textDocument": {"uri": "file:///p/a.php", "version": null}, "edits": edits});
        let mut annotated = edit(4);
        annotated["annotationId"] = json!("import");
        let annotations = json!({"import": {"label": "use"}});
        let documents = json!([document(json!([edit(1), annotated]))]);
        assert_eq!(
            starts(json!({"documentChanges": documents, "changeAnnotations": annotations})),
            [1, 4]
        );
        let both_forms = json!({"changes": {"file:///p/a.php": [edit(7)]},
            "documentChanges": [document(json!([edit(4)]))]});
        assert_eq!(starts(both_forms), [4]);
    }

    #[test]
    fn one_file_under_two_addresses_is_edited_once() {
        let edit = |start: usize| json!([{"range": range(0, start, start + 1), "newText": "b"}]);
        let changes = json!({"changes": {
            "file:///p/%D0%B0%20b.rs": edit(0),
            "file:///p/%d0%b0%20b.rs": edit(4),
        }});
        let files = file_edits(&serde_json::from_value(changes).unwrap()).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, PathBuf::from("/p/а b.rs"));
        assert_eq!(files[0].edits.len(), 2);
    }
}
