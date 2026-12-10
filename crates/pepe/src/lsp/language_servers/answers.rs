//! Разбор того, что присылает языковой сервер: ответы на вопросы, ход индексации, замечания,
//! легенда токенов.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Asked, Note, ask};
use crate::app::App;
use crate::lsp;
use crate::text::{Phrase, Text, t};

impl App {
    /// Ответ языкового сервера с номером запуска `id` на запрос редактора.
    pub(crate) fn served(&mut self, id: u64, message: Value) {
        let found = self
            .lsp
            .services
            .iter_mut()
            .find(|(_, service)| service.server.id == id);
        let Some((command, service)) = found else {
            return;
        };
        if message.get("method").and_then(Value::as_str) == Some(lsp::DIAGNOSTICS) {
            return self.diagnosed(id, message.get("params").unwrap_or(&Value::Null));
        }
        if message.get("method").is_some() {
            let done = message
                .pointer("/params/value/percentage")
                .and_then(Value::as_u64);
            let scanning = service.scanning();
            match service.indexing.note(lsp::progress(&message)) {
                // Ход работы: меняется только доля в подписи, и кадр - только если она другая.
                Note::Report => {
                    let busy = service.indexing.busy();
                    let indexed = done.or(self.lsp.indexed).filter(|_| busy);
                    if std::mem::replace(&mut self.lsp.indexed, indexed) != indexed {
                        self.redraw();
                    }
                    return;
                }
                Note::Other => return,
                Note::Changed => {}
            }
            // Доля сделанного, если сервер её сообщает, идёт в подпись индексации.
            let busy = service.indexing.busy();
            self.lsp.indexed = done.or(self.lsp.indexed).filter(|_| busy);
            ask(service);
            // Знаки интерфейсов всех вкладок пересчитываются один раз - когда первый скан
            // закончился.
            let ready = scanning && !service.scanning();
            self.rest();
            if ready {
                let open: Vec<PathBuf> = self
                    .tabs
                    .iter()
                    .map(|editor| editor.buffer().path().to_owned())
                    .collect();
                open.iter().for_each(|path| self.resolve(path));
            }

            return;
        }
        let number = message.get("id").and_then(Value::as_u64);
        // Ответ из кэша оставляет вопрос ждать свежего ответа сервера; свежий, совпавший
        // с показанным из кэша, не показывается снова.
        let show = service.server.arrived(&message);
        let asked = match message.get(lsp::cached::MARK).is_some() {
            true => number.and_then(|number| service.asked.get(&number).cloned()),
            false => number.and_then(|number| service.asked.remove(&number)),
        };
        let Some(asked) = asked else {
            return;
        };
        if !show {
            return self.rest();
        }
        let failure = message.get("error").map(|error| {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(t(Text::NoExplanation));

            Phrase::ServerSays(&reason).to_string()
        });
        match (asked, failure) {
            (Asked::Start, None) => {
                service.ready = true;
                service.legend = legend(&message);
                service.abilities = super::Abilities::of(&message);
                service.server.notify("initialized", json!({}), None);
                ask(service);
                // Открытые файлы уходят серверу сразу: он присылает их ошибки.
                (0..self.tabs.len()).for_each(|index| self.tell_server(index));
            }
            (Asked::Start, Some(failure)) => {
                // Сервер, который не начал работу, останавливается и ждёт Ctrl+B, как упавший
                // сразу после запуска.
                let command = command.clone();
                self.lsp.services.remove(&command);
                self.lsp.hold(&command);
                self.rest();
                self.fail(Phrase::CtrlBRestarts(&failure).to_string());
            }
            (Asked::Target(file, revision, word), failure) => {
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                self.answered_hover(
                    file,
                    revision,
                    word,
                    failure.is_none() && !places.is_empty(),
                );
            }
            (Asked::Complete(file, revision), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.completed(file, revision, result);
            }
            (Asked::Complete(..), Some(failure)) => log!("дополнение: {failure}"),
            (Asked::Info(file, revision, word), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.answered_info((file, revision, word), result);
            }
            (Asked::Info(..), Some(_)) => {}
            (Asked::Tokens(file, revision), None) => {
                let data = message.pointer("/result/data").and_then(Value::as_array);
                let numbers: Vec<u64> = data
                    .map(|data| data.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default();
                let tokens = crate::lang::semantic_tokens::decode(&numbers, &service.legend);
                self.tokens_arrived(file, revision, tokens);
            }
            (Asked::Tokens(..), Some(failure)) => log!("семантическая подсветка: {failure}"),
            (Asked::Symbols(file, revision), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.answered_symbols(file, revision, result);
            }
            (Asked::Symbols(..), Some(failure)) => log!("структура файла: {failure}"),
            (Asked::Imports(file, revision, at), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.answered_imports((file, revision, at), result);
            }
            (Asked::Resolved(file, revision), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.resolved(file, revision, result);
            }
            (Asked::Inlays(file, revision, lines), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.inlays_arrived((file, revision, lines), result);
            }
            (Asked::Inlays(..), Some(failure)) => log!("подсказки в коде: {failure}"),
            (Asked::Imports(..) | Asked::Resolved(..), Some(failure)) => {
                log!("действия импорта: {failure}");
            }
            (Asked::Signature(file, revision, at), failure) => {
                let result = message.get("result").filter(|_| failure.is_none());
                self.answered_signature((file, revision, at), result.unwrap_or(&Value::Null));
            }
            (Asked::Parent(file, interface), _) => {
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                self.answered_parent(file, interface, places);
            }
            (Asked::Places(file, revision, method, at, from), failure) => {
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                let answer = match failure {
                    Some(failure) => Err(failure),
                    None => Ok(places),
                };
                let question = number.unwrap_or_default();
                self.answered_places((file, revision, question), (method, at, from), answer);
            }
        }
    }
}

/// Классы цвета видов семантических токенов из ответа на `initialize`; пусто - сервер их
/// не даёт или не умеет отдавать весь файл сразу.
pub(crate) fn legend(message: &Value) -> Vec<Option<crate::lang::syntax::Class>> {
    let provider = message.pointer("/result/capabilities/semanticTokensProvider");
    let full = provider
        .and_then(|provider| provider.get("full"))
        .is_some_and(|full| full.as_bool() == Some(true) || full.is_object());
    let types = provider
        .and_then(|provider| provider.pointer("/legend/tokenTypes"))
        .and_then(Value::as_array)
        .filter(|_| full);

    types
        .map(|types| {
            (types.iter())
                .map(|kind| crate::lang::semantic_tokens::class(kind.as_str().unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::super::Indexing;
    use super::*;

    #[test]
    fn first_finished_work_ends_the_scan_later_works_only_keep_busy() {
        let mut indexing = Indexing::default();
        let scanning = |indexing: &Indexing| indexing.busy() && !indexing.scanned;
        let note = |indexing: &mut Indexing, message: Value| indexing.note(lsp::progress(&message));
        let work =
            |kind: &str| json!({"method": "$/progress", "params": {"value": {"kind": kind}}});
        assert_eq!(note(&mut indexing, work("begin")), Note::Changed);
        assert!(scanning(&indexing));
        assert_eq!(note(&mut indexing, work("report")), Note::Report);
        let log = json!({"method": "window/logMessage"});
        assert_eq!(note(&mut indexing, log), Note::Other);
        assert_eq!(note(&mut indexing, work("end")), Note::Changed);
        assert!(!indexing.busy() && indexing.scanned);
        // Полная индексация после скана: сервер занят, но вопросы не ждут.
        note(&mut indexing, json!({"method": "indexingStarted"}));
        assert!(indexing.busy() && !scanning(&indexing));
        note(&mut indexing, json!({"method": "indexingEnded"}));
        note(&mut indexing, json!({"method": "indexingEnded"}));
        assert!(!indexing.busy());
    }

    #[test]
    fn legend_is_taken_only_from_a_full_token_provider() {
        let full = json!({"result": {"capabilities": {"semanticTokensProvider": {
            "full": true, "legend": {"tokenTypes": ["class", "nothing-known"]}}}}});
        let legend = legend(&full);
        assert_eq!(legend.len(), 2);
        assert_eq!(legend[0], crate::lang::semantic_tokens::class("class"));
        let ranged = json!({"result": {"capabilities": {"semanticTokensProvider": {
            "range": true, "legend": {"tokenTypes": ["class"]}}}}});
        assert!(super::legend(&ranged).is_empty());
    }
}
