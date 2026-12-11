//! Вопросы языковому серверу: о месте в тексте и о файле (`send`), семантические токены; вопрос,
//! заданный до конца первого скана, ждёт его; ждущие текста вопросы о закрытом файле или языке без
//! сервера - отказ.

use std::path::{Path, PathBuf};

use lsp_types::{
    CodeActionContext, CodeActionKind, CodeActionParams, CompletionContext, CompletionParams,
    CompletionTriggerKind, Diagnostic, DiagnosticSeverity, DocumentSymbolParams,
    GotoDefinitionParams, HoverParams, InlayHintParams, NumberOrString, PartialResultParams,
    Position, ReferenceContext, ReferenceParams, SemanticTokensParams, SignatureHelpParams,
    TextDocumentIdentifier, TextDocumentPositionParams, WorkDoneProgressParams,
    request::{
        CodeActionRequest, CodeActionResolveRequest, Completion, DocumentSymbolRequest,
        GotoDefinition, GotoImplementation, HoverRequest, InlayHintRequest, References,
        SemanticTokensFullRequest, SignatureHelpRequest,
    },
};

use super::{PendingRequest, Places, Servers, Service, send_text};
use crate::app::{Fx, ask::Asker};
use crate::lang::diag::msg::{Code, Problem};
use crate::lsp::{
    self,
    msg::{Kind, Question, ServersAnswer, Why},
};

/// Спрашивает семантические токены текста `revision` файла `file`; прежний вопрос о них
/// отменяется и у сервера: ответ устарел бы.
pub(crate) fn ask_tokens(service: &mut Service, file: &Path, revision: u64) {
    if service.legend.is_empty() {
        return;
    }
    service.cancel(|asked| matches!(asked, PendingRequest::Tokens(known, _) if known == file));
    let params = SemanticTokensParams {
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
        text_document: TextDocumentIdentifier::new(lsp::uri(file)),
    };
    let id = (service.server).request::<SemanticTokensFullRequest>(params);
    service
        .asked
        .insert(id, PendingRequest::Tokens(file.to_owned(), revision));
}

/// Отправляет серверу вопрос: сначала текст файла, если сервер его не знает или знает другой;
/// `joined` - правки от известного серверу текста одной правкой (`None` - весь текст). Номер
/// запроса.
pub(crate) fn send(
    service: &mut Service,
    question: Question,
    joined: impl FnOnce(u64, usize) -> Option<pepe_core::Change>,
) -> u64 {
    let revision = question.revision;
    let known = service.opened.get(&question.file).map(|(known, _)| *known);
    // Иерархия - о типах проекта, а не о тексте вопроса: текст уходит серверу своим чередом.
    if known != Some(revision) && !matches!(question.kind, Kind::Hierarchy(..)) {
        send_text(
            service,
            question.file.clone(),
            question.language,
            question.text,
            joined,
        );
    }
    let (line, character) = question.position;
    let at = TextDocumentPositionParams::new(
        TextDocumentIdentifier::new(lsp::uri(&question.file)),
        Position::new(line as u32, character as u32),
    );
    let (work, partial) = (
        WorkDoneProgressParams::default(),
        PartialResultParams::default(),
    );
    let places = GotoDefinitionParams {
        text_document_position_params: at.clone(),
        work_done_progress_params: work.clone(),
        partial_result_params: partial.clone(),
    };
    let file = question.file;
    // Подсказки в коде и структура: прежний вопрос о файле отменяется, ответ устарел бы.
    match &question.kind {
        Kind::Inlays(_) => {
            service.cancel(
                |asked| matches!(asked, PendingRequest::Inlays(known, ..) if *known == file),
            );
        }
        Kind::Symbols => {
            service.cancel(
                |asked| matches!(asked, PendingRequest::Symbols(known, _) if *known == file),
            );
        }
        _ => {}
    }
    let server = &mut service.server;
    // `context` - только у использований (само определение в их список не входит),
    // дополнения (вызвано набором) и параметров вызова.
    let (id, asked) = match question.kind {
        Kind::Places(method) => {
            let id = match method {
                Places::Definition => server.request::<GotoDefinition>(places),
                Places::Implementation => server.request::<GotoImplementation>(places),
                Places::References => {
                    let params = ReferenceParams {
                        text_document_position: at,
                        work_done_progress_params: work,
                        partial_result_params: partial,
                        context: ReferenceContext {
                            include_declaration: false,
                        },
                    };
                    server.request::<References>(params)
                }
            };

            (
                id,
                PendingRequest::Places(file, revision, method, question.at),
            )
        }
        Kind::Target(word) => {
            let id = server.request::<GotoDefinition>(places);

            (id, PendingRequest::Target(file, revision, word))
        }
        Kind::Complete => {
            let params = CompletionParams {
                text_document_position: at,
                work_done_progress_params: work,
                partial_result_params: partial,
                context: Some(CompletionContext {
                    trigger_kind: CompletionTriggerKind::INVOKED,
                    trigger_character: None,
                }),
            };

            (
                server.request::<Completion>(params),
                PendingRequest::Complete(file, revision),
            )
        }
        Kind::Info(word) => {
            let params = HoverParams {
                text_document_position_params: at,
                work_done_progress_params: work,
            };

            (
                server.request::<HoverRequest>(params),
                PendingRequest::Info(file, revision, word),
            )
        }
        Kind::Signature(call) => {
            let params = SignatureHelpParams {
                context: Some(call.context()),
                text_document_position_params: at,
                work_done_progress_params: work,
            };
            let id = server.request::<SignatureHelpRequest>(params);

            (id, PendingRequest::Signature(file, revision, question.at))
        }
        Kind::Fixes(problems) => {
            let id = server.request::<CodeActionRequest>(fixes(at, &problems));

            (id, PendingRequest::Fixes(file, revision, question.at))
        }
        Kind::Resolve(action) => {
            let id = server.request::<CodeActionResolveRequest>(*action);

            (id, PendingRequest::Resolved(file, revision))
        }
        Kind::Inlays(lines) => {
            let edge = |line: usize| Position::new(line as u32, 0);
            let params = InlayHintParams {
                work_done_progress_params: work,
                text_document: TextDocumentIdentifier::new(lsp::uri(&file)),
                range: lsp_types::Range::new(edge(lines.start), edge(lines.end)),
            };
            let id = server.request::<InlayHintRequest>(params);

            (id, PendingRequest::Inlays(file, revision, lines))
        }
        Kind::Symbols => {
            let params = DocumentSymbolParams {
                text_document: TextDocumentIdentifier::new(lsp::uri(&file)),
                work_done_progress_params: work,
                partial_result_params: partial,
            };
            let id = server.request::<DocumentSymbolRequest>(params);

            (id, PendingRequest::Symbols(file, revision))
        }
        // Элемента типа нет - вопроса нет: номер без ожидания, спросившему - отказ `Gone`.
        Kind::Hierarchy(step, item) => match super::asks::hierarchy(server, &step, item) {
            Some(id) => (id, PendingRequest::Hierarchy(step)),
            None => return u64::MAX,
        },
    };
    service.asked.insert(id, asked);

    id
}

impl Servers {
    /// Ждущие вопросы о закрытых файлах - отказ `Gone`, о языке без сервера - `NoServer`.
    pub(super) fn unserved(&mut self, fx: &mut Fx<Servers>) {
        let (docs, provided) = (&self.docs, &self.provided);
        let refused = |(path, _): &(PathBuf, bool), (question, _): &(Question, Asker<Servers>)| {
            let command = provided.get(&question.language.module());
            match (docs.contains_key(path), command.is_some_and(Vec::is_empty)) {
                (false, _) => Some(Why::Gone),
                (true, true) => Some(Why::NoServer),
                (true, false) => None,
            }
        };
        let gone: Vec<((PathBuf, bool), Why)> = (self.waiting.iter())
            .filter_map(|(key, asked)| Some((key.clone(), refused(key, asked)?)))
            .collect();
        for (key, why) in gone {
            if let Some((_, asker)) = self.waiting.remove(&key) {
                fx.answer(asker, ServersAnswer::Refused(why));
            }
        }
    }
}

/// Параметры вопроса о быстрых исправлениях у места `at` (строка и позиция UTF-16) с
/// замечаниями сервера `problems` у него: исправления сервер привязывает только к замечаниям
/// из контекста вопроса.
fn fixes(at: TextDocumentPositionParams, problems: &[Problem]) -> CodeActionParams {
    let point = lsp_types::Range::new(at.position, at.position);
    let place = |at: pepe_core::Cursor| Position::new(at.line as u32, at.column as u32);
    let diagnostic = |problem: &Problem| {
        let range = lsp_types::Range::new(place(problem.start), place(problem.end));
        let severity = match problem.error {
            true => DiagnosticSeverity::ERROR,
            false => DiagnosticSeverity::WARNING,
        };
        let code = (problem.code.clone()).map(|code| match code {
            Code::Number(number) => NumberOrString::Number(number),
            Code::Text(text) => NumberOrString::String(text),
        });
        let message = problem.message.clone();

        Diagnostic::new(range, Some(severity), code, None, message, None, None)
    };

    CodeActionParams {
        text_document: at.text_document,
        range: point,
        context: CodeActionContext {
            diagnostics: problems.iter().map(diagnostic).collect(),
            only: Some(vec![CodeActionKind::QUICKFIX]),
            trigger_kind: None,
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Вопрос об исправлениях несёт замечания места с их кодом и просит только `quickfix`.
    #[test]
    fn fixes_question_carries_the_problems_and_asks_only_quick_fixes() {
        let at = |column| pepe_core::Cursor { line: 99, column };
        let problem = Problem {
            start: at(62),
            end: at(87),
            error: false,
            message: "m".into(),
            code: Some(Code::Text("c".into())),
        };
        let document = TextDocumentIdentifier::new(lsp::uri(Path::new("/p/a.php")));
        let place = TextDocumentPositionParams::new(document, Position::new(99, 67));
        let asked = serde_json::to_value(fixes(place, &[problem])).unwrap();
        let range = json!({"start": {"line": 99, "character": 62},
                           "end": {"line": 99, "character": 87}});
        assert_eq!(
            asked.pointer("/context/diagnostics/0/code"),
            Some(&json!("c"))
        );
        assert_eq!(asked.pointer("/context/diagnostics/0/range"), Some(&range));
        assert_eq!(
            asked.pointer("/context/diagnostics/0/severity"),
            Some(&json!(2))
        );
        assert_eq!(asked.pointer("/context/only"), Some(&json!(["quickfix"])));
    }
}
