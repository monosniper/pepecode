//! Замечания языкового сервера и вопрос об их исправлениях.

use lsp_types::{
    CodeActionContext, CodeActionKind, CodeActionParams, Diagnostic, DiagnosticSeverity,
    NumberOrString, PartialResultParams, Position, TextDocumentPositionParams,
    WorkDoneProgressParams,
};
use pepe_core::TextPosition;

use crate::diag::{Code, PROBLEMS, Problem};

/// Предел строки и столбца из уведомления сервера: дальше - "до конца".
const MAX_POSITION: usize = 1 << 24;

/// Предел сообщения замечания в символах: длиннее - обрезается многоточием.
const MESSAGE: usize = 1000;

/// Ошибки и предупреждения из уведомления сервера; сведения и советы не показываются.
pub fn problems(list: Vec<Diagnostic>) -> Vec<Problem> {
    let point = |at: Position| TextPosition {
        line: (at.line as usize).min(MAX_POSITION),
        column: (at.character as usize).min(MAX_POSITION),
    };
    let problem = |value: Diagnostic| {
        // Без важности - ошибка.
        let is_error = match value.severity.unwrap_or(DiagnosticSeverity::ERROR) {
            DiagnosticSeverity::ERROR => true,
            DiagnosticSeverity::WARNING => false,
            _ => return None,
        };
        let code = value.code.map(|code| match code {
            NumberOrString::Number(number) => Code::Number(number),
            NumberOrString::String(text) => Code::Text(text),
        });

        Some(Problem {
            start: point(value.range.start),
            end: point(value.range.end),
            is_error,
            message: truncate_message(value.message.lines().next().unwrap_or_default()),
            code,
        })
    };

    list.into_iter()
        .filter_map(problem)
        .take(PROBLEMS)
        .collect()
}

/// Сообщение не длиннее `MESSAGE` символов.
fn truncate_message(message: &str) -> String {
    match message.char_indices().nth(MESSAGE) {
        Some((at, _)) => format!("{}…", &message[..at]),
        None => message.to_owned(),
    }
}

/// Параметры вопроса о быстрых исправлениях у места `at` (строка и позиция UTF-16) с
/// замечаниями сервера `problems` у него: исправления сервер привязывает только к замечаниям
/// из контекста вопроса.
pub fn fixes(at: TextDocumentPositionParams, problems: &[Problem]) -> CodeActionParams {
    let point = lsp_types::Range::new(at.position, at.position);
    let place = |at: TextPosition| Position::new(at.line as u32, at.column as u32);
    let diagnostic = |problem: &Problem| {
        let range = lsp_types::Range::new(place(problem.start), place(problem.end));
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
        text_document: at.text_document,
        range: point,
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

    /// Важность - ошибка, предупреждение, сведение, совет или её нет; код - строка или число.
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
        let found = problems(diagnostics(params));
        assert_eq!(found.len(), 3);
        assert!(found[0].is_error && found[2].is_error);
        assert_eq!(found[2].code, Some(Code::Number(7)));
        assert_eq!(found[1].message, "Method nope() not found");
        assert_eq!(
            found[1].start,
            TextPosition {
                line: 51,
                column: 8
            }
        );
        // Конец "до конца файла" огромным числом не раздувает подчёркивания.
        let endless = json!({"uri": "file:///a.php", "diagnostics": [{"severity": 1,
            "message": "x", "range": {"start": {"line": 0, "character": u32::MAX},
            "end": {"line": u32::MAX, "character": 0}}}]});
        let found = problems(diagnostics(endless));
        assert_eq!(
            (found[0].start.column, found[0].end.line),
            (MAX_POSITION, MAX_POSITION)
        );
    }

    #[test]
    fn flood_of_problems_is_cut() {
        let one = json!({"severity": 1, "message": "я".repeat(MESSAGE + 5), "range": {
            "start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}});
        let found = problems(diagnostics(json!({"uri": "file:///a.php",
            "diagnostics": vec![one; PROBLEMS + 1]})));

        assert_eq!(found.len(), PROBLEMS);
        assert_eq!(found[0].message.chars().count(), MESSAGE + 1);
        assert!(found[0].message.ends_with('…'));
    }

    /// Вопрос об исправлениях несёт замечания места с их кодом и просит только `quickfix`.
    #[test]
    fn fixes_question_carries_the_problems_and_asks_only_quick_fixes() {
        let at = |column| pepe_core::TextPosition { line: 99, column };
        let problem = Problem {
            start: at(62),
            end: at(87),
            is_error: false,
            message: "m".into(),
            code: Some(Code::Text("c".into())),
        };
        let document = TextDocumentIdentifier::new(crate::lsp::uri(Path::new("/p/a.php")));
        let place = TextDocumentPositionParams::new(document, Position::new(99, 67));
        let asked = serde_json::to_value(fixes(place, &[problem])).unwrap();
        let range = json!({"start": {"line": 99, "character": 62},
                           "end": {"line": 99, "character": 87}});
        assert_eq!(
            asked.pointer("/context/diagnostics/0/code"),
            Some(&json!("c"))
        );
        assert_eq!(asked.pointer("/context/diagnostics/0/range"), Some(&range));
        assert_eq!(
            asked.pointer("/context/diagnostics/0/severity"),
            Some(&json!(2))
        );
        assert_eq!(asked.pointer("/context/only"), Some(&json!(["quickfix"])));
    }
}
