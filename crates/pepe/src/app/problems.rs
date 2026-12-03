//! Ошибки и предупреждения языкового сервера: подчёркивание в тексте и подсказка под указателем.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;
use serde_json::Value;

use super::App;
use crate::lsp;

/// Ошибка или предупреждение сервера или своей проверки в файле.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    start: Cursor,
    end: Cursor,
    error: bool,
    message: String,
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
        }
    }
}

impl App {
    /// Ошибки файла `file` для показа: от языкового сервера и от своих проверок.
    pub(super) fn remerge(&mut self, file: &Path) {
        let served = self.checks.served.get(file).into_iter().flatten();
        let all: Vec<Problem> = served
            .chain(self.checks.checked.get(file).into_iter().flatten())
            .cloned()
            .collect();
        let was_broken = self
            .checks
            .problems
            .get(file)
            .is_some_and(|list| list.iter().any(|problem| problem.error));
        let broken = all.iter().any(|problem| problem.error);
        if all.is_empty() {
            self.checks.problems.remove(file);
            self.checks.underlined.remove(file);
        } else {
            self.checks.problems.insert(file.to_owned(), all);
            self.checks
                .underlined
                .insert(file.to_owned(), underlines(&self.checks.problems, file));
        }
        // Список файлов с ошибками меняется, только когда файл в него входит или выходит.
        if was_broken != broken {
            self.checks.broken = Arc::new(self::broken(&self.checks.problems));
        }
        self.redraw();
    }

    /// Пересобирает ошибки всех файлов: сервер остановился или сменился проект.
    pub(super) fn remerge_all(&mut self) {
        let files: Vec<PathBuf> = (self.checks.problems.keys())
            .chain(self.checks.served.keys())
            .chain(self.checks.checked.keys())
            .cloned()
            .collect();
        files.iter().for_each(|file| self.remerge(file));
    }

    /// Уведомление `textDocument/publishDiagnostics`: ошибки файла заменяют прежние.
    pub(super) fn diagnosed(&mut self, params: &Value) {
        let Some(file) = params
            .get("uri")
            .and_then(Value::as_str)
            .and_then(lsp::path)
        else {
            return;
        };
        let mut problems = problems(params);
        // Сервер может указать конец "до конца файла" огромным числом: диапазон обрезается
        // по тексту открытой вкладки, иначе подчёркивания перечисляли бы миллиарды строк.
        let last = self
            .tab_of(&file)
            .map(|index| self.tabs[index].buffer().line_count().saturating_sub(1));
        for problem in &mut problems {
            let last = last.unwrap_or(FAR);
            problem.start.line = problem.start.line.min(last);
            problem.end.line = problem.end.line.min(last).max(problem.start.line);
        }
        if problems.is_empty() {
            self.checks.served.remove(&file);
        } else {
            self.checks.served.insert(file.clone(), problems);
        }
        self.remerge(&file);
    }

    /// Нажатие у правого края на отметку строки с ошибкой: курсор встаёт к первой ошибке этой
    /// строки, строка - в середину экрана. `false` - отметки под указателем нет.
    pub(super) fn mark_click(&mut self) -> bool {
        let Some((file, start)) = self.mark_under() else {
            return false;
        };
        self.go(file, Some(start));

        true
    }

    /// Отметка ошибки у правого края под указателем: файл и начало ошибки.
    pub(super) fn mark_under(&self) -> Option<(PathBuf, Cursor)> {
        let (surface, editor) = (self.surface.as_ref()?, self.tabs.get(self.active)?);
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        if self.mouse.at.x < crate::paint::bar_left(area.width, scale) as f64 {
            return None;
        }
        let file = editor.buffer().path().to_owned();
        let reach = f64::from(3.0 * scale);
        let near = self.checks.problems.get(&file).and_then(|list| {
            let top = |problem: &Problem| {
                f64::from(crate::paint::mark_top(
                    problem.start.line,
                    area.height,
                    scale,
                    editor,
                ))
            };
            // Ошибки раньше предупреждений, затем ближняя к указателю.
            let hit = (list.iter())
                .map(|problem| (problem, (top(problem) - self.mouse.at.y).abs()))
                .filter(|&(_, distance)| distance <= reach);

            hit.min_by(|(a, near), (b, far)| (b.error.cmp(&a.error)).then(near.total_cmp(far)))
                .map(|(problem, _)| problem)
        });
        let start = near.map(|problem| problem.start)?;

        Some((file, start))
    }

    /// Указатель двинулся: над подчёркнутым местом всплывает текст ошибки.
    pub(super) fn point_problem(&mut self) {
        let over = self.pane_free();
        let tip = self
            .pointed(self.mouse.at.y)
            .filter(|_| over)
            .and_then(|cursor| {
                let editor = self.tabs.get(self.active)?;
                // За концом строки указатель не над текстом; у пустой строки - одна ячейка,
                // там рисуется волна замечания к ней.
                if cursor.column >= editor.buffer().line_len(cursor.line).max(1) {
                    return None;
                }
                let inside = |problem: &&Problem| {
                    let at = (cursor.line, cursor.column);
                    let end = (
                        problem.end.line,
                        problem
                            .end
                            .column
                            .max(problem.start.column.saturating_add(1)),
                    );

                    (problem.start.line, problem.start.column) <= at && at < end
                };
                let file = self.checks.problems.get(editor.buffer().path())?;
                let found: Vec<&Problem> = file.iter().filter(inside).collect();
                let text: Vec<&str> = found
                    .iter()
                    .map(|problem| problem.message.as_str())
                    .collect();
                // Цвет текста - как у подчёркивания: красный, если среди них есть ошибка.
                let error = found.iter().any(|problem| problem.error);

                (!found.is_empty()).then(|| (text.join(" · "), error))
            });
        if tip.as_ref().map(|(text, _)| text.as_str())
            != self.checks.tip.as_ref().map(|tip| tip.text.as_str())
        {
            let at = (self.mouse.at.x, self.mouse.at.y + 4.0);
            self.checks.tip = tip.map(|(text, error)| super::checks::Tip { at, text, error });
            self.redraw();
        }
    }
}

/// Места ошибок файла для отрисовки: строка, начало и конец в символах, ошибка ли это.
pub(super) type Underlines = Arc<Vec<(usize, usize, usize, bool)>>;

/// Места ошибок показанного файла для отрисовки: строка, начало и конец в символах и
/// ошибка ли это; по порядку строк.
pub(super) fn underlines(problems: &HashMap<PathBuf, Vec<Problem>>, file: &Path) -> Underlines {
    let mut lines = Vec::new();
    for problem in problems.get(file).map(Vec::as_slice).unwrap_or_default() {
        let (start, end) = (problem.start, problem.end);
        for line in start.line..=end.line {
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

/// Файлы, в которых есть ошибки (не только предупреждения), по порядку путей.
pub(super) fn broken(problems: &HashMap<PathBuf, Vec<Problem>>) -> Vec<PathBuf> {
    let broken = problems
        .iter()
        .filter(|(_, list)| list.iter().any(|problem| problem.error));
    let mut broken: Vec<PathBuf> = broken.map(|(file, _)| file.clone()).collect();
    broken.sort_unstable();

    broken
}

/// Предел строки и столбца из уведомления сервера: дальше - "до конца".
const FAR: usize = 1 << 24;

/// Ошибки и предупреждения из уведомления сервера; сведения и советы не показываются.
fn problems(params: &Value) -> Vec<Problem> {
    let list = params
        .get("diagnostics")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let point = |range: &Value, name: &str| {
        let point = range.get(name)?;
        let number = |key: &str| Some(point.get(key)?.as_u64()?.min(FAR as u64) as usize);

        Some(Cursor {
            line: number("line")?,
            column: number("character")?,
        })
    };
    let problem = |value: &Value| {
        // Важность: 1 - ошибка, 2 - предупреждение; без неё - ошибка.
        let severity = value.get("severity").and_then(Value::as_u64).unwrap_or(1);
        if severity > 2 {
            return None;
        }
        let range = value.get("range")?;
        let message = value.get("message")?.as_str()?;

        Some(Problem {
            start: point(range, "start")?,
            end: point(range, "end")?,
            error: severity == 1,
            message: message.lines().next().unwrap_or_default().to_owned(),
        })
    };

    list.iter().filter_map(problem).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn problem_over_several_lines_is_underlined_on_each() {
        let at = |line, column| Cursor { line, column };
        let problem = Problem {
            start: at(1, 4),
            end: at(3, 2),
            error: true,
            message: String::new(),
        };
        let empty = Problem {
            start: at(5, 7),
            end: at(5, 7),
            error: false,
            message: String::new(),
        };
        let file = PathBuf::from("a.php");
        let problems = HashMap::from([(file.clone(), vec![empty, problem])]);
        assert_eq!(
            *underlines(&problems, &file),
            [
                (1, 4, usize::MAX, true),
                (2, 0, usize::MAX, true),
                (3, 0, 2, true),
                (5, 7, 8, false)
            ]
        );
    }

    #[test]
    fn errors_and_warnings_are_kept_hints_dropped() {
        let range = |line| json!({"start": {"line": line, "character": 8}, "end": {"line": line, "character": 13}});
        let params = json!({"uri": "file:///a.php", "diagnostics": [
            {"range": range(49), "severity": 4, "message": "Unused variable $x"},
            {"range": range(50), "severity": 1, "message": "Unexpected token ';'"},
            {"range": range(51), "severity": 2, "message": "Method nope() not found\nmore"},
        ]});
        let found = problems(&params);
        assert_eq!(found.len(), 2);
        assert!(found[0].error);
        assert_eq!(found[1].message, "Method nope() not found");
        assert_eq!(
            found[1].start,
            Cursor {
                line: 51,
                column: 8
            }
        );
        // Конец "до конца файла" огромным числом не раздувает подчёркивания.
        let endless = json!({"diagnostics": [{"severity": 1, "message": "x", "range": {
            "start": {"line": 0, "character": u64::MAX},
            "end": {"line": u32::MAX, "character": 0}}}]});
        let found = problems(&endless);
        assert_eq!((found[0].start.column, found[0].end.line), (FAR, FAR));
    }
}
