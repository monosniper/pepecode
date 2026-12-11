//! Подсказка параметров (`textDocument/signatureHelp`): появляется у курсора при наборе знаков
//! вызова сервера, обновляется вслед за курсором и правками, пока видна; перегрузки -
//! стрелками; вручную - Ctrl+P. Ответ о другом месте или тексте отбрасывается.

use std::{ops::Range, path::PathBuf};

use lsp_types::{
    ParameterInformation, ParameterLabel, SignatureHelp, SignatureHelpContext,
    SignatureHelpTriggerKind, SignatureInformation,
};
use pepe_core::Cursor;

use crate::lang::hints::msg::Call;
use crate::text::Phrase;

impl Call {
    /// `context` вопроса: как он вызван (вручную, знаком, сдвигом) и видна ли уже подсказка.
    pub(crate) fn context(&self) -> SignatureHelpContext {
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

/// Подсказка параметров для кадра: подпись, текущий параметр в ней, номер перегрузки и точка
/// места, о котором ответ.
pub(crate) type Tip = (String, Option<Range<usize>>, String, (f64, f64));

/// Сигнатура: подпись и места параметров в ней (в символах).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Signature {
    pub(crate) label: String,
    pub(crate) parameters: Vec<Range<usize>>,
    /// Текущий параметр этой сигнатуры, если сервер называет его у неё.
    active: Option<usize>,
}

/// Ответ о параметрах: сигнатуры, выбранная и текущий параметр.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Help {
    pub(crate) list: Vec<Signature>,
    pub(crate) chosen: usize,
    active: Option<usize>,
}

/// Подсказка параметров у курсора: файл и место, о которых ответ.
#[derive(Debug)]
pub(crate) struct SignatureAnchor {
    pub(crate) file: PathBuf,
    at: Cursor,
    help: Help,
}

impl crate::lang::hints::Hints {
    /// Ответ о параметрах у места `at` файла `file`: подсказка, без вызова - никакой.
    pub(crate) fn show_signature(
        &mut self,
        file: PathBuf,
        at: Cursor,
        result: Option<SignatureHelp>,
    ) {
        self.signature = (result.and_then(Help::of)).map(|help| SignatureAnchor { file, at, help });
    }

    /// Подсказка параметров файла `file` для кадра: подпись, текущий параметр, номер
    /// перегрузки и место, о котором ответ.
    pub(crate) fn signature_tip(
        &self,
        file: &std::path::Path,
    ) -> Option<(String, Option<Range<usize>>, String, Cursor)> {
        let shown = self.signature.as_ref().filter(|shown| shown.file == file)?;
        let (label, active) = shown.help.shown();
        let count = shown.help.list.len();
        let hint = match count > 1 {
            true => Phrase::Overload(shown.help.chosen + 1, count).to_string(),
            false => String::new(),
        };

        Some((label.to_owned(), active, hint, shown.at))
    }

    /// Подсказка параметров гаснет; `true` - была видна.
    pub(crate) fn hide_signature(&mut self) -> bool {
        self.signature.take().is_some()
    }

    /// Видна подсказка параметров.
    pub(crate) fn signature_shown(&self) -> bool {
        self.signature.is_some()
    }

    /// Видна подсказка с несколькими перегрузками.
    pub(crate) fn overloads_shown(&self) -> bool {
        (self.signature.as_ref()).is_some_and(|shown| shown.help.list.len() > 1)
    }

    /// Выбирает перегрузку видимой подсказки на `step` дальше по кругу; `true` - она видна.
    pub(crate) fn turn_signature(&mut self, step: isize) -> bool {
        let Some(shown) = self.signature.as_mut() else {
            return false;
        };
        shown.help.next_overload(step);

        true
    }
}

impl Help {
    /// Ответ сервера; `None` - вызова у курсора нет.
    pub(crate) fn of(result: SignatureHelp) -> Option<Self> {
        let list: Vec<Signature> = result.signatures.into_iter().map(signature).collect();
        if list.is_empty() {
            return None;
        }
        let chosen = (result.active_signature.map(|at| at as usize)).filter(|&at| at < list.len());

        Some(Self {
            chosen: chosen.unwrap_or(0),
            active: result.active_parameter.map(|at| at as usize),
            list,
        })
    }

    /// Подпись выбранной сигнатуры и место текущего параметра в ней.
    pub(crate) fn shown(&self) -> (&str, Option<Range<usize>>) {
        let signature = &self.list[self.chosen];
        let active = signature.active.or(self.active);
        let range = active.and_then(|at| signature.parameters.get(at)).cloned();

        (&signature.label, range)
    }

    /// Выбирает перегрузку на `step` дальше по кругу.
    pub(crate) fn next_overload(&mut self, step: isize) {
        let count = self.list.len() as isize;
        self.chosen = (self.chosen as isize + step).rem_euclid(count) as usize;
    }
}

pub(crate) fn signature(value: SignatureInformation) -> Signature {
    let label = value.label;
    let parameters = (value.parameters.iter().flatten())
        .filter_map(|it| parameter(&label, it))
        .collect();

    Signature {
        parameters,
        active: value.active_parameter.map(|at| at as usize),
        label,
    }
}

/// Место параметра `value` в подписи `label` в символах: подстрока подписи или границы в
/// единицах UTF-16.
fn parameter(label: &str, value: &ParameterInformation) -> Option<Range<usize>> {
    match &value.label {
        ParameterLabel::Simple(text) if !text.is_empty() => {
            let byte = label.find(text.as_str())?;
            let start = label[..byte].chars().count();

            Some(start..start + text.chars().count())
        }
        ParameterLabel::LabelOffsets([start, end]) => {
            let count = label.chars().count();
            let (start, end) = (
                crate::lsp::column(label, *start as usize),
                crate::lsp::column(label, *end as usize),
            );

            (start <= end && end <= count).then_some(start..end)
        }
        ParameterLabel::Simple(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::lsp::language_servers::PendingRequest;
    use serde_json::{Value, json};

    fn help(answer: Value) -> Option<SignatureHelp> {
        crate::lsp::parse::<lsp_types::request::SignatureHelpRequest>(answer).flatten()
    }

    /// Параметр называет строка подписи или пара границ UTF-16, текущий - ответ целиком или
    /// сама сигнатура.
    #[test]
    fn active_parameter_is_found_by_text_or_by_utf16_bounds() {
        let answer = json!({
            "signatures": [
                {"label": "f(😀 $a, int $б)", "parameters": [{"label": [2, 7]}, {"label": [9, 15]}]},
                {"label": "g(int $x, int $y)", "parameters": [{"label": "int $x"}, {"label": "int $y"}],
                 "activeParameter": 0},
            ],
            "activeSignature": 0,
            "activeParameter": 1,
        });
        let mut help = Help::of(self::help(answer).unwrap()).unwrap();
        let (label, range) = help.shown();
        assert_eq!(
            label.chars().collect::<Vec<_>>()[range.unwrap()]
                .iter()
                .collect::<String>(),
            "int $б"
        );
        help.next_overload(1);
        assert_eq!(help.shown(), ("g(int $x, int $y)", Some(2..8)));
        help.next_overload(1);
        assert_eq!(help.chosen, 0);
        help.next_overload(-1);
        assert_eq!(help.chosen, 1);
        assert_eq!(
            Help::of(self::help(json!({"signatures": []})).unwrap()),
            None
        );
        assert_eq!(self::help(Value::Null), None);
        let outside = json!({"signatures": [{"label": "h()", "parameters": [{"label": [5, 9]}]}]});
        let outside = Help::of(self::help(outside).unwrap()).unwrap();
        assert_eq!(outside.shown(), ("h()", None));
    }

    #[test]
    fn typed_call_sign_asks_and_only_the_answer_about_the_current_place_shows() {
        use crate::editor::texts::msg::ScrollAfter;
        use crate::frame::derive::signature;
        use crate::lang::hints::msg::HintsMsg;
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php f");
        let abilities = crate::lsp::language_servers::ServerCapabilities {
            signature: Some(vec!['(', ',']),
            ..Default::default()
        };
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        let asked = |app: &App| {
            let service = app.parts.lsp.service(&command).unwrap();
            let ids: Vec<u64> = (service.asked.iter())
                .filter(|(_, asked)| matches!(asked, PendingRequest::Signature(..)))
                .map(|(id, _)| *id)
                .collect();

            (service.server.id, ids)
        };
        let typed = |text: &str| pepe_core::Command::Type(text.into());
        let reply = |(server, ids): (u64, Vec<u64>), result: Value| {
            let message = json!({"jsonrpc": "2.0", "id": ids[0], "result": result});

            (server, message)
        };
        let answer = || json!({"signatures": [{"label": "f($a)"}]});
        app.edit_shown(typed("x"), ScrollAfter::Reveal);
        assert!(asked(&app).1.is_empty(), "знак не вызывает подсказку");
        app.edit_shown(typed("("), ScrollAfter::Reveal);
        assert_eq!(asked(&app).1.len(), 1);
        // Новый вопрос отменяет прежний.
        app.send(HintsMsg::Signature(Call::Invoked));
        assert_eq!(asked(&app).1.len(), 1);
        app.edit_shown(typed("a"), ScrollAfter::Reveal);
        let (server, message) = reply(asked(&app), answer());
        app.server_replied(server, message);
        assert!(signature(&app.parts).is_none(), "ответ о другом тексте");
        app.send(HintsMsg::Signature(Call::Invoked));
        let (server, message) = reply(asked(&app), answer());
        app.server_replied(server, message);
        assert!(signature(&app.parts).is_some());
        // Вызова у курсора больше нет - подсказка гаснет.
        app.send(HintsMsg::Signature(Call::Invoked));
        let (server, message) = reply(asked(&app), Value::Null);
        app.server_replied(server, message);
        assert!(signature(&app.parts).is_none());
    }
}
