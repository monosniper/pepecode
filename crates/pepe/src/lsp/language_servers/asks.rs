//! Команды серверов о тексте вкладки: текст - серверу, вопрос о месте, достройка
//! исправления; вопросы о структуре файла и подсказках в коде ждут, пока сервер узнает текст
//! файла (готовится, запускается, ждёт паузы набора), и уходят ему вслед за текстом. Текст вкладки приносит маршрутизатор аргументом.

use std::path::{Path, PathBuf};

use lsp_types::{
    CodeAction, DocumentSymbolParams, PartialResultParams, Position, TextDocumentIdentifier,
    TextDocumentPositionParams, TypeHierarchyItem, TypeHierarchyPrepareParams,
    TypeHierarchySubtypesParams, TypeHierarchySupertypesParams, WorkDoneProgressParams,
    request::{
        CodeActionResolveRequest, DocumentSymbolRequest, TypeHierarchyPrepare,
        TypeHierarchySubtypes, TypeHierarchySupertypes,
    },
};
use pepe_core::Buffer;

use super::{PendingRequest, Servers, asked_kind, questions, questions::send};
use crate::{
    app::{Fx, ask::Asker},
    lang::{nav::code_nav::Step, syntax::Language},
    lsp::{
        self,
        msg::{Kind, Question, ServersAnswer, Why},
    },
};

impl Servers {
    /// Сервер запущен: копии открытых текстов уходят готовым серверам сразу - в ответ они
    /// присылают ошибки файлов; вопросы, ждавшие их текста, - следом.
    pub(crate) fn serve_open(&mut self, fx: &mut crate::app::Fx<Servers>) {
        let paths: Vec<PathBuf> = self.docs.keys().cloned().collect();
        for path in paths {
            if self.sync(&path, None) {
                self.release(&path, fx);
            }
        }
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
        let revision = question.revision;
        let buffer = Some(buffer).filter(|buffer| buffer.revision() == revision);
        send(service, question, |known, most| {
            buffer?.joined_since(known, most)
        });

        true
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
}

impl Servers {
    /// Вопрос `question` о структуре или подсказках в коде по билету `asker`: прежний такой же
    /// о файле - отказ `Gone`; сервер знает текст вопроса - уходит сразу, иначе ждёт его.
    pub(super) fn wait_text(
        &mut self,
        question: Question,
        asker: Asker<Servers>,
        fx: &mut Fx<Servers>,
    ) {
        let file = question.file.clone();
        let key = (file.clone(), matches!(question.kind, Kind::Symbols));
        if let Some((_, before)) = self.waiting.insert(key, (question, asker)) {
            fx.answer(before, ServersAnswer::Refused(Why::Gone));
        }
        self.release(&file, fx);
    }

    /// Сервер знает нынешний текст `path`: ждущие его вопросы - серверу о нём (вопрос о прежнем
    /// тексте - о нынешнем по своей копии); сервер без такой возможности - отказ `NotReady`.
    pub(super) fn release(&mut self, path: &Path, fx: &mut Fx<Servers>) {
        let Some(held) = self.docs.get(path) else {
            return;
        };
        let (revision, text) = (held.doc.revision, held.doc.snapshot.clone());
        for symbols in [true, false] {
            let key = (path.to_owned(), symbols);
            let Some((question, _)) = self.waiting.get_mut(&key) else {
                continue;
            };
            if question.revision != revision {
                let kind = std::mem::replace(&mut question.kind, Kind::Symbols);
                *question = Question::of(text.clone(), question.language, kind, question.at);
            }
            let command = self.provided.get(&question.language.module());
            let service = command.and_then(|command| self.services.get_mut(command));
            let Some(service) = service.filter(|service| {
                service.ready && service.opened.get(path).map(|at| at.0) == Some(revision)
            }) else {
                continue;
            };
            let Some((question, asker)) = self.waiting.remove(&key) else {
                continue;
            };
            let able = match symbols {
                true => service.abilities.symbols,
                false => service.abilities.inlays,
            };
            if !able {
                fx.answer(asker, ServersAnswer::Refused(Why::NotReady));
                continue;
            }
            let id = questions::send(service, question, |_, _| None);
            self.askers.insert((service.server.id, id), asker);
        }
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
