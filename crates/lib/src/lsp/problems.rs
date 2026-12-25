//! Замечания языкового сервера и параметры вопроса о быстрых исправлениях.

use lsp_types::{
    CodeActionContext, CodeActionKind, CodeActionParams, Diagnostic, DiagnosticSeverity,
    NumberOrString, PartialResultParams, Position, TextDocumentPositionParams,
    WorkDoneProgressParams,
};
use pepe_core::TextPosition;

use crate::diag::{Code, PROBLEMS, Problem};

/// Предел номера строки и столбца из уведомления сервера: большее число означает "до конца".
const MAX_POSITION: usize = 1 << 24;

/// Предел длины сообщения в символах; более длинное обрезается многоточием.
const MESSAGE: usize = 1000;

/// Читает ошибки и предупреждения из уведомления сервера; сведения и советы пропускает.
pub fn problems(list: Vec<Diagnostic>) -> Vec<Problem> {
    let text_position = |position: Position| TextPosition {
        line: (position.line as usize).min(MAX_POSITION),
        column: (position.character as usize).min(MAX_POSITION),
    };
    let problem = |diagnostic: Diagnostic| {
        // Замечание без важности считается ошибкой.
        let is_error = match diagnostic.severity.unwrap_or(DiagnosticSeverity::ERROR) {
            DiagnosticSeverity::ERROR => true,
            DiagnosticSeverity::WARNING => false,
            _ => return None,
        };
        let code = diagnostic.code.map(|code| match code {
            NumberOrString::Number(number) => Code::Number(number),
            NumberOrString::String(text) => Code::Text(text),
        });

        Some(Problem {
            start: text_position(diagnostic.range.start),
            end: text_position(diagnostic.range.end),
            is_error,
            message: truncate_message(diagnostic.message.lines().next().unwrap_or_default()),
            code,
        })
    };

    list.into_iter()
        .filter_map(problem)
        .take(PROBLEMS)
        .collect()
}

/// Обрезает сообщение до `MESSAGE` символов.
fn truncate_message(message: &str) -> String {
    match message.char_indices().nth(MESSAGE) {
        Some((end, _)) => format!("{}…", &message[..end]),
        None => message.to_owned(),
    }
}

/// Параметры вопроса о быстрых исправлениях в месте `target` с замечаниями сервера `problems`.
/// Сервер предлагает исправления только для тех замечаний, которые есть в вопросе.
pub fn fixes(target: TextDocumentPositionParams, problems: &[Problem]) -> CodeActionParams {
    let target_range = lsp_types::Range::new(target.position, target.position);
    let protocol_position =
        |position: TextPosition| Position::new(position.line as u32, position.column as u32);
    let diagnostic = |problem: &Problem| {
        let range = lsp_types::Range::new(
            protocol_position(problem.start),
            protocol_position(problem.end),
        );
        let severity = match problem.is_error {
            true => DiagnosticSeverity::ERROR,
            false => DiagnosticSeverity::WARNING,
        };
        let code = (problem.code.clone()).map(|code| match code {
            Code::Number(number) => NumberOrString::Number(number),
            Code::Text(text) => NumberOrString::String(text),
        });
        let message = problem.message.clone();

        Diagnostic::new(range, Some(severity), code, None, message, None, None)
    };

    CodeActionParams {
        text_document: target.text_document,
        range: target_range,
        context: CodeActionContext {
            diagnostics: problems.iter().map(diagnostic).collect(),
            only: Some(vec![CodeActionKind::QUICKFIX]),
            trigger_kind: None,
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use std::path::Path;

    use lsp_types::{PublishDiagnosticsParams, TextDocumentIdentifier};
    use serde_json::{Value, json};

    fn diagnostics(params: Value) -> Vec<Diagnostic> {
        let params: PublishDiagnosticsParams = serde_json::from_value(params).unwrap();

        params.diagnostics
    }

    /// Сервер может прислать ошибку, предупреждение, сведение, совет или не указать важность, а
    /// код - строкой или числом.
    #[test]
    fn errors_and_warnings_are_kept_hints_dropped() {
        let range = |line| json!({"start": {"line": line, "character": 8}, "end": {"line": line, "character": 13}});
        let params = json!({"uri": "file:///a.php", "diagnostics": [
            {"range": range(49), "severity": 4, "message": "Unused variable $x"},
            {"range": range(50), "severity": 1, "message": "Unexpected token ';'"},
            {"range": range(51), "severity": 2, "message": "Method nope() not found\nmore"},
            {"range": range(52), "severity": 3, "message": "Sniff", "code": 7},
            {"range": range(53), "message": "No severity", "code": 7},
        ]});
        let file_problems = problems(diagnostics(params));
        assert_eq!(file_problems.len(), 3);
        assert!(file_problems[0].is_error && file_problems[2].is_error);
        assert_eq!(file_problems[2].code, Some(Code::Number(7)));
        assert_eq!(file_problems[1].message, "Method nope() not found");
        assert_eq!(
            file_problems[1].start,
            TextPosition {
                line: 51,
                column: 8
            }
        );
        // Сервер может указать конец "до конца файла" огромным числом; оно не должно раздуть
        // подчёркивания.
        let endless = json!({"uri": "file:///a.php", "diagnostics": [{"severity": 1,
            "message": "x", "range": {"start": {"line": 0, "character": u32::MAX},
            "end": {"line": u32::MAX, "character": 0}}}]});
        let file_problems = problems(diagnostics(endless));
        assert_eq!(
            (file_problems[0].start.column, file_problems[0].end.line),
            (MAX_POSITION, MAX_POSITION)
        );
    }

    #[test]
    fn flood_of_problems_is_cut() {
        let diagnostic = json!({"severity": 1, "message": "я".repeat(MESSAGE + 5), "range": {
            "start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}});
        let file_problems = problems(diagnostics(json!({"uri": "file:///a.php",
            "diagnostics": vec![diagnostic; PROBLEMS + 1]})));

        assert_eq!(file_problems.len(), PROBLEMS);
        assert_eq!(file_problems[0].message.chars().count(), MESSAGE + 1);
        assert!(file_problems[0].message.ends_with('…'));
    }

    /// Вопрос об исправлениях содержит замечания вместе с их кодом и просит только `quickfix`.
    #[test]
    fn fixes_question_carries_the_problems_and_asks_only_quick_fixes() {
        let position = |column| pepe_core::TextPosition { line: 99, column };
        let problem = Problem {
            start: position(62),
            end: position(87),
            is_error: false,
            message: "m".into(),
            code: Some(Code::Text("c".into())),
        };
        let document = TextDocumentIdentifier::new(crate::lsp::uri(Path::new("/p/a.php")));
        let target = TextDocumentPositionParams::new(document, Position::new(99, 67));
        let params = serde_json::to_value(fixes(target, &[problem])).unwrap();
        let range = json!({"start": {"line": 99, "character": 62},
                           "end": {"line": 99, "character": 87}});
        assert_eq!(
            params.pointer("/context/diagnostics/0/code"),
            Some(&json!("c"))
        );
        assert_eq!(params.pointer("/context/diagnostics/0/range"), Some(&range));
        assert_eq!(
            params.pointer("/context/diagnostics/0/severity"),
            Some(&json!(2))
        );
        assert_eq!(params.pointer("/context/only"), Some(&json!(["quickfix"])));
    }
}
