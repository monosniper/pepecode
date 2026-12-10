//! Подсказка параметров (`textDocument/signatureHelp`): появляется у курсора при наборе знаков
//! вызова сервера, обновляется вслед за курсором и правками, пока видна; перегрузки -
//! стрелками; вручную - Ctrl+P. Ответ о другом месте или тексте отбрасывается.

use std::{ops::Range, path::PathBuf};

use lsp_types::{
    ParameterInformation, ParameterLabel, SignatureHelp, SignatureHelpContext,
    SignatureHelpTriggerKind, SignatureInformation,
};
use pepe_core::Cursor;

use crate::app::App;
use crate::lsp::language_servers::{Kind, PendingRequest, Question, send};
use crate::text::Phrase;

/// Вид вопроса о параметрах: как он вызван.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Call {
    /// Вручную: Ctrl+P.
    Invoked,
    /// Набран знак вызова сервера.
    Typed(char),
    /// Подсказка видна, а курсор или текст сдвинулись.
    Moved,
}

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
pub(crate) struct SignatureAnchor {
    pub(crate) file: PathBuf,
    at: Cursor,
    help: Help,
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

fn signature(value: SignatureInformation) -> Signature {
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

impl App {
    /// Набран текст `typed`: знак вызова сервера спрашивает параметры (видимая подсказка
    /// следует за правкой и так, `signature_moved`).
    pub(crate) fn signature_typed(&mut self, typed: &str) {
        let Some(last) = typed.chars().last() else {
            return;
        };
        let language = self.language(self.tabs.active());
        let triggered = (language.and_then(|language| self.lsp.ready(language, false)))
            .and_then(|service| service.abilities.signature.as_ref())
            .is_some_and(|triggers| triggers.contains(&last));
        if triggered {
            self.ask_signature(Call::Typed(last));
        }
    }

    /// Курсор или текст показанной вкладки сдвинулись: видимая подсказка спрашивается заново
    /// (сервер скажет, что вызова больше нет, и она погаснет).
    pub(crate) fn signature_moved(&mut self) {
        if self.lang.signature.is_some() {
            self.ask_signature(Call::Moved);
        }
    }

    /// Спрашивает у сервера параметры вызова у курсора показанной вкладки; прежний вопрос
    /// отменяется.
    pub(crate) fn ask_signature(&mut self, call: Call) {
        let index = self.tabs.active();
        let Some(editor) = self
            .tabs
            .get(index)
            .filter(|editor| editor.selection().is_none() && editor.buffer().is_supported())
        else {
            return self.hide_signature();
        };
        let Some(language) = self.language(index) else {
            return self.hide_signature();
        };
        let Some(service) = self.lsp.ready(language, false) else {
            return self.hide_signature();
        };
        if service.abilities.signature.is_none() {
            return self.hide_signature();
        }
        service.cancel(|asked| matches!(asked, PendingRequest::Signature(..)));
        let question = Question::at(editor, language, Kind::Signature(call), editor.cursor());
        send(service, question, Some(editor.buffer()));
    }

    /// Ответ о параметрах у места `at` файла `file` с номером текста `revision`: о нынешнем
    /// месте показанной вкладки - подсказка, без вызова - подсказка гаснет.
    pub(crate) fn answered_signature(
        &mut self,
        (file, revision, at): (PathBuf, u64, Cursor),
        result: Option<SignatureHelp>,
    ) {
        let Some(editor) = self.tabs.shown() else {
            return;
        };
        let buffer = editor.buffer();
        if buffer.path() != file || buffer.revision() != revision || editor.cursor() != at {
            return;
        }
        let shown = (result.and_then(Help::of)).map(|help| SignatureAnchor { file, at, help });
        self.lang.signature = shown;
        self.redraw();
    }

    /// Подсказка параметров показанной вкладки для кадра: подпись, текущий параметр, номер
    /// перегрузки и точка места, о котором ответ.
    pub(crate) fn signature_at(&mut self) -> Option<Tip> {
        let shown = self.lang.signature.as_ref()?;
        let file = self.tabs.shown()?.buffer().path();
        if shown.file != file {
            return None;
        }
        let (label, active) = shown.help.shown();
        let count = shown.help.list.len();
        let hint = match count > 1 {
            true => Phrase::Overload(shown.help.chosen + 1, count).to_string(),
            false => String::new(),
        };
        let (label, at) = (label.to_owned(), shown.at);

        Some((label, active, hint, self.spot(at)?))
    }

    /// Подсказка параметров гаснет.
    pub(crate) fn hide_signature(&mut self) {
        if self.lang.signature.take().is_some() {
            self.redraw();
        }
    }

    /// Видна подсказка параметров.
    pub(crate) fn signature_shown(&self) -> bool {
        self.lang.signature.is_some()
    }

    /// Видна подсказка с несколькими перегрузками: стрелки вверх и вниз выбирают перегрузку.
    pub(crate) fn overloads_shown(&self) -> bool {
        (self.lang.signature.as_ref()).is_some_and(|shown| shown.help.list.len() > 1)
    }

    /// Выбирает перегрузку видимой подсказки на `step` дальше по кругу.
    pub(crate) fn turn_signature(&mut self, step: isize) {
        if let Some(shown) = self.lang.signature.as_mut() {
            shown.help.next_overload(step);
            self.redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php f");
        let abilities = crate::lsp::language_servers::ServerCapabilities {
            signature: Some(vec!['(', ',']),
            ..Default::default()
        };
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        let asked = |app: &mut App| {
            let service = app.lsp.service(&command).unwrap();

            (service.asked.values())
                .filter(|asked| matches!(asked, PendingRequest::Signature(..)))
                .count()
        };
        app.signature_typed("x");
        assert_eq!(asked(&mut app), 0);
        app.signature_typed("(");
        assert_eq!(asked(&mut app), 1);
        // Новый вопрос отменяет прежний.
        app.ask_signature(Call::Invoked);
        assert_eq!(asked(&mut app), 1);
        let buffer = app.tabs[0].buffer();
        let (file, revision) = (buffer.path().to_owned(), buffer.revision());
        let cursor = app.tabs[0].cursor();
        let answer = || help(json!({"signatures": [{"label": "f($a)"}]}));
        app.answered_signature((file.clone(), revision + 1, cursor), answer());
        assert!(app.lang.signature.is_none(), "ответ о другом тексте");
        app.answered_signature((file.clone(), revision, cursor), answer());
        assert!(app.lang.signature.is_some());
        // Вызова у курсора больше нет - подсказка гаснет.
        app.answered_signature((file, revision, cursor), None);
        assert!(app.lang.signature.is_none());
    }
}
