//! Подсказка параметров (`textDocument/signatureHelp`): сигнатуры ответа, текущий параметр,
//! перегрузки.

use std::ops::Range;

use lsp_types::{ParameterInformation, ParameterLabel, SignatureHelp, SignatureInformation};

/// Сигнатура: подпись и места параметров в ней (в символах).
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    pub label: String,
    pub parameters: Vec<Range<usize>>,
    /// Текущий параметр этой сигнатуры, если сервер называет его у неё.
    active: Option<usize>,
}

/// Ответ о параметрах: сигнатуры, выбранная и текущий параметр.
#[derive(Clone, Debug, PartialEq)]
pub struct SignatureList {
    pub list: Vec<Signature>,
    pub chosen: usize,
    active: Option<usize>,
}

impl SignatureList {
    /// Ответ сервера; `None` - вызова у курсора нет.
    pub fn of(result: SignatureHelp) -> Option<Self> {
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
    pub fn shown(&self) -> (&str, Option<Range<usize>>) {
        let signature = &self.list[self.chosen];
        let active = signature.active.or(self.active);
        let range = active.and_then(|at| signature.parameters.get(at)).cloned();

        (&signature.label, range)
    }

    /// Выбирает перегрузку на `step` дальше по кругу.
    pub fn next_overload(&mut self, step: isize) {
        let count = self.list.len() as isize;
        self.chosen = (self.chosen as isize + step).rem_euclid(count) as usize;
    }
}

pub fn signature(value: SignatureInformation) -> Signature {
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
        let mut help = SignatureList::of(self::help(answer).unwrap()).unwrap();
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
            SignatureList::of(self::help(json!({"signatures": []})).unwrap()),
            None
        );
        assert_eq!(self::help(Value::Null), None);
        let outside = json!({"signatures": [{"label": "h()", "parameters": [{"label": [5, 9]}]}]});
        let outside = SignatureList::of(self::help(outside).unwrap()).unwrap();
        assert_eq!(outside.shown(), ("h()", None));
    }
}
