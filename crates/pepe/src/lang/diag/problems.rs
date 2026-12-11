//! Замечания языковых серверов и своих проверок: сведение по файлу, подчёркивание в тексте,
//! отметки у полосы прокрутки и подсказка под указателем.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString, Position};
use pepe_core::{Cursor, Editor};

use crate::{editor::Texts, lang::syntax::follow::moved};
use crate::{lsp, paint::Start};

impl crate::lang::diag::Diag {
    /// Сводит ошибки файлов `files` по тексту вкладок `tabs`; список файлов с замечаниями
    /// пересобирается один раз, если хоть один файл в него вошёл, вышел или сменил худший
    /// уровень.
    pub(crate) fn remerge_many<'a>(
        &mut self,
        files: impl IntoIterator<Item = &'a Path>,
        texts: &Texts,
    ) {
        let mut changed = false;
        for file in files {
            changed |= self.merge(file, texts.get(file));
        }
        if changed {
            self.problems.flagged = Arc::new(flagged(&self.problems.merged));
        }
    }

    /// Текст `file` закрыт: замечания сервера о нём сняты, свои проверки остаются - они о
    /// файле на диске; подсказка замечания снята.
    pub(crate) fn problems_closed(&mut self, file: &Path) {
        for served in self.problems.served.values_mut() {
            served.remove(file);
        }
        if self.merge(file, None) {
            self.problems.flagged = Arc::new(flagged(&self.problems.merged));
        }
        self.problems.tip = None;
    }

    /// Сводит ошибки файла `file`: от языкового сервера и от своих проверок. Позиции сервера
    /// хранятся в единицах UTF-16 и у открытого файла переводятся в символы по его тексту;
    /// закрытому нужны только строки - для отметок в дереве. `true` - файл вошёл в список файлов
    /// с замечаниями, вышел или сменил худший уровень.
    fn merge(&mut self, file: &Path, editor: Option<&Editor>) -> bool {
        let buffer = editor.map(Editor::buffer);
        let served = (self.problems.served.values())
            .filter_map(|files| files.get(file))
            .flatten()
            .map(|problem| match buffer {
                Some(buffer) => Problem {
                    start: lsp::cursor(buffer, problem.start.line, problem.start.column),
                    end: lsp::cursor(buffer, problem.end.line, problem.end.column),
                    ..problem.clone()
                },
                None => problem.clone(),
            });
        let own = self.checks.checked.get(file).into_iter().flatten().cloned();
        let all: Vec<Problem> = served.chain(own).collect();
        let was = self.problems.merged.get(file).map(|list| has_error(list));
        let now = (!all.is_empty()).then(|| has_error(&all));
        if all.is_empty() {
            self.problems.merged.remove(file);
        } else {
            self.problems.merged.insert(file.to_owned(), all);
        }
        self.underline(file, editor);

        was != now
    }

    /// Подчёркивания ошибок файла `file` и отметки их начал: строятся только у открытой
    /// вкладки, по её тексту.
    fn underline(&mut self, file: &Path, editor: Option<&Editor>) {
        let lines = (editor.zip(self.problems.merged.get(file))).map(|(editor, problems)| {
            let last = editor.buffer().line_count().saturating_sub(1);

            (underlines(problems, last), starts(problems, last))
        });
        match lines {
            Some(lines) => self.problems.underlined.insert(file.to_owned(), lines),
            None => self.problems.underlined.remove(file),
        };
    }

    /// Замечания файла `file` едут вслед за правками `moves` до нового ответа о нём; замечание,
    /// начало которого заменено, снимается. `true` - у файла были замечания, они сведены заново.
    pub(crate) fn follow_problems(
        &mut self,
        file: &Path,
        moves: &[pepe_core::Change],
        texts: &Texts,
    ) -> bool {
        if moves.is_empty() {
            return false;
        }
        let shift = |problems: &mut Vec<Problem>, unit: fn(&pepe_core::Spot) -> usize| {
            problems.retain_mut(|problem| {
                let at = |at: Cursor| {
                    let ((line, column), kept) = moved((at.line, at.column), moves, unit);

                    (Cursor { line, column }, kept)
                };
                let ((start, kept), (end, _)) = (at(problem.start), at(problem.end));
                (problem.start, problem.end) = (start, end);

                kept
            });
        };
        let served = self.problems.served.values_mut();
        let mut found = false;
        for problems in served.filter_map(|files| files.get_mut(file)) {
            shift(problems, |spot| spot.utf16);
            found = true;
        }
        if let Some(problems) = self.checks.checked.get_mut(file) {
            shift(problems, |spot| spot.chars);
            found = true;
        }
        if found {
            self.remerge_many([file], texts);
        }

        found
    }

    /// Пересобирает ошибки всех файлов: сервер остановился или сменился проект.
    pub(crate) fn remerge_all(&mut self, texts: &Texts) {
        let files: HashSet<PathBuf> = (self.problems.merged.keys())
            .chain(self.problems.served.values().flat_map(HashMap::keys))
            .chain(self.checks.checked.keys())
            .cloned()
            .collect();
        self.remerge_many(files.iter().map(PathBuf::as_path), texts);
    }

    /// Ошибки файла `file` от сервера с номером запуска `server` заменяют прежние ошибки этого
    /// сервера.
    pub(crate) fn diagnosed(
        &mut self,
        server: u64,
        file: &Path,
        problems: Vec<Problem>,
        texts: &Texts,
    ) {
        let served = self.problems.served.entry(server).or_default();
        if problems.is_empty() {
            served.remove(file);
        } else {
            served.insert(file.to_owned(), problems);
        }
        self.remerge_many([file], texts);
    }

    /// Начало первой ошибки (иначе - предупреждения) на строке `line` файла `file` с
    /// последней строкой `last`.
    pub(crate) fn first_problem(&self, file: &Path, line: usize, last: usize) -> Option<Cursor> {
        (self.problems.merged.get(file).into_iter().flatten())
            .filter(|problem| problem.start.line.min(last) == line)
            .min_by_key(|problem| (!problem.error, problem.start.column))
            .map(|problem| problem.start)
    }

    /// Текст замечаний файла `file`, накрывающих место `cursor`, и есть ли среди них ошибка.
    pub(crate) fn problems_at(&self, file: &Path, cursor: Cursor) -> Option<(String, bool)> {
        let inside = |problem: &&Problem| covers(problem, cursor);
        let found: Vec<&Problem> = self
            .problems
            .merged
            .get(file)?
            .iter()
            .filter(inside)
            .collect();
        let text: Vec<&str> = found
            .iter()
            .map(|problem| problem.message.as_str())
            .collect();
        // Цвет текста - как у подчёркивания: красный, если среди них есть ошибка.
        let error = found.iter().any(|problem| problem.error);

        (!found.is_empty()).then(|| (text.join(" · "), error))
    }

    /// Текст замечания под указателем у точки `at`; `true` - он сменился.
    pub(crate) fn point_problem(&mut self, tip: Option<(String, bool)>, at: (f64, f64)) -> bool {
        let same = tip.as_ref().map(|(text, _)| text.as_str())
            == self.problems.tip.as_ref().map(|tip| tip.text.as_str());
        if !same {
            self.problems.tip = tip.map(|(text, error)| Tip { at, text, error });
        }

        !same
    }

    /// Замечания серверов, накрывающие место `at` файла `file`, - для вопроса об исправлениях.
    pub(crate) fn served_at(&self, file: &Path, at: Cursor) -> Vec<Diagnostic> {
        self.problems.served_at(file, at)
    }
}

/// Ошибка или предупреждение сервера или своей проверки в файле.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    start: Cursor,
    end: Cursor,
    error: bool,
    message: String,
    /// Код замечания сервера.
    code: Option<NumberOrString>,
}

impl Problem {
    /// Замечание своей проверки `check` к строке `line` (от нуля): от первого непробельного
    /// знака `from` до конца строки.
    pub fn noted(check: &str, line: usize, from: usize, message: &str) -> Self {
        Self {
            start: Cursor { line, column: from },
            end: Cursor {
                line,
                column: usize::MAX,
            },
            error: false,
            message: format!("{check}: {message}"),
            code: None,
        }
    }
}

/// Замечания языковых серверов и своих проверок: сведённые по файлам, подчёркивания, файлы
/// с ошибками и подсказка под указателем.
#[derive(Debug, Default)]
pub(crate) struct Problems {
    /// Ошибки и предупреждения по файлам для показа: от языковых серверов (`served`) и своих
    /// проверок вместе.
    pub(crate) merged: HashMap<PathBuf, Vec<Problem>>,
    /// Ошибки от языковых серверов по номеру запуска сервера.
    pub(crate) served: HashMap<u64, HashMap<PathBuf, Vec<Problem>>>,
    /// Подчёркивания ошибок открытых вкладок: считаются, когда ошибки меняются, а не на
    /// каждом кадре.
    pub(crate) underlined: HashMap<PathBuf, (Underlines, ProblemLines)>,
    /// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка: для волны у
    /// вкладок и в дереве.
    pub(crate) flagged: Arc<Vec<(PathBuf, bool)>>,
    pub(crate) tip: Option<Tip>,
}

impl Problems {
    /// Замечания серверов, накрывающие место `at` файла `file` (строка и позиция UTF-16), -
    /// `Diagnostic` протокола для контекста вопроса о действиях у места: исправления сервер
    /// привязывает только к замечаниям из этого контекста.
    pub(crate) fn served_at(&self, file: &Path, at: Cursor) -> Vec<Diagnostic> {
        let point = |at: Cursor| Position::new(at.line as u32, at.column as u32);

        (self.served.values())
            .filter_map(|files| files.get(file))
            .flatten()
            .filter(|problem| problem.start <= at && at <= problem.end)
            .map(|problem| {
                let range = lsp_types::Range::new(point(problem.start), point(problem.end));
                let severity = match problem.error {
                    true => DiagnosticSeverity::ERROR,
                    false => DiagnosticSeverity::WARNING,
                };
                let (code, message) = (problem.code.clone(), problem.message.clone());

                Diagnostic::new(range, Some(severity), code, None, message, None, None)
            })
            .collect()
    }
}

/// Текст замечаний под указателем.
#[derive(Debug)]
pub(crate) struct Tip {
    /// Точка окна, у которой он всплывает.
    pub(crate) at: (f64, f64),
    pub(crate) text: String,
    /// Среди замечаний есть ошибка: текст красный.
    pub(crate) error: bool,
}

/// Места ошибок файла для отрисовки: строка, начало и конец в символах, ошибка ли это.
pub(crate) type Underlines = Arc<Vec<(usize, usize, usize, bool)>>;

/// Строки начал замечаний: отметки у полосы прокрутки.
pub(crate) type ProblemLines = Arc<Vec<Start>>;

/// Строки начал замечаний `problems`, не дальше последней строки `last`, по одной на строку:
/// ошибка ли среди них есть и их тексты, ошибки первыми.
pub(crate) fn starts(problems: &[Problem], last: usize) -> ProblemLines {
    let mut sorted: Vec<&Problem> = problems.iter().collect();
    sorted.sort_by_key(|problem| (problem.start.line.min(last), !problem.error));
    let starts = sorted.chunk_by(|a, b| a.start.line.min(last) == b.start.line.min(last));
    let starts = starts.map(|line| {
        let texts: Vec<&str> = line
            .iter()
            .map(|problem| problem.message.as_str())
            .collect();
        Start {
            line: line[0].start.line.min(last),
            error: line[0].error,
            text: texts.join(" · ").into(),
        }
    });

    Arc::new(starts.collect())
}

/// Места ошибок `problems` файла для отрисовки: строка, начало и конец в символах и
/// ошибка ли это; по порядку строк. Сервер может указать конец "до конца файла" огромным
/// числом: строки берутся не дальше последней `last`.
/// Ячейка `at` под подчёркиванием места: то же правило, что в `underlines`.
pub(crate) fn covers(problem: &Problem, at: Cursor) -> bool {
    let (start, end) = (problem.start, problem.end);
    let from = if at.line == start.line {
        start.column
    } else {
        0
    };
    let to = end.column.max(from.saturating_add(1));

    (start.line, start.column) <= (at.line, at.column)
        && (at.line < end.line || (at.line == end.line && at.column < to))
}

pub(crate) fn underlines(problems: &[Problem], last: usize) -> Underlines {
    let mut lines = Vec::new();
    for problem in problems {
        let (start, end) = (problem.start, problem.end);
        for line in start.line.min(last)..=end.line.min(last) {
            let from = if line == start.line { start.column } else { 0 };
            let to = if line == end.line {
                end.column
            } else {
                usize::MAX
            };
            // Пустое место ошибки (пропущен знак) подчёркивается на ширину символа.
            lines.push((line, from, to.max(from.saturating_add(1)), problem.error));
        }
    }
    lines.sort_by_key(|line| line.0);

    Arc::new(lines)
}

/// Худший уровень замечаний: `true` - есть ошибка, иначе одни предупреждения.
pub(crate) fn has_error(problems: &[Problem]) -> bool {
    problems.iter().any(|problem| problem.error)
}

/// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка.
pub(crate) fn flagged(problems: &HashMap<PathBuf, Vec<Problem>>) -> Vec<(PathBuf, bool)> {
    let mut flagged: Vec<_> = (problems.iter())
        .map(|(file, list)| (file.clone(), has_error(list)))
        .collect();
    flagged.sort_unstable();

    flagged
}

/// Предел строки и столбца из уведомления сервера: дальше - "до конца".
const FAR: usize = 1 << 24;

/// Сколько замечаний берётся из одного уведомления сервера или одного прогона проверки.
pub(crate) const PROBLEMS: usize = 10_000;

/// Предел сообщения замечания в знаках: длиннее - обрезается многоточием.
const MESSAGE: usize = 1000;

/// Ошибки и предупреждения из уведомления сервера; сведения и советы не показываются.
pub(crate) fn problems(list: Vec<Diagnostic>) -> Vec<Problem> {
    let point = |at: Position| Cursor {
        line: (at.line as usize).min(FAR),
        column: (at.character as usize).min(FAR),
    };
    let problem = |value: Diagnostic| {
        // Без важности - ошибка.
        let error = match value.severity.unwrap_or(DiagnosticSeverity::ERROR) {
            DiagnosticSeverity::ERROR => true,
            DiagnosticSeverity::WARNING => false,
            _ => return None,
        };

        Some(Problem {
            start: point(value.range.start),
            end: point(value.range.end),
            error,
            message: truncate_message(value.message.lines().next().unwrap_or_default()),
            code: value.code,
        })
    };

    list.into_iter()
        .filter_map(problem)
        .take(PROBLEMS)
        .collect()
}

/// Сообщение не длиннее `MESSAGE` знаков.
fn truncate_message(message: &str) -> String {
    match message.char_indices().nth(MESSAGE) {
        Some((at, _)) => format!("{}…", &message[..at]),
        None => message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use lsp_types::PublishDiagnosticsParams;

    #[test]
    fn underlines_below_an_inserted_line_follow_their_text() {
        let source = "<?php\ninterface A\n{\n    function a();\n}\n";
        let (mut app, _events) = crate::app::tests::with_tab("marks.php", source);
        crate::app::tests::opened(&mut app, 0);
        let path = crate::app::tests::tab(&app, 0).buffer().path().to_owned();
        let noted = || vec![Problem::noted("x", 3, 4, "м")];
        app.parts.diag.checks.checked.insert(path.clone(), noted());
        let served = [(path.clone(), noted())].into_iter().collect();
        app.parts.diag.problems.served.insert(1, served);
        app.remap_problems(&path);
        crate::app::tests::insert_line(&mut app);

        let (underlines, starts) = &app.parts.diag.problems.underlined[&path];
        assert!(underlines.iter().all(|line| line.0 == 4) && underlines.len() == 2);
        assert!(starts.iter().all(|start| start.line == 4) && !starts.is_empty());
    }

    #[test]
    fn flagged_files_follow_merged_problems_by_the_worst_level() {
        let (mut app, _events) = crate::app::tests::headless();
        let error = Problem {
            start: Cursor { line: 0, column: 0 },
            end: Cursor { line: 0, column: 1 },
            error: true,
            message: String::new(),
            code: None,
        };
        let (a, b) = (PathBuf::from("/p/a.php"), PathBuf::from("/p/b.php"));
        app.parts
            .diag
            .checks
            .checked
            .insert(b.clone(), vec![error.clone()]);
        app.parts
            .diag
            .checks
            .checked
            .insert(a.clone(), vec![error.clone()]);
        app.remerge_many([b.as_path(), a.as_path()]);
        assert_eq!(
            *app.parts.diag.problems.flagged,
            vec![(a.clone(), true), (b.clone(), true)]
        );
        app.parts.diag.checks.checked.remove(&a);
        app.remap_problems(&a);
        assert_eq!(*app.parts.diag.problems.flagged, vec![(b.clone(), true)]);
        // Замечание своей проверки - предупреждение: файл с одним им отмечен жёлтым.
        let warning = Problem::noted("phpcs", 0, 0, "длинная строка");
        app.parts
            .diag
            .checks
            .checked
            .insert(a.clone(), vec![warning.clone()]);
        app.remap_problems(&a);
        assert_eq!(
            *app.parts.diag.problems.flagged,
            vec![(a.clone(), false), (b.clone(), true)]
        );
        // Ошибка уходит, предупреждение остаётся: уровень файла падает.
        app.parts
            .diag
            .checks
            .checked
            .insert(b.clone(), vec![warning]);
        app.remap_problems(&b);
        assert_eq!(
            *app.parts.diag.problems.flagged,
            vec![(a, false), (b, false)]
        );
    }

    #[test]
    fn tip_covers_only_the_underlined_cells() {
        let at = |line, column| Cursor { line, column };
        let problem = |start, end| Problem {
            start,
            end,
            error: true,
            message: String::new(),
            code: None,
        };
        let wide = problem(at(1, 40), at(3, 2));
        assert!(covers(&wide, at(1, 40)));
        assert!(!covers(&wide, at(1, 39)));
        assert!(covers(&wide, at(2, 0)));
        assert!(covers(&wide, at(3, 1)));
        assert!(!covers(&wide, at(3, 2)));
        assert!(!covers(&wide, at(3, 40)));
        let empty = problem(at(0, 5), at(0, 5));
        assert!(covers(&empty, at(0, 5)));
        assert!(!covers(&empty, at(0, 6)));
        let to_start = problem(at(0, 5), at(1, 0));
        assert!(covers(&to_start, at(1, 0)));
        assert!(!covers(&to_start, at(1, 1)));
    }

    #[test]
    fn problem_over_several_lines_is_underlined_on_each() {
        let at = |line, column| Cursor { line, column };
        let problem = Problem {
            start: at(1, 4),
            end: at(3, 2),
            error: true,
            message: String::new(),
            code: None,
        };
        let empty = Problem {
            start: at(5, 7),
            end: at(5, 7),
            error: false,
            message: String::new(),
            code: None,
        };
        let problems = [empty, problem];
        assert_eq!(
            *underlines(&problems, 10),
            [
                (1, 4, usize::MAX, true),
                (2, 0, usize::MAX, true),
                (3, 0, 2, true),
                (5, 7, 8, false)
            ]
        );
        let far = Problem {
            start: at(1, 0),
            end: at(FAR, FAR),
            error: true,
            message: String::new(),
            code: None,
        };
        assert_eq!(underlines(std::slice::from_ref(&far), 2).len(), 2);
        // Отметка у полосы - одна на строку, по началу замечаний; ошибки первыми.
        let warning = Problem {
            error: false,
            message: "вторая".into(),
            ..far.clone()
        };
        let far = Problem {
            message: "первая".into(),
            ..far
        };
        let start = Start {
            line: 1,
            error: true,
            text: "первая · первая · вторая".into(),
        };
        assert_eq!(*starts(&[warning, far.clone(), far], 2), [start]);
    }

    fn diagnostics(params: serde_json::Value) -> Vec<Diagnostic> {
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
        assert!(found[0].error && found[2].error);
        assert_eq!(found[2].code, Some(NumberOrString::Number(7)));
        assert_eq!(found[1].message, "Method nope() not found");
        assert_eq!(
            found[1].start,
            Cursor {
                line: 51,
                column: 8
            }
        );
        // Конец "до конца файла" огромным числом не раздувает подчёркивания.
        let endless = json!({"uri": "file:///a.php", "diagnostics": [{"severity": 1,
            "message": "x", "range": {"start": {"line": 0, "character": u32::MAX},
            "end": {"line": u32::MAX, "character": 0}}}]});
        let found = problems(diagnostics(endless));
        assert_eq!((found[0].start.column, found[0].end.line), (FAR, FAR));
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
}
