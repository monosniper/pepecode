//! Подсказка параметров вызова из ответа на `textDocument/signatureHelp`: сигнатуры, текущий
//! параметр, выбор перегрузки.

use std::ops::Range;

use lsp_types::{ParameterInformation, ParameterLabel, SignatureHelp, SignatureInformation};

/// Сигнатура: подпись и диапазоны параметров в ней (в символах).
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    pub label: String,
    pub parameters: Vec<Range<usize>>,
    /// Текущий параметр, если сервер указал его у самой сигнатуры.
    active: Option<usize>,
}

/// Ответ сервера о параметрах: сигнатуры, номер выбранной и текущий параметр.
#[derive(Clone, Debug, PartialEq)]
pub struct SignatureList {
    pub list: Vec<Signature>,
    pub chosen_index: usize,
    /// Перегрузку выбрал пользователь, а не сервер.
    is_chosen_by_user: bool,
    active: Option<usize>,
}

impl SignatureList {
    /// Читает ответ сервера; `None` - курсор не внутри вызова.
    pub fn of(result: SignatureHelp) -> Option<Self> {
        let list: Vec<Signature> = result.signatures.into_iter().map(signature).collect();
        if list.is_empty() {
            return None;
        }
        let chosen_index = (result.active_signature.map(|index| index as usize))
            .filter(|&index| index < list.len());

        Some(Self {
            chosen_index: chosen_index.unwrap_or(0),
            is_chosen_by_user: false,
            active: result.active_parameter.map(|index| index as usize),
            list,
        })
    }

    /// Подпись выбранной сигнатуры и диапазон текущего параметра в ней.
    pub fn chosen_label(&self) -> (&str, Option<Range<usize>>) {
        let signature = &self.list[self.chosen_index];
        let active = signature.active.or(self.active);
        let range = active
            .and_then(|index| signature.parameters.get(index))
            .cloned();

        (&signature.label, range)
    }

    /// Сохраняет выбор пользователя, сделанный в прежнем списке `old`, если сигнатуры те же.
    pub fn keep_choice(&mut self, old: &Self) {
        let labels = |signatures: &Self| {
            let labels = signatures
                .list
                .iter()
                .map(|signature| signature.label.clone());

            labels.collect::<Vec<_>>()
        };
        if old.is_chosen_by_user && labels(self) == labels(old) {
            (self.chosen_index, self.is_chosen_by_user) = (old.chosen_index, true);
        }
    }

    /// Переходит на `step` перегрузок вперёд или назад по кругу.
    pub fn next_overload(&mut self, step: isize) {
        let count = self.list.len() as isize;
        self.chosen_index = (self.chosen_index as isize + step).rem_euclid(count) as usize;
        self.is_chosen_by_user = true;
    }
}

pub fn signature(value: SignatureInformation) -> Signature {
    let label = value.label;
    // Байт, с которого ищется следующий параметр-подстрока: имя функции и прежние параметры могут
    // содержать тот же текст.
    let mut search_start = label.find('(').map_or(0, |bracket| bracket + 1);
    let parameters = (value.parameters.iter().flatten())
        .filter_map(|it| parameter(&label, it, &mut search_start))
        .collect();

    Signature {
        parameters,
        active: value.active_parameter.map(|index| index as usize),
        label,
    }
}

/// Диапазон параметра `value` в подписи `label` в символах. Сервер задаёт параметр подстрокой
/// подписи или границами в единицах UTF-16. Подстрока ищется с байта `search_start`, и он
/// переходит за неё; если дальше её нет - во всей подписи.
fn parameter(
    label: &str,
    value: &ParameterInformation,
    search_start: &mut usize,
) -> Option<Range<usize>> {
    match &value.label {
        ParameterLabel::Simple(text) if !text.is_empty() => {
            let byte_index = match label[*search_start..].find(text.as_str()) {
                Some(offset) => *search_start + offset,
                None => label.find(text.as_str())?,
            };
            *search_start = byte_index + text.len();
            let start = label[..byte_index].chars().count();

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

    /// Сервер задаёт параметр подстрокой подписи или парой границ UTF-16, а текущий параметр - у
    /// всего ответа или у отдельной сигнатуры.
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
        let mut signatures = SignatureList::of(self::help(answer).unwrap()).unwrap();
        let (label, range) = signatures.chosen_label();
        assert_eq!(
            label.chars().collect::<Vec<_>>()[range.unwrap()]
                .iter()
                .collect::<String>(),
            "int $б"
        );
        signatures.next_overload(1);
        assert_eq!(signatures.chosen_label(), ("g(int $x, int $y)", Some(2..8)));
        signatures.next_overload(1);
        assert_eq!(signatures.chosen_index, 0);
        signatures.next_overload(-1);
        assert_eq!(signatures.chosen_index, 1);
        assert_eq!(
            SignatureList::of(self::help(json!({"signatures": []})).unwrap()),
            None
        );
        assert_eq!(self::help(Value::Null), None);
        let outside_answer =
            json!({"signatures": [{"label": "h()", "parameters": [{"label": [5, 9]}]}]});
        let outside = SignatureList::of(self::help(outside_answer).unwrap()).unwrap();
        assert_eq!(outside.chosen_label(), ("h()", None));
    }

    #[test]
    fn parameter_text_is_not_looked_for_in_the_name_or_other_parameters() {
        let answer = json!({"signatures": [{
            "label": "fn a(a: i32, ab: i32, b: i32)",
            "parameters": [{"label": "a"}, {"label": "ab"}, {"label": "b"}],
        }]});
        let signatures = SignatureList::of(self::help(answer).unwrap()).unwrap();
        assert_eq!(signatures.list[0].parameters, [5..6, 13..15, 22..23]);
        // Подпись без скобок и параметры не по порядку.
        let answer = json!({"signatures": [{
            "label": "a -> b", "parameters": [{"label": "b"}, {"label": "a"}],
        }]});
        let signatures = SignatureList::of(self::help(answer).unwrap()).unwrap();
        assert_eq!(signatures.list[0].parameters, [5..6, 0..1]);
    }

    #[test]
    fn choice_is_kept_while_the_signatures_are_the_same() {
        let signatures = |labels: &[&str]| {
            let list: Vec<_> = labels.iter().map(|label| json!({"label": label})).collect();

            SignatureList::of(self::help(json!({"signatures": list})).unwrap()).unwrap()
        };
        let mut old = signatures(&["f()", "f(a)"]);
        old.next_overload(1);
        let mut same = signatures(&["f()", "f(a)"]);
        same.keep_choice(&old);
        assert_eq!(same.chosen_index, 1);
        let mut other = signatures(&["g()", "g(a)"]);
        other.keep_choice(&old);
        assert_eq!(other.chosen_index, 0);
        // Выбор сервера сменяется его же новым выбором.
        let mut answer = signatures(&["f()", "f(a)"]);
        answer.chosen_index = 1;
        let mut next_answer = signatures(&["f()", "f(a)"]);
        next_answer.keep_choice(&answer);
        assert_eq!(next_answer.chosen_index, 0);
    }
}
