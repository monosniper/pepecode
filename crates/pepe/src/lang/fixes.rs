//! Быстрые исправления сервера у курсора (`textDocument/codeAction`, `quickfix`) по Alt+Enter -
//! `offer_fixes`; одно - сразу, несколько - списком выбора; правка действия (`WorkspaceEdit`,
//! без неё - `codeAction/resolve`) - тексту вкладки.

use std::path::{Path, PathBuf};

use lsp_types::{
    CodeAction, CodeActionContext, CodeActionKind, CodeActionOrCommand, CodeActionParams,
    Diagnostic, DocumentChangeOperation, DocumentChanges, OneOf, PartialResultParams,
    TextDocumentEdit, TextDocumentPositionParams, TextEdit, Uri, WorkDoneProgressParams,
    WorkspaceEdit, request::CodeActionResolveRequest,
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

/// Быстрое исправление: подпись и само действие сервера.
pub(crate) struct Fix {
    pub(crate) title: String,
    action: CodeAction,
}

/// Файл, номер текста и место, о которых спросили исправления.
pub(crate) type FixesQuery = (PathBuf, u64, Cursor);

/// Быстрые исправления из ответа сервера: действия вида `quickfix` и его подвидов, не отключённые
/// сервером; команды без действия и прочие виды не показываются.
pub(crate) fn fixes(result: Vec<CodeActionOrCommand>) -> Vec<Fix> {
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
    /// Alt+Enter: спрашивает у сервера быстрые исправления у курсора показанной вкладки с
    /// замечаниями сервера под курсором. Сервер их не даёт - подсказка у курсора.
    pub(crate) fn offer_fixes(&mut self) {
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
            return self.nav_tip(t(Text::NothingToFix));
        };
        service.cancel(|asked| matches!(asked, PendingRequest::Fixes(..)));
        let mut question = Question::at(editor, language, Kind::Fixes(Vec::new()), editor.cursor());
        let (line, column) = question.position;
        let problems = (self.lang.problems).served_at(&question.file, Cursor { line, column });
        question.kind = Kind::Fixes(problems);
        send(service, question, Some(editor.buffer()));
    }

    /// Ответ об исправлениях у места `at` файла `file` с номером текста `revision`: одно
    /// применяется, несколько - список выбора у курсора. Ответ о другом месте или тексте
    /// отбрасывается.
    pub(crate) fn answered_fixes(
        &mut self,
        (file, revision, at): FixesQuery,
        result: Vec<CodeActionOrCommand>,
    ) {
        if !self.still_at(&file, revision, Some(at)) {
            return;
        }
        let list = fixes(result);
        if list.is_empty() {
            return self.nav_tip(t(Text::NothingToFix));
        }
        // Даже одно исправление - пунктом списка: применяет его Enter, а не само нажатие.
        let Some(spot) = self.spot(at) else {
            return;
        };
        let rows = (list.iter())
            .map(|fix| Item {
                sign: Some(crate::paint::Sign::Warm(crate::paint::Icon::Bulb)),
                ..Item::plain(fix.title.clone(), "")
            })
            .collect();
        let kind = MenuKind::Fixes((file, revision, at), list);
        self.show_menu(Menu::new(spot, rows, kind));
    }

    /// Применяет исправление `fix`, спрошенное о месте `asking`; действие без правки сервер
    /// достраивает (`codeAction/resolve`).
    pub(crate) fn fix(&mut self, asking: FixesQuery, fix: Fix) {
        if let Some(edit) = &fix.action.edit {
            return self.apply_edit(&asking.0, asking.1, edit);
        }
        let language = self.language(self.tabs.active());
        let Some(service) = language.and_then(|language| self.lsp.ready(language, false)) else {
            return;
        };
        let id = (service.server).request::<CodeActionResolveRequest>(fix.action);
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
        self.apply_silently(Command::Amend(edits), ScrollAfter::Stay);
        self.redraw();
    }
}

/// Параметры вопроса о быстрых исправлениях у места `at` (строка и позиция UTF-16) с
/// замечаниями сервера `problems` у него.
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
            only: Some(vec![CodeActionKind::QUICKFIX]),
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

    /// Вопрос несёт все замечания сервера под курсором (с кодом и без) и просит только
    /// `quickfix`: исправление сервер привязывает к замечаниям из контекста вопроса.
    #[test]
    fn question_carries_the_server_problems_under_the_cursor() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\n");
        let uri = lsp::uri(app.tabs[0].buffer().path());
        let range = json!({"start": {"line": 99, "character": 62},
                           "end": {"line": 99, "character": 87}});
        let problem = json!({"range": range, "severity": 2, "code": "c", "message": "m"});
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
        assert_eq!(at(87), sent, "курсор в конце места");
        assert!(at(61).is_empty());
        let uncoded = at(40);
        assert_eq!(uncoded.len(), 1, "замечание без кода");
        assert_eq!(uncoded[0].code, None);
        let position = lsp_types::Position::new(99, 67);
        let document = lsp_types::TextDocumentIdentifier::new(uri.clone());
        let asked = params(TextDocumentPositionParams::new(document, position), sent);
        let asked = serde_json::to_value(asked).unwrap();
        assert_eq!(
            asked.pointer("/context/diagnostics/0/code"),
            Some(&json!("c"))
        );
        assert_eq!(asked.pointer("/context/diagnostics/0/range"), Some(&range));
        assert_eq!(asked.pointer("/context/only"), Some(&json!(["quickfix"])));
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
    fn chosen_fix_adds_its_lines_in_the_server_order() {
        let text = "<?php\n\nnamespace P;\n\nclass A extends Б\n{\n    use 😀;\n}\n";
        let (mut app, _events) = crate::app::tests::with_tab("a.php", text);
        let file = app.tabs[0].buffer().path().to_owned();
        let revision = app.tabs[0].buffer().revision();
        let uri = lsp::uri(&file);
        let edits = json!([insert(3, "\nuse X\\Б;\n"), insert(3, "use X\\C;\n")]);
        let edit = json!({"documentChanges": [{"textDocument": {"uri": uri, "version": 1},
            "edits": edits}], "changes": {"file:///other.php": [insert(0, "x")]}});
        let at = app.tabs[0].cursor();
        let fix = Fix {
            title: String::new(),
            action: serde_json::from_value(json!({"title": "", "edit": edit})).unwrap(),
        };
        app.fix((file.clone(), revision, at), fix);
        let expected = "<?php\n\nnamespace P;\n\nuse X\\Б;\nuse X\\C;\n\nclass A extends Б\n{\n    use 😀;\n}\n";
        assert_eq!(crate::app::tests::text(&app), expected);
        // Ответ о прежнем тексте ничего не правит.
        app.answered_fixes((file, revision, at), Vec::new());
        assert_eq!(crate::app::tests::text(&app), expected);
    }

    #[test]
    fn alt_enter_asks_the_server_and_several_fixes_are_a_list_to_choose() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\nnew B;\n");
        app.split.screen = Some(crate::editor::layout::Screen {
            width: 1000,
            height: 700,
            factor: 1.0,
            maximized: false,
        });
        app.offer_fixes();
        assert!(app.lang.defs.nav_hint.is_some(), "без сервера - подсказка");
        let abilities = crate::lsp::language_servers::ServerCapabilities {
            actions: true,
            ..Default::default()
        };
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        app.offer_fixes();
        let asked = (app.lsp.service(&command).unwrap().asked.values())
            .any(|asked| matches!(asked, PendingRequest::Fixes(..)));
        assert!(asked);
        let (file, revision) = (
            app.tabs[0].buffer().path().to_owned(),
            app.tabs[0].buffer().revision(),
        );
        let at = app.tabs[0].cursor();
        let uri = lsp::uri(&file);
        let choice = |name: &str| {
            json!({"title": name, "kind": "quickfix", "diagnostics": [problem("c")],
                   "edit": {"changes": {uri.as_str(): [insert(1, &format!("use {name};\n"))]}}})
        };
        let answer = lsp::parse::<lsp_types::request::CodeActionRequest>(json!([
            choice("X\\B"),
            choice("Y\\B")
        ]));
        app.answered_fixes((file, revision, at), answer.flatten().unwrap());
        let listed = app
            .chrome
            .menu()
            .is_some_and(|menu| matches!(menu.kind, MenuKind::Fixes(..)));
        assert!(listed, "несколько вариантов - список");
        app.choose_menu(Some(1), false);
        assert_eq!(crate::app::tests::text(&app), "<?php\nuse Y\\B;\nnew B;\n");
    }

    #[test]
    fn single_fix_is_a_list_too_and_enter_keeps_the_cursor_on_its_text() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\nnew B;\n");
        app.split.screen = Some(crate::editor::layout::Screen {
            width: 1000,
            height: 700,
            factor: 1.0,
            maximized: false,
        });
        app.apply_silently(
            Command::Place {
                cursor: Cursor { line: 1, column: 4 },
                select: false,
            },
            ScrollAfter::Stay,
        );
        let (file, revision) = (
            app.tabs[0].buffer().path().to_owned(),
            app.tabs[0].buffer().revision(),
        );
        let at = app.tabs[0].cursor();
        let uri = lsp::uri(&file);
        let answer = lsp::parse::<lsp_types::request::CodeActionRequest>(json!([{
            "title": "X\\B", "kind": "quickfix", "diagnostics": [problem("c")],
            "edit": {"changes": {uri.as_str(): [insert(1, "use X\\B;\n")]}}
        }]));
        app.answered_fixes((file, revision, at), answer.flatten().unwrap());
        assert_eq!(
            crate::app::tests::text(&app),
            "<?php\nnew B;\n",
            "само не применяется"
        );
        let menu = app.chrome.menu().expect("одно исправление - тоже список");
        assert_eq!(menu.picked, 0);
        assert!(matches!(
            menu.all[0].sign,
            Some(crate::paint::Sign::Warm(crate::paint::Icon::Bulb))
        ));
        app.choose_menu(None, false);
        assert_eq!(crate::app::tests::text(&app), "<?php\nuse X\\B;\nnew B;\n");
        assert_eq!(
            app.tabs[0].cursor(),
            Cursor { line: 2, column: 4 },
            "курсор на своём тексте"
        );
    }
}
