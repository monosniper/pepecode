//! Быстрые исправления сервера у курсора (`textDocument/codeAction`, `quickfix`) по Alt+Enter:
//! вопрос `Servers` по билету, список выбора `Popup` с лампочкой, даже одно; правка действия
//! (`WorkspaceEdit`, без неё - `codeAction/resolve`) - тексту `Texts`.

use std::path::{Path, PathBuf};

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, DocumentChangeOperation, DocumentChanges,
    OneOf, TextDocumentEdit, TextEdit, Uri, WorkspaceEdit,
};
use pepe_core::{Command, Cursor};

use crate::app::{Fx, ask::Ticket};
use crate::chrome::popup::msg::{Anchor, Item, MenuView, PopupAnswer, PopupMsg, RowSign};
use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};
use crate::lang::{
    diag::{Diag, problems::chars},
    nav::msg::NavMsg,
};
use crate::lsp::{
    language_servers::Servers,
    msg::{FixesQuery, Kind, Question, ServersAnswer, ServersMsg},
};
use crate::text::{Text, t};
use pepe_lib::lsp;

/// Быстрое исправление: подпись и само действие сервера.
#[derive(Debug)]
pub(super) struct Fix {
    title: String,
    action: CodeAction,
}

/// Чего ждёт вопрос `Diag`.
#[derive(Debug)]
pub(super) enum Wait {
    /// Исправлений у места.
    Fixes,
    /// Достройки исправления сервером.
    Resolve,
    /// Выбора из списка исправлений, спрошенных о месте.
    Chosen(FixesQuery, Vec<Fix>),
}

impl Diag {
    /// Alt+Enter (шаг 7): исправления у курсора показанного текста с замечаниями сервера у
    /// курсора - вопрос серверу; языка нет - подсказка, что исправлять нечего.
    pub(super) fn offer_fixes(&mut self, fx: &mut Fx<Self>) {
        let Some((held, at)) = self.shown_at() else {
            return;
        };
        if !held.doc.supported {
            return;
        }
        let Some(language) = held.doc.parsed_as() else {
            return nothing_to_fix(fx);
        };
        let fixes = Kind::Fixes(Vec::new());
        let mut question = Question::of(held.doc.snapshot.clone(), language, fixes, at);
        let (line, column) = question.position;
        question.kind = Kind::Fixes(self.served_at(&question.file, Cursor { line, column }));
        let (ticket, asker) = fx.ask::<Servers>();
        fx.to(ServersMsg::Ask {
            question: Box::new(question),
            scan: false,
            asker,
            fresh: None,
        });
        self.asked.wait(ticket, Wait::Fixes);
        self.fixes_ticket = Some(ticket);
    }

    /// Ответ на вопрос `ticket` (шаги 8, 10-12).
    pub(super) fn answered(
        &mut self,
        ticket: Ticket,
        answer: crate::app::Answer,
        fx: &mut Fx<Self>,
    ) {
        let Some(wait) = self.asked.take(ticket) else {
            return;
        };
        let latest = self.fixes_ticket == Some(ticket);
        match (wait, answer) {
            (Wait::Fixes, crate::app::Answer::Servers(answer)) if latest => match *answer {
                ServersAnswer::Fixes(query, actions) => self.fixes_came(query, actions, fx),
                _ => nothing_to_fix(fx),
            },
            (Wait::Resolve, crate::app::Answer::Servers(answer)) => {
                if let ServersAnswer::Resolved(file, revision, Some(action)) = *answer
                    && let Some(edit) = &action.edit
                {
                    self.apply_edit(&file, revision, edit, fx);
                }
            }
            (Wait::Chosen(query, mut list), crate::app::Answer::Popup(answer)) => {
                if let PopupAnswer::Chosen { item, .. } = *answer
                    && item < list.len()
                {
                    self.fix(query, list.swap_remove(item), fx);
                }
            }
            _ => {}
        }
    }

    /// Исправления `actions` у места `query` (шаг 10): курсор ушёл или текст другой -
    /// отброшены; нет - подсказка; иначе список выбора у места, даже из одного.
    fn fixes_came(
        &mut self,
        query: FixesQuery,
        actions: Vec<CodeActionOrCommand>,
        fx: &mut Fx<Self>,
    ) {
        if !self.still_at(&query.file, query.revision, Some(query.at)) {
            return;
        }
        let list = fixes(actions);
        if list.is_empty() {
            return nothing_to_fix(fx);
        }
        let items = (list.iter())
            .map(|fix| Item {
                sign: Some(RowSign::Fix),
                ..Item::plain(fix.title.clone(), "")
            })
            .collect();
        let menu = MenuView {
            at: Anchor::Text(query.at),
            over_window: false,
            tall: false,
            places: None,
            filter: None,
            completing: None,
        };
        let (ticket, asker) = fx.ask::<crate::chrome::popup::Popup>();
        fx.to(PopupMsg::Show { menu, items, asker });
        self.asked.wait(ticket, Wait::Chosen(query, list));
    }

    /// Выбрано исправление `fix`, спрошенное о месте `query` (шаг 11): правка в действии -
    /// тексту; нет - сервер достраивает действие.
    fn fix(&mut self, query: FixesQuery, fix: Fix, fx: &mut Fx<Self>) {
        if let Some(edit) = &fix.action.edit {
            return self.apply_edit(&query.file, query.revision, edit, fx);
        }
        let Some(held) = self.docs.get(&query.file) else {
            return;
        };
        let Some(language) = held.doc.parsed_as() else {
            return;
        };
        let kind = Kind::Resolve(Box::new(fix.action));
        let question = Question::of(held.doc.snapshot.clone(), language, kind, query.at);
        let (ticket, asker) = fx.ask::<Servers>();
        fx.to(ServersMsg::Ask {
            question: Box::new(question),
            scan: false,
            asker,
            fresh: None,
        });
        self.asked.wait(ticket, Wait::Resolve);
    }

    /// Правки `edit` показанного файла `file` с текстом `revision` (шаг 13) - одним шагом
    /// отмены; правки других файлов не применяются.
    fn apply_edit(&mut self, file: &Path, revision: u64, edit: &WorkspaceEdit, fx: &mut Fx<Self>) {
        if !self.still_at(file, revision, None) {
            return;
        }
        let Some(held) = self.docs.get(file) else {
            return;
        };
        let mut lines = std::collections::HashMap::new();
        let mut at = |at: Cursor| chars(&held.doc.snapshot, at, &mut lines);
        let mut edits: Vec<(usize, (Cursor, Cursor, String))> = (text_edits(edit, &lsp::uri(file)))
            .into_iter()
            .map(|(start, end, text)| (at(start), at(end), text))
            .enumerate()
            .collect();
        // С конца к началу: правки на одном месте идут в порядке сервера.
        edits.sort_by_key(|(order, (start, ..))| std::cmp::Reverse((*start, *order)));
        let edits = edits.into_iter().map(|(_, edit)| edit).collect();
        fx.to(TextsMsg::Apply {
            on: On::At {
                path: PathBuf::from(file),
                revision,
            },
            command: Command::Amend(edits),
            scroll: ScrollAfter::Stay,
        });
    }
}

/// Подсказка у курсора: исправлять нечего.
fn nothing_to_fix(fx: &mut Fx<Diag>) {
    fx.to(NavMsg::Tip(t(Text::NothingToFix).into()));
}

/// Быстрые исправления из ответа сервера: действия вида `quickfix` и его подвидов, не отключённые
/// сервером; команды без действия и прочие виды не показываются.
fn fixes(result: Vec<CodeActionOrCommand>) -> Vec<Fix> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::harness::Harness;
    use crate::lang::diag::msg::DiagMsg;
    use crate::lsp::language_servers::PendingRequest;
    use crate::lsp::language_servers::tests;
    use pepe_lib::lang::diag::Problem;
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

    /// Контекст вопроса - все замечания серверов, накрывающие место (с кодом и без).
    #[test]
    fn question_carries_the_server_problems_under_the_cursor() {
        let mut diag = Diag::default();
        let file = PathBuf::from("/p/a.php");
        let at = |column| Cursor { line: 99, column };
        let problem = Problem {
            start: at(62),
            end: at(87),
            error: false,
            message: "m".into(),
            code: Some(pepe_lib::lang::diag::Code::Text("c".into())),
        };
        let other = Problem {
            start: at(30),
            end: at(50),
            error: true,
            message: "x".into(),
            code: None,
        };
        diag.diagnosed(1, &file, vec![problem.clone(), other.clone()]);
        assert_eq!(
            diag.served_at(&file, at(67)),
            std::slice::from_ref(&problem)
        );
        assert_eq!(
            diag.served_at(&file, at(87)),
            [problem],
            "курсор в конце места"
        );
        assert!(diag.served_at(&file, at(61)).is_empty());
        assert_eq!(diag.served_at(&file, at(40)), [other], "замечание без кода");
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

    /// Показан `text` в `a.php`, курсор на `at`; сервер PHP готов и отдаёт исправления.
    fn serving(text: &str, at: Cursor) -> (Harness, lsp::Program) {
        let capabilities = json!({"codeActionProvider": true});
        let files = [("a.php", text)];
        let (mut h, command) = tests::serving(&files, capabilities, "inlay_hints = off\n");
        let place = Command::Place {
            cursor: at,
            select: false,
        };
        h.with_app(|app| app.edit_shown(place, ScrollAfter::Stay));

        (h, command)
    }

    /// Ответ сервера `result` на ждущий вопрос об исправлениях.
    fn reply(app: &App, command: &lsp::Program, result: Value) -> (u64, Value) {
        let service = tests::servers(app).service(command).unwrap();
        let id = (service.asked.iter())
            .find(|(_, asked)| matches!(asked, PendingRequest::Fixes(..)))
            .map(|(id, _)| *id)
            .expect("вопрос об исправлениях");

        (
            service.server.id,
            json!({"jsonrpc": "2.0", "id": id, "result": result}),
        )
    }

    /// Исправление с правками `edits` файла `a.php`.
    fn edit_of(app: &App, name: &str, edits: Value) -> Value {
        let uri = lsp::uri(crate::app::tests::tab(app, 0).buffer().path());

        json!({"title": name, "kind": "quickfix", "diagnostics": [problem("c")],
               "edit": {"changes": {uri.as_str(): edits}}})
    }

    #[test]
    fn chosen_fix_adds_its_lines_in_the_server_order() {
        let text = "<?php\n\nnamespace P;\n\nclass A extends Б\n{\n    use 😀;\n}\n";
        let (mut h, command) = serving(text, Cursor { line: 4, column: 0 });
        h.with_app(|app| {
        let edits = json!([insert(3, "\nuse X\\Б;\n"), insert(3, "use X\\C;\n")]);
        let fix = edit_of(app, "Б", edits);
        app.send(DiagMsg::OfferFixes);
        let (server, message) = reply(app, &command, json!([fix]));
        app.server_replied(server, message);
        crate::app::tests::choose_row(app, None);
        let expected = "<?php\n\nnamespace P;\n\nuse X\\Б;\nuse X\\C;\n\nclass A extends Б\n{\n    use 😀;\n}\n";
        assert_eq!(crate::app::tests::text(app), expected);
        // Ответ о прежнем тексте ничего не показывает.
        let fix = edit_of(app, "C", json!([insert(0, "x")]));
        app.send(DiagMsg::OfferFixes);
        app.edit_shown(Command::Type("y".into()), ScrollAfter::Stay);
        let (server, message) = reply(app, &command, json!([fix]));
        app.server_replied(server, message);
        crate::app::tests::choose_row(app, None);
        let typed = "<?php\n\nnamespace P;\n\nuse X\\Б;\nuse X\\C;\n\nyclass A extends Б\n{\n    use 😀;\n}\n";
        assert_eq!(crate::app::tests::text(app), typed);
        });
    }

    #[test]
    fn alt_enter_asks_the_server_and_several_fixes_are_a_list_to_choose() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\nnew B;\n");
        crate::app::tests::opened(&mut app, 0);
        let place = Command::Place {
            cursor: Cursor { line: 1, column: 0 },
            select: false,
        };
        app.edit_shown(place, ScrollAfter::Stay);
        app.send(DiagMsg::OfferFixes);
        assert!(
            crate::app::component::Has::<crate::lang::nav::Nav>::part(&app.parts)
                .nav_hint()
                .is_some(),
            "без сервера - подсказка"
        );
        let (mut h, command) = serving("<?php\nnew B;\n", Cursor { line: 1, column: 0 });
        h.with_app(|app| {
            let choice = |app: &App, name: &str| {
                edit_of(app, name, json!([insert(1, &format!("use {name};\n"))]))
            };
            let answer = json!([choice(app, "X\\B"), choice(app, "Y\\B")]);
            app.send(DiagMsg::OfferFixes);
            let (server, message) = reply(app, &command, answer);
            app.server_replied(server, message);
            let menu = app
                .parts
                .popup
                .menu()
                .expect("несколько вариантов - список");
            assert_eq!(menu.all.len(), 2);
            crate::app::tests::choose_row(app, Some(1));
            assert_eq!(crate::app::tests::text(app), "<?php\nuse Y\\B;\nnew B;\n");
        });
    }

    #[test]
    fn single_fix_is_a_list_too_and_enter_keeps_the_cursor_on_its_text() {
        let (mut h, command) = serving("<?php\nnew B;\n", Cursor { line: 1, column: 4 });
        h.with_app(|app| {
            let fix = edit_of(app, "X\\B", json!([insert(1, "use X\\B;\n")]));
            app.send(DiagMsg::OfferFixes);
            let (server, message) = reply(app, &command, json!([fix]));
            app.server_replied(server, message);
            assert_eq!(
                crate::app::tests::text(app),
                "<?php\nnew B;\n",
                "само не применяется"
            );
            let menu = app
                .parts
                .popup
                .menu()
                .expect("одно исправление - тоже список");
            assert_eq!(menu.picked, 0);
            assert!(matches!(menu.all[0].sign, Some(RowSign::Fix)));
            crate::app::tests::choose_row(app, None);
            assert_eq!(crate::app::tests::text(app), "<?php\nuse X\\B;\nnew B;\n");
            assert_eq!(
                crate::app::tests::tab(app, 0).cursor(),
                Cursor { line: 2, column: 4 },
                "курсор на своём тексте"
            );
        });
    }
}
