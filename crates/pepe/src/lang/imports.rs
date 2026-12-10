//! Недостающий `use` (PHP): действия импорта сервера у курсора (`textDocument/codeAction`) по
//! Alt+Enter и пункту меню по правой кнопке - `offer_imports`; одно - сразу, несколько - списком
//! выбора; правка действия (`WorkspaceEdit`, без неё - `codeAction/resolve`) - тексту вкладки.

use std::path::{Path, PathBuf};

use lsp_types::{
    CodeAction, CodeActionContext, CodeActionKind, CodeActionOrCommand, CodeActionParams,
    Diagnostic, DocumentChangeOperation, DocumentChanges, NumberOrString, OneOf,
    PartialResultParams, TextDocumentEdit, TextDocumentPositionParams, TextEdit, Uri,
    WorkDoneProgressParams, WorkspaceEdit, request::CodeActionResolveRequest,
};
use pepe_core::{Command, Cursor};

use crate::app::App;
use crate::chrome::menu::{Item, Kind as MenuKind, Menu};
use crate::editor::commands::ScrollAfter;
use crate::lsp::{
    self,
    language_servers::{Kind, PendingRequest, Question, send},
};
use crate::text::{Text, t};

/// Код замечания PHPantom о классе, которого нет в пространстве имён файла и в его `use`.
const UNKNOWN_CLASS: &str = "unknown_class";
/// Вид действия "импортировать все недостающие классы".
const ALL_IMPORTS: CodeActionKind = CodeActionKind::new("source.addMissingImports");

/// Действие импорта: подпись и само действие сервера.
pub(crate) struct Import {
    pub(crate) title: String,
    action: CodeAction,
}

/// Файл, номер текста и место, о которых спросили действия.
pub(crate) type ImportsQuery = (PathBuf, u64, Cursor);

/// Действия импорта из ответа сервера: исправления замечания о неизвестном классе и "импортировать
/// все"; остальные действия (рефакторинги, другие исправления, команды) не показываются.
pub(crate) fn imports(result: Vec<CodeActionOrCommand>) -> Vec<Import> {
    let import = |action: CodeActionOrCommand| {
        let CodeActionOrCommand::CodeAction(action) = action else {
            return None;
        };
        let fixes = (action.diagnostics.iter().flatten()).any(|problem| {
            matches!(&problem.code, Some(NumberOrString::String(code)) if code == UNKNOWN_CLASS)
        });
        let kind = action.kind.as_ref();
        let wanted =
            (kind == Some(&CodeActionKind::QUICKFIX) && fixes) || kind == Some(&ALL_IMPORTS);

        wanted.then(|| Import {
            title: action.title.clone(),
            action,
        })
    };

    result.into_iter().filter_map(import).collect()
}

/// Правки файла с адресом `uri` из `edit` (`changes`, `documentChanges` правками или
/// операциями): места в единицах UTF-16 и текст, в порядке сервера.
fn text_edits(edit: &WorkspaceEdit, uri: &Uri) -> Vec<(Cursor, Cursor, String)> {
    let changed = (edit.changes.as_ref()).and_then(|changes| changes.get(uri));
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
            lsp::point(range.start),
            lsp::point(range.end),
            edit.new_text.clone(),
        )
    };

    (changed.into_iter().flatten().chain(documents))
        .map(one)
        .collect()
}

impl App {
    /// Alt+Enter и пункт меню: спрашивает у сервера действия импорта у курсора показанной
    /// вкладки. Сервер их не даёт - подсказка у курсора.
    pub(crate) fn offer_imports(&mut self) {
        let index = self.tabs.active();
        let Some(editor) = self
            .tabs
            .get(index)
            .filter(|editor| editor.buffer().is_supported())
        else {
            return;
        };
        let service = (self.language(index))
            .and_then(|language| Some((language, self.lsp.ready(language, false)?)))
            .filter(|(_, service)| service.abilities.actions);
        let Some((language, service)) = service else {
            return self.nav_tip(t(Text::NothingToImport));
        };
        service.cancel(|asked| matches!(asked, PendingRequest::Imports(..)));
        let mut question =
            Question::at(editor, language, Kind::Imports(Vec::new()), editor.cursor());
        let (line, column) = question.position;
        let problems = (self.lang.problems).served_at(&question.file, Cursor { line, column });
        question.kind = Kind::Imports(problems);
        send(service, question, Some(editor.buffer()));
    }

    /// Ответ о действиях у места `at` файла `file` с номером текста `revision`: одно действие
    /// импорта применяется, несколько - список выбора у курсора. Ответ о другом месте или тексте
    /// отбрасывается.
    pub(crate) fn answered_imports(
        &mut self,
        (file, revision, at): ImportsQuery,
        result: Vec<CodeActionOrCommand>,
    ) {
        if !self.still_at(&file, revision, Some(at)) {
            return;
        }
        let mut list = imports(result);
        match list.len() {
            0 => self.nav_tip(t(Text::NothingToImport)),
            1 => self.import((file, revision, at), list.remove(0)),
            _ => {
                let Some(spot) = self.spot(at) else {
                    return;
                };
                let rows = (list.iter())
                    .map(|import| Item::plain(import.title.clone(), ""))
                    .collect();
                let kind = MenuKind::Imports((file, revision, at), list);
                self.show_menu(Menu::new(spot, rows, kind));
            }
        }
    }

    /// Применяет действие импорта `import`, спрошенное о месте `asking`; действие без правки
    /// сервер достраивает (`codeAction/resolve`).
    pub(crate) fn import(&mut self, asking: ImportsQuery, import: Import) {
        if let Some(edit) = &import.action.edit {
            return self.apply_edit(&asking.0, asking.1, edit);
        }
        let language = self.language(self.tabs.active());
        let Some(service) = language.and_then(|language| self.lsp.ready(language, false)) else {
            return;
        };
        let id = (service.server).request::<CodeActionResolveRequest>(import.action);
        service
            .asked
            .insert(id, PendingRequest::Resolved(asking.0, asking.1));
    }

    /// Достроенное сервером действие для файла `file` с номером текста `revision`.
    pub(crate) fn resolved(&mut self, file: PathBuf, revision: u64, action: Option<CodeAction>) {
        if let Some(edit) = action.and_then(|action| action.edit) {
            self.apply_edit(&file, revision, &edit);
        }
    }

    /// Показан файл `file` с текстом `revision`, а курсор (если `at`) - на том же месте.
    fn still_at(&self, file: &Path, revision: u64, at: Option<Cursor>) -> bool {
        self.tabs.shown().is_some_and(|editor| {
            let buffer = editor.buffer();

            buffer.path() == file
                && buffer.revision() == revision
                && at.is_none_or(|at| editor.cursor() == at)
        })
    }

    /// Правки `edit` показанного файла `file` с текстом `revision` - одним шагом отмены; правки
    /// других файлов не применяются.
    fn apply_edit(&mut self, file: &Path, revision: u64, edit: &WorkspaceEdit) {
        if !self.still_at(file, revision, None) {
            return;
        }
        let Some(editor) = self.tabs.shown() else {
            return;
        };
        let chars = |at: Cursor| lsp::cursor(editor.buffer(), at.line, at.column);
        let mut edits: Vec<(usize, (Cursor, Cursor, String))> = (text_edits(edit, &lsp::uri(file)))
            .into_iter()
            .map(|(start, end, text)| (chars(start), chars(end), text))
            .enumerate()
            .collect();
        // С конца к началу: правки на одном месте идут в порядке сервера.
        edits.sort_by_key(|(order, (start, ..))| std::cmp::Reverse((*start, *order)));
        let edits = edits.into_iter().map(|(_, edit)| edit).collect();
        self.apply_silently(Command::Replace(edits), ScrollAfter::Stay);
        self.redraw();
    }
}

/// Параметры вопроса о действиях импорта у места `at` (строка и позиция UTF-16) с замечаниями
/// сервера `problems` у него.
pub(crate) fn params(
    at: TextDocumentPositionParams,
    problems: Vec<Diagnostic>,
) -> CodeActionParams {
    let point = lsp_types::Range::new(at.position, at.position);

    CodeActionParams {
        text_document: at.text_document,
        range: point,
        context: CodeActionContext {
            diagnostics: problems,
            only: Some(vec![CodeActionKind::QUICKFIX, ALL_IMPORTS]),
            trigger_kind: None,
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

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

    fn actions(answer: Value) -> Vec<Import> {
        let parsed = lsp::parse::<lsp_types::request::CodeActionRequest>(answer).flatten();

        imports(parsed.unwrap_or_default())
    }

    /// Ответ - `CodeAction` и `Command` вперемешку; команды не показываются.
    #[test]
    fn only_import_actions_are_offered() {
        let answer = json!([
            action("Import `A\\B`", "quickfix", UNKNOWN_CLASS, json!([])),
            action("Make protected", "refactor.rewrite", "", json!([])),
            action("Fix type", "quickfix", "type_mismatch_return", json!([])),
            {"title": "Import by command", "command": "phpantom.import", "arguments": ["A\\B"]},
            action("Import all missing classes", ALL_IMPORTS.as_str(), "", json!([])),
        ]);
        let titles: Vec<String> = actions(answer).into_iter().map(|it| it.title).collect();
        assert_eq!(titles, ["Import `A\\B`", "Import all missing classes"]);
        assert!(actions(Value::Null).is_empty());
    }

    /// Ответы PHPantom 1.1.0 на `core_backend` (`user_rights.php` без `use` интерфейса): исправление
    /// несёт только замечания из контекста вопроса, без них оно не отличимо от прочих.
    #[test]
    fn question_carries_the_unknown_class_problem_under_the_cursor() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\n");
        let uri = lsp::uri(app.tabs[0].buffer().path());
        let range = json!({"start": {"line": 99, "character": 62},
                           "end": {"line": 99, "character": 87}});
        let problem = json!({"range": range, "severity": 2, "code": UNKNOWN_CLASS,
            "source": "phpantom",
            "message": "Class Libs\\Account\\Base\\RightsRepositoryInterface not found"});
        let other = json!({"range": {"start": {"line": 99, "character": 30},
            "end": {"line": 99, "character": 50}}, "severity": 1, "message": "x"});
        let published = json!({"uri": uri, "diagnostics": [problem, other]});
        app.diagnosed(1, serde_json::from_value(published).unwrap());
        let file = app.tabs[0].buffer().path().to_owned();
        let at = |column| {
            app.lang
                .problems
                .served_at(&file, Cursor { line: 99, column })
        };
        let sent = at(67);
        assert_eq!(at(87), sent, "курсор в конце имени");
        assert!(at(61).is_empty() && at(40).is_empty());
        let position = lsp_types::Position::new(99, 67);
        let document = lsp_types::TextDocumentIdentifier::new(uri.clone());
        let asked = params(TextDocumentPositionParams::new(document, position), sent);
        let asked = serde_json::to_value(asked).unwrap();
        assert_eq!(
            asked.pointer("/context/diagnostics/0/code"),
            Some(&json!(UNKNOWN_CLASS))
        );
        assert_eq!(asked.pointer("/context/diagnostics/0/range"), Some(&range));
        assert_eq!(
            asked.pointer("/context/only"),
            Some(&json!(["quickfix", "source.addMissingImports"]))
        );
        let fix = |diagnostics: Value| {
            json!([{"title": "Import `CrmAuth\\Interfaces\\Repository\\RightsRepositoryInterface`",
                "kind": "quickfix", "isPreferred": true, "diagnostics": diagnostics,
                "edit": {"changes": {uri.as_str(): [insert(36, "use X;\n")]}}}])
        };
        assert_eq!(
            actions(fix(asked["context"]["diagnostics"].clone())).len(),
            1
        );
        assert!(actions(fix(Value::Null)).is_empty());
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
        assert!(edits(json!({})).is_empty());
    }

    #[test]
    fn chosen_import_adds_its_lines_in_the_server_order() {
        let text = "<?php\n\nnamespace P;\n\nclass A extends Б\n{\n    use 😀;\n}\n";
        let (mut app, _events) = crate::app::tests::with_tab("a.php", text);
        let file = app.tabs[0].buffer().path().to_owned();
        let revision = app.tabs[0].buffer().revision();
        let uri = lsp::uri(&file);
        let edits = json!([insert(3, "\nuse X\\Б;\n"), insert(3, "use X\\C;\n")]);
        let edit = json!({"documentChanges": [{"textDocument": {"uri": uri, "version": 1},
            "edits": edits}], "changes": {"file:///other.php": [insert(0, "x")]}});
        let at = app.tabs[0].cursor();
        let import = Import {
            title: String::new(),
            action: serde_json::from_value(json!({"title": "", "edit": edit})).unwrap(),
        };
        app.import((file.clone(), revision, at), import);
        let expected = "<?php\n\nnamespace P;\n\nuse X\\Б;\nuse X\\C;\n\nclass A extends Б\n{\n    use 😀;\n}\n";
        assert_eq!(crate::app::tests::text(&app), expected);
        // Ответ о прежнем тексте ничего не правит.
        app.answered_imports((file, revision, at), Vec::new());
        assert_eq!(crate::app::tests::text(&app), expected);
    }

    #[test]
    fn alt_enter_asks_the_server_and_several_imports_are_a_list_to_choose() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\nnew B;\n");
        app.split.screen = Some(crate::editor::layout::Screen {
            width: 1000,
            height: 700,
            factor: 1.0,
            maximized: false,
        });
        app.offer_imports();
        assert!(app.lang.defs.nav_hint.is_some(), "без сервера - подсказка");
        let abilities = crate::lsp::language_servers::ServerCapabilities {
            actions: true,
            ..Default::default()
        };
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        app.offer_imports();
        let asked = (app.lsp.service(&command).unwrap().asked.values())
            .any(|asked| matches!(asked, PendingRequest::Imports(..)));
        assert!(asked);
        let (file, revision) = (
            app.tabs[0].buffer().path().to_owned(),
            app.tabs[0].buffer().revision(),
        );
        let at = app.tabs[0].cursor();
        let uri = lsp::uri(&file);
        let choice = |name: &str| {
            json!({"title": name, "kind": "quickfix", "diagnostics": [problem(UNKNOWN_CLASS)],
                   "edit": {"changes": {uri.as_str(): [insert(1, &format!("use {name};\n"))]}}})
        };
        let answer = lsp::parse::<lsp_types::request::CodeActionRequest>(json!([
            choice("X\\B"),
            choice("Y\\B")
        ]));
        app.answered_imports((file, revision, at), answer.flatten().unwrap());
        let listed = app
            .chrome
            .menu()
            .is_some_and(|menu| matches!(menu.kind, MenuKind::Imports(..)));
        assert!(listed, "несколько вариантов - список");
        app.choose_menu(Some(1), false);
        assert_eq!(crate::app::tests::text(&app), "<?php\nuse Y\\B;\nnew B;\n");
    }
}
