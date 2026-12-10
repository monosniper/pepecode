//! Команды серверов о тексте вкладки: текст - серверу, вопрос о месте, подсказки в коде,
//! достройка исправления. Текст вкладки приносит маршрутизатор аргументом.

use std::{ops::Range, path::Path, time::Instant};

use lsp_types::{
    CodeAction, DocumentSymbolParams, InlayHintParams, PartialResultParams, Position,
    TextDocumentIdentifier, TextDocumentPositionParams, TypeHierarchyItem,
    TypeHierarchyPrepareParams, TypeHierarchySubtypesParams, TypeHierarchySupertypesParams,
    WorkDoneProgressParams,
    request::{
        CodeActionResolveRequest, DocumentSymbolRequest, InlayHintRequest, TypeHierarchyPrepare,
        TypeHierarchySubtypes, TypeHierarchySupertypes,
    },
};
use pepe_core::Buffer;

use super::{
    Kind, PendingRequest, Question, Servers, TYPING,
    questions::{ask_symbols, ask_tokens, send},
    sync::send_text,
};
use crate::{
    lang::{code_nav::Step, syntax::Language},
    lsp,
};

impl Servers {
    /// Готовый сервер языка `language` получает текст `buffer`, если его не знает: новый файл
    /// уходит сразу, правка открытого - после паузы набора. `false` - сервера нет.
    pub(crate) fn sync(&mut self, language: Language, buffer: &Buffer) -> bool {
        let Some(service) = self.ready(language, false) else {
            return false;
        };
        let (file, revision) = (buffer.path(), buffer.revision());
        match service.opened.get(file) {
            Some(&(known, _)) if known == revision => {}
            Some(_) => self.send_later(file.to_owned(), Instant::now() + TYPING),
            None => {
                send_text(service, file.to_owned(), language, buffer.snapshot(), None);
                ask_tokens(service, file, revision);
                ask_symbols(service, file, revision);
            }
        }

        true
    }

    /// Пауза набора в тексте `buffer` кончилась: сервер получает его, если ещё не знает, и
    /// вопросы о семантических токенах и структуре. `false` - сервера нет.
    pub(crate) fn send_paused(&mut self, language: Language, buffer: &Buffer) -> bool {
        let Some(service) = self.ready(language, false) else {
            return false;
        };
        let (path, revision) = (buffer.path(), buffer.revision());
        if service.opened.get(path).map(|&(known, _)| known) != Some(revision) {
            let text = buffer.snapshot();
            send_text(service, path.to_owned(), language, text, Some(buffer));
        }
        ask_tokens(service, path, revision);
        ask_symbols(service, path, revision);

        true
    }

    /// Вопрос `question` о тексте `buffer` готовому серверу его языка (`scan` - и закончившему
    /// первый скан); прежний вопрос того же вида отменяется. `false` - спросить некого или
    /// сервер на такие вопросы не отвечает.
    pub(crate) fn put(&mut self, question: Question, buffer: &Buffer, scan: bool) -> bool {
        let Some(service) = self.ready(question.language, scan) else {
            return false;
        };
        let able = match &question.kind {
            Kind::Signature(_) => service.abilities.signature.is_some(),
            Kind::Fixes(_) => service.abilities.actions,
            _ => true,
        };
        if !able {
            return false;
        }
        let kind = std::mem::discriminant(&question.kind);
        service.cancel(|asked| asked_kind(asked).is_some_and(|asked| asked == kind));
        send(service, question, Some(buffer));

        true
    }

    /// Набор знака `last` в файле языка `language` спрашивает параметры вызова.
    pub(crate) fn triggers_signature(&mut self, language: Language, last: char) -> bool {
        (self.ready(language, false))
            .and_then(|service| service.abilities.signature.as_ref())
            .is_some_and(|triggers| triggers.contains(&last))
    }

    /// Сервер отдаёт действия у места.
    pub(crate) fn fixes_offered(&mut self, language: Language) -> bool {
        (self.ready(language, false)).is_some_and(|service| service.abilities.actions)
    }

    /// Сервер языка `language` достраивает исправление `action` файла `file` с номером
    /// текста `revision`.
    pub(crate) fn resolve_fix(
        &mut self,
        language: Language,
        action: CodeAction,
        (file, revision): (std::path::PathBuf, u64),
    ) {
        let Some(service) = self.ready(language, false) else {
            return;
        };
        let id = (service.server).request::<CodeActionResolveRequest>(action);
        (service.asked).insert(id, PendingRequest::Resolved(file, revision));
    }

    /// Сервер языка `language` отдаёт подсказки в коде и знает текст `revision` файла `file`.
    pub(crate) fn inlays_ready(&mut self, language: Language, file: &Path, revision: u64) -> bool {
        (self.ready(language, false)).is_some_and(|service| {
            service.abilities.inlays
                && service.opened.get(file).map(|&(known, _)| known) == Some(revision)
        })
    }

    /// Вопрос о подсказках строк `lines` текста `revision` файла `file`; прежний о нём
    /// отменяется.
    pub(crate) fn ask_inlays(
        &mut self,
        language: Language,
        (file, revision): (&Path, u64),
        lines: Range<usize>,
    ) {
        let Some(service) = self.ready(language, false) else {
            return;
        };
        service.cancel(|asked| matches!(asked, PendingRequest::Inlays(known, ..) if known == file));
        let edge = |line: usize| Position::new(line as u32, 0);
        let params = InlayHintParams {
            work_done_progress_params: WorkDoneProgressParams::default(),
            text_document: TextDocumentIdentifier::new(lsp::uri(file)),
            range: lsp_types::Range::new(edge(lines.start), edge(lines.end)),
        };
        let id = service.server.request::<InlayHintRequest>(params);
        (service.asked).insert(id, PendingRequest::Inlays(file.to_owned(), revision, lines));
    }
}

impl Servers {
    /// Сервер языка `language` отвечает об иерархии типов и закончил первый скан.
    pub(crate) fn hierarchy_ready(&mut self, language: Language) -> bool {
        (self.ready(language, true)).is_some_and(|service| service.abilities.hierarchy)
    }

    /// Вопросы `asks` об иерархии типов серверу языка `language`, если он умеет на них
    /// отвечать и закончил первый скан. `false` - не умеет.
    pub(crate) fn ask_hierarchy(
        &mut self,
        language: Language,
        asks: Vec<(Step, Option<TypeHierarchyItem>)>,
    ) -> bool {
        let Some(service) = self
            .ready(language, true)
            .filter(|service| service.abilities.hierarchy)
        else {
            return false;
        };
        for (step, item) in asks {
            let work = WorkDoneProgressParams::default();
            let partial = PartialResultParams::default();
            let server = &mut service.server;
            let document = |file: &Path| TextDocumentIdentifier::new(lsp::uri(file));
            let id = match (&step, item) {
                (Step::Outline(file), _) => {
                    server.request::<DocumentSymbolRequest>(DocumentSymbolParams {
                        text_document: document(file),
                        work_done_progress_params: work,
                        partial_result_params: partial,
                    })
                }
                (Step::Prepare(file, at), _) => {
                    let position = Position::new(at.line as u32, at.column as u32);
                    server.request::<TypeHierarchyPrepare>(TypeHierarchyPrepareParams {
                        text_document_position_params: TextDocumentPositionParams::new(
                            document(file),
                            position,
                        ),
                        work_done_progress_params: work,
                    })
                }
                (Step::Supers(_), Some(item)) => {
                    server.request::<TypeHierarchySupertypes>(TypeHierarchySupertypesParams {
                        item,
                        work_done_progress_params: work,
                        partial_result_params: partial,
                    })
                }
                (Step::Subs(_), Some(item)) => {
                    server.request::<TypeHierarchySubtypes>(TypeHierarchySubtypesParams {
                        item,
                        work_done_progress_params: work,
                        partial_result_params: partial,
                    })
                }
                (Step::Supers(_) | Step::Subs(_), None) => continue,
            };
            service.asked.insert(id, PendingRequest::Hierarchy(step));
        }

        true
    }
}

/// Вид вопроса, ответа на который ждут.
fn asked_kind(asked: &PendingRequest) -> Option<std::mem::Discriminant<Kind>> {
    let kind = match asked {
        PendingRequest::Signature(..) => Kind::Signature(crate::lang::signature::Call::Moved),
        PendingRequest::Fixes(..) => Kind::Fixes(Vec::new()),
        PendingRequest::Info(_, _, word) => Kind::Info(*word),
        PendingRequest::Complete(..) => Kind::Complete,
        PendingRequest::Target(_, _, word) => Kind::Target(*word),
        _ => return None,
    };

    Some(std::mem::discriminant(&kind))
}
