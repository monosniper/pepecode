//! Вопросы серверу о местах в коде и о параметрах вызова.

use std::sync::Arc;

use lsp_types::{
    GotoDefinitionResponse, SignatureHelpContext, SignatureHelpTriggerKind,
    request::{GotoDefinition, References},
};
use serde_json::Value;

/// Какие места в коде спрашивают у сервера.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LocationKind {
    Definition,
    Implementation,
    References,
}

/// Разбирает ответ `result` на вопрос о местах `method`. На вопрос об использованиях сервер
/// отвечает списком мест, на вопросы об определении и реализациях - одним местом, списком мест или
/// связей.
pub fn parse_locations(method: LocationKind, result: Value) -> Option<GotoDefinitionResponse> {
    match method {
        LocationKind::References => {
            (super::parse::<References>(result).flatten()).map(GotoDefinitionResponse::Array)
        }
        LocationKind::Definition | LocationKind::Implementation => {
            super::parse::<GotoDefinition>(result).flatten()
        }
    }
}

/// Что вызвало вопрос о параметрах.
#[derive(Clone, Debug, PartialEq)]
pub enum SignatureTrigger {
    /// Пользователь вызвал подсказку сам: Ctrl+P.
    Manual,
    /// Набран символ, на который сервер просит спрашивать о параметрах. Если набирают быстрее, чем
    /// он отвечает, здесь всё, о чём ответа ещё нет.
    Typed(Arc<str>),
    /// Подсказка уже видна, а курсор или текст изменились.
    Moved,
}

impl SignatureTrigger {
    /// Поле `context` вопроса: что его вызвало и видна ли уже подсказка.
    pub fn context(&self) -> SignatureHelpContext {
        let (trigger_kind, trigger_character) = match self {
            SignatureTrigger::Manual => (SignatureHelpTriggerKind::INVOKED, None),
            SignatureTrigger::Typed(text) if text.chars().count() == 1 => (
                SignatureHelpTriggerKind::TRIGGER_CHARACTER,
                Some(text.to_string()),
            ),
            // За нужным символом набраны другие: он уже не у курсора.
            SignatureTrigger::Typed(_) | SignatureTrigger::Moved => {
                (SignatureHelpTriggerKind::CONTENT_CHANGE, None)
            }
        };

        SignatureHelpContext {
            trigger_kind,
            trigger_character,
            is_retrigger: *self == SignatureTrigger::Moved,
            active_signature_help: None,
        }
    }
}
