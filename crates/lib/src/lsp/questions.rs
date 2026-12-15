//! Вопросы серверу о местах и параметрах вызова.

use lsp_types::{
    GotoDefinitionResponse, SignatureHelpContext, SignatureHelpTriggerKind,
    request::{GotoDefinition, References},
};
use serde_json::Value;

/// Какие места кода спрашиваются у сервера.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Places {
    Definition,
    Implementation,
    References,
}

/// Ответ `result` на вопрос о местах `method`: использования - список мест, определение и
/// реализации - одно место, список мест или связей.
pub fn places(method: Places, result: Value) -> Option<GotoDefinitionResponse> {
    match method {
        Places::References => {
            (super::parse::<References>(result).flatten()).map(GotoDefinitionResponse::Array)
        }
        Places::Definition | Places::Implementation => {
            super::parse::<GotoDefinition>(result).flatten()
        }
    }
}

/// Вид вопроса о параметрах: как он вызван.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// Вручную: Ctrl+P.
    Invoked,
    /// Набран знак вызова сервера.
    Typed(char),
    /// Подсказка видна, а курсор или текст сдвинулись.
    Moved,
}

impl Call {
    /// `context` вопроса: как он вызван (вручную, знаком, сдвигом) и видна ли уже подсказка.
    pub fn context(&self) -> SignatureHelpContext {
        let (trigger_kind, trigger_character) = match self {
            Call::Invoked => (SignatureHelpTriggerKind::INVOKED, None),
            Call::Typed(char) => (
                SignatureHelpTriggerKind::TRIGGER_CHARACTER,
                Some(char.to_string()),
            ),
            Call::Moved => (SignatureHelpTriggerKind::CONTENT_CHANGE, None),
        };

        SignatureHelpContext {
            trigger_kind,
            trigger_character,
            is_retrigger: *self == Call::Moved,
            active_signature_help: None,
        }
    }
}
