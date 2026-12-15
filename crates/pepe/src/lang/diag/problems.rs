//! Замечания языковых серверов и своих проверок: сведение по файлу, подчёркивание в тексте,
//! отметки у полосы прокрутки и подсказка под указателем.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Cursor, Snapshot};

use crate::lang::syntax::follow::moved;
use crate::paint::Start;
use pepe_lib::lang::diag::Problem;
use pepe_lib::lsp;

impl crate::lang::diag::Diag {
    /// Сводит замечания файлов `files` по копиям текстов; список файлов с замечаниями
    /// пересобирается один раз, если хоть один файл в него вошёл, вышел или сменил худший
    /// уровень.
    pub(super) fn remerge_many<'a>(&mut self, files: impl IntoIterator<Item = &'a Path>) {
        let mut changed = false;
        for file in files {
            changed |= self.merge(file);
        }
        if changed {
            self.problems.flagged = Arc::new(flagged(&self.problems.merged));
        }
    }

    /// Пересобирает замечания всех файлов.
    pub(super) fn remerge_all(&mut self) {
        let files: HashSet<PathBuf> = (self.problems.merged.keys())
            .chain(self.problems.served.values().flat_map(HashMap::keys))
            .chain(self.checks.checked.keys())
            .cloned()
            .collect();
        self.remerge_many(files.iter().map(PathBuf::as_path));
    }

    /// Текст `file` закрыт: замечания сервера о нём сняты, свои проверки остаются - они о
    /// файле на диске; подсказка замечания снята.
    pub(super) fn problems_closed(&mut self, file: &Path) {
        for served in self.problems.served.values_mut() {
            served.remove(file);
        }
        self.problems.tip = None;
    }

    /// Сводит замечания файла `file`: от языковых серверов и своих проверок. Места сервера
    /// хранятся в единицах UTF-16 и у открытого файла переводятся в символы по его копии;
    /// закрытому нужны только строки - для отметок в дереве. `true` - файл вошёл в список
    /// файлов с замечаниями, вышел или сменил худший уровень.
    fn merge(&mut self, file: &Path) -> bool {
        let snapshot = self.docs.get(file).map(|held| &held.doc.snapshot);
        let mut lines = HashMap::new();
        let served = (self.problems.served.values())
            .filter_map(|files| files.get(file))
            .flatten()
            .map(|problem| match snapshot {
                Some(snapshot) => Problem {
                    start: chars(snapshot, problem.start, &mut lines),
                    end: chars(snapshot, problem.end, &mut lines),
                    ..problem.clone()
                },
                None => problem.clone(),
            });
        let served: Vec<Problem> = served.collect();
        let own = self.checks.checked.get(file).into_iter().flatten().cloned();
        let all: Vec<Problem> = served.into_iter().chain(own).collect();
        let was = self.problems.merged.get(file).map(|list| has_error(list));
        let now = (!all.is_empty()).then(|| has_error(&all));
        if all.is_empty() {
            self.problems.merged.remove(file);
        } else {
            self.problems.merged.insert(file.to_owned(), all);
        }
        let lines = (snapshot.zip(self.problems.merged.get(file))).map(|(snapshot, problems)| {
            let last = snapshot.line_count().saturating_sub(1);

            (underlines(problems, last), starts(problems, last))
        });
        match lines {
            Some(lines) => self.problems.underlined.insert(file.to_owned(), lines),
            None => self.problems.underlined.remove(file),
        };

        was != now
    }

    /// Замечания файла `file` едут вслед за правками `moves` до нового ответа о нём; замечание,
    /// начало которого заменено, снимается.
    pub(super) fn follow_problems(&mut self, file: &Path, moves: &[pepe_core::Change]) {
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
        for problems in served.filter_map(|files| files.get_mut(file)) {
            shift(problems, |spot| spot.utf16);
        }
        if let Some(problems) = self.checks.checked.get_mut(file) {
            shift(problems, |spot| spot.chars);
        }
    }

    /// Замечания файла `file` от сервера с номером запуска `server` заменяют прежние
    /// замечания этого сервера.
    pub(super) fn diagnosed(&mut self, server: u64, file: &Path, problems: Vec<Problem>) {
        let served = self.problems.served.entry(server).or_default();
        if problems.is_empty() {
            served.remove(file);
        } else {
            served.insert(file.to_owned(), problems);
        }
        self.remerge_many([file]);
    }

    /// Начало первой ошибки (иначе - предупреждения) на строке `line` файла `file` с
    /// последней строкой `last`.
    pub(super) fn first_problem(&self, file: &Path, line: usize, last: usize) -> Option<Cursor> {
        (self.problems.merged.get(file).into_iter().flatten())
            .filter(|problem| problem.start.line.min(last) == line)
            .min_by_key(|problem| (!problem.error, problem.start.column))
            .map(|problem| problem.start)
    }

    /// Текст замечаний файла `file`, накрывающих место `cursor`, и есть ли среди них ошибка.
    pub(super) fn problems_at(&self, file: &Path, cursor: Cursor) -> Option<(String, bool)> {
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
    pub(super) fn point_problem(&mut self, tip: Option<(String, bool)>, at: (f64, f64)) -> bool {
        let same = tip.as_ref().map(|(text, _)| text.as_str())
            == self.problems.tip.as_ref().map(|tip| tip.text.as_str());
        if !same {
            self.problems.tip = tip.map(|(text, error)| Tip { at, text, error });
        }

        !same
    }

    /// Замечания серверов, накрывающие место `at` файла `file` (строка и позиция UTF-16), -
    /// контекст вопроса об исправлениях у места: исправления сервер привязывает только к
    /// замечаниям из этого контекста.
    pub(super) fn served_at(&self, file: &Path, at: Cursor) -> Vec<Problem> {
        (self.problems.served.values())
            .filter_map(|files| files.get(file))
            .flatten()
            .filter(|problem| problem.start <= at && at <= problem.end)
            .cloned()
            .collect()
    }
}

/// Место `at` (строка и позиция в единицах UTF-16) текста `snapshot` в символах; строки
/// текста `lines` читаются по разу.
pub(super) fn chars(snapshot: &Snapshot, at: Cursor, lines: &mut HashMap<usize, String>) -> Cursor {
    if at.line >= snapshot.line_count() {
        return at;
    }
    let line = lines
        .entry(at.line)
        .or_insert_with(|| snapshot.line(at.line));

    Cursor {
        line: at.line,
        column: lsp::column(line, at.column),
    }
}

/// Замечания языковых серверов и своих проверок: сведённые по файлам, подчёркивания, файлы
/// с ошибками и подсказка под указателем.
#[derive(Debug, Default)]
pub(crate) struct Problems {
    /// Ошибки и предупреждения по файлам для показа: от языковых серверов (`served`) и своих
    /// проверок вместе.
    pub(crate) merged: HashMap<PathBuf, Vec<Problem>>,
    /// Замечания от языковых серверов по номеру запуска сервера.
    pub(crate) served: HashMap<u64, HashMap<PathBuf, Vec<Problem>>>,
    /// Подчёркивания замечаний открытых текстов: считаются, когда замечания меняются, а не на
    /// каждом кадре.
    pub(crate) underlined: HashMap<PathBuf, (Underlines, ProblemLines)>,
    /// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка: для волны у
    /// вкладок и в дереве.
    pub(crate) flagged: Arc<Vec<(PathBuf, bool)>>,
    pub(crate) tip: Option<Tip>,
}

/// Текст замечаний под указателем.
#[derive(Clone, Debug)]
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
fn starts(problems: &[Problem], last: usize) -> ProblemLines {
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

/// Ячейка `at` под подчёркиванием места: то же правило, что в `underlines`.
fn covers(problem: &Problem, at: Cursor) -> bool {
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

/// Места ошибок `problems` файла для отрисовки: строка, начало и конец в символах и
/// ошибка ли это; по порядку строк. Сервер может указать конец "до конца файла" огромным
/// числом: строки берутся не дальше последней `last`.
fn underlines(problems: &[Problem], last: usize) -> Underlines {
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
fn has_error(problems: &[Problem]) -> bool {
    problems.iter().any(|problem| problem.error)
}

/// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка.
fn flagged(problems: &HashMap<PathBuf, Vec<Problem>>) -> Vec<(PathBuf, bool)> {
    let mut flagged: Vec<_> = (problems.iter())
        .map(|(file, list)| (file.clone(), has_error(list)))
        .collect();
    flagged.sort_unstable();

    flagged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Order, Part, Scene};
    use crate::lang::diag::{Diag, msg::DiagMsg};

    fn error(line: usize) -> Problem {
        Problem {
            start: Cursor { line, column: 0 },
            end: Cursor { line, column: 1 },
            error: true,
            message: String::new(),
            code: None,
        }
    }

    #[test]
    fn underlines_below_an_inserted_line_follow_their_text() {
        let source = "<?php\ninterface A\n{\n    function a();\n}\n";
        let scene = Scene::new()
            .project(&[("marks.php", source)])
            .open("marks.php");
        let mut h = scene.build(Order::Forward);
        let file = h.path("marks.php");
        let problems = vec![Problem::noted("x", 3, 4, "м")];
        let server = 1;
        h.send(
            Part::Servers,
            DiagMsg::Diagnosed {
                server,
                file: file.clone(),
                problems,
            },
        );
        h.key("Enter");

        let (underlines, starts) = &h.view::<Diag>().problems.underlined[&file];
        assert!(underlines.iter().all(|line| line.0 == 4) && underlines.len() == 1);
        assert!(starts.iter().all(|start| start.line == 4) && !starts.is_empty());
    }

    #[test]
    fn flagged_files_follow_merged_problems_by_the_worst_level() {
        let mut diag = Diag::default();
        let (a, b) = (PathBuf::from("/p/a.php"), PathBuf::from("/p/b.php"));
        let checked = &mut diag.checks.checked;
        checked.insert(b.clone(), vec![error(0)]);
        checked.insert(a.clone(), vec![error(0)]);
        diag.remerge_many([b.as_path(), a.as_path()]);
        assert_eq!(
            *diag.problems.flagged,
            vec![(a.clone(), true), (b.clone(), true)]
        );
        diag.checks.checked.remove(&a);
        diag.remerge_many([a.as_path()]);
        assert_eq!(*diag.problems.flagged, vec![(b.clone(), true)]);
        // Замечание своей проверки - предупреждение: файл с одним им отмечен жёлтым.
        let warning = Problem::noted("phpcs", 0, 0, "длинная строка");
        (diag.checks.checked).insert(a.clone(), vec![warning.clone()]);
        diag.remerge_many([a.as_path()]);
        assert_eq!(
            *diag.problems.flagged,
            vec![(a.clone(), false), (b.clone(), true)]
        );
        // Ошибка уходит, предупреждение остаётся: уровень файла падает.
        diag.checks.checked.insert(b.clone(), vec![warning]);
        diag.remerge_many([b.as_path()]);
        assert_eq!(*diag.problems.flagged, vec![(a, false), (b, false)]);
    }

    #[test]
    fn tip_covers_only_the_underlined_cells() {
        let at = |line, column| Cursor { line, column };
        let problem = |start, end| Problem {
            start,
            end,
            ..error(0)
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
            ..error(0)
        };
        let empty = Problem {
            start: at(5, 7),
            end: at(5, 7),
            error: false,
            ..error(0)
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
            end: at(1 << 24, 1 << 24),
            ..error(0)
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
}
