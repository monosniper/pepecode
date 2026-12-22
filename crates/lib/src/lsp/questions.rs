//! Вопросы серверу о местах и параметрах вызова.

use lsp_types::{
    GotoDefinitionResponse, SignatureHelpContext, SignatureHelpTriggerKind,
    request::{GotoDefinition, References},
};
use serde_json::Value;

/// Какие места кода спрашиваются у сервера.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LocationKind {
    Definition,
    Implementation,
    References,
}

/// Ответ `result` на вопрос о местах `method`: использования - список мест, определение и
/// реализации - одно место, список мест или связей.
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

/// Вид вопроса о параметрах: как он вызван.
#[derive(Clone, Debug, PartialEq)]
pub enum SignatureTrigger {
    /// Вручную: Ctrl+P.
    Manual,
    /// Набран символ вызова сервера.
    Typed(char),
    /// Подсказка видна, а курсор или текст сдвинулись.
    Moved,
}

impl SignatureTrigger {
    /// `context` вопроса: как он вызван (вручную, символом, сдвигом) и видна ли уже подсказка.
    pub fn context(&self) -> SignatureHelpContext {
        let (trigger_kind, trigger_character) = match self {
            SignatureTrigger::Manual => (SignatureHelpTriggerKind::INVOKED, None),
            SignatureTrigger::Typed(char) => (
                SignatureHelpTriggerKind::TRIGGER_CHARACTER,
                Some(char.to_string()),
            ),
            SignatureTrigger::Moved => (SignatureHelpTriggerKind::CONTENT_CHANGE, None),
        };

        SignatureHelpContext {
            trigger_kind,
            trigger_character,
            is_retrigger: *self == SignatureTrigger::Moved,
            active_signature_help: None,
        }
    }
}
