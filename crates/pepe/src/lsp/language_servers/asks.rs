//! Команды серверов о тексте вкладки: текст - серверу, вопрос о месте; вопросы о структуре
//! файла и подсказках в коде ждут, пока сервер узнает текст файла (готовится, запускается, ждёт
//! паузы набора), и уходят ему вслед за текстом. Текст вкладки приносит маршрутизатор аргументом.

use std::path::{Path, PathBuf};

use lsp_types::{
    DocumentSymbolParams, PartialResultParams, Position, TextDocumentIdentifier,
    TextDocumentPositionParams, TypeHierarchyItem, TypeHierarchyPrepareParams,
    TypeHierarchySubtypesParams, TypeHierarchySupertypesParams, WorkDoneProgressParams,
    request::{
        DocumentSymbolRequest, TypeHierarchyPrepare, TypeHierarchySubtypes, TypeHierarchySupertypes,
    },
};
use serde_json::Value;

use super::{PendingRequest, Servers, questions};
use crate::{
    app::{
        Fx,
        ask::{Asker, Ticket},
    },
    lang::nav::code_nav::Step,
    lsp::{
        self,
        msg::{Cancelled, Kind, Question, ServersAnswer, Why},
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

    /// Спросивший снял свой ждущий вопрос вида `kind` с билетом `ticket`: право ответа забыто
    /// без ответа, вопрос отменён у сервера.
    pub(super) fn withdrawn(&mut self, kind: Cancelled, ticket: Ticket) {
        let Cancelled::Complete = kind;
        let found = (self.askers.iter()).find(|(_, asker)| asker.of(ticket));
        let Some(&(server, id)) = found.map(|(key, _)| key) else {
            return;
        };
        self.askers.remove(&(server, id));
        let service = (self.services.values_mut()).find(|service| service.server.id == server);
        if let Some(service) = service.filter(|service| {
            (service.asked.get(&id))
                .is_some_and(|asked| matches!(asked, PendingRequest::Complete(..)))
        }) {
            service.withdraw(id);
        }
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

/// Вопрос серверу `server` о шаге иерархии `step`; `item` - элемент иерархии типа у родителей
/// и наследников. Номер запроса; элемента нет - вопроса нет.
pub(super) fn hierarchy(server: &mut lsp::Server, step: &Step, item: Value) -> Option<u64> {
    let work = WorkDoneProgressParams::default();
    let partial = PartialResultParams::default();
    let document = |file: &Path| TextDocumentIdentifier::new(lsp::uri(file));
    let item = serde_json::from_value::<TypeHierarchyItem>(item).ok();
    Some(match (step, item) {
        (Step::Outline(file), _) => server.request::<DocumentSymbolRequest>(DocumentSymbolParams {
            text_document: document(file),
            work_done_progress_params: work,
            partial_result_params: partial,
        }),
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
        (Step::Supers(_) | Step::Subs(_), None) => return None,
    })
}
