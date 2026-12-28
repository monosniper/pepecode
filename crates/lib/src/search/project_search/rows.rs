//! Строит список окошка поиска по проекту: строки файлов и найденного, показ замены на месте
//! найденного, сводку числа совпадений.

use std::{borrow::Cow, path::Path};

use pepe_core::Query;
use pepe_ui::{
    draw::parts::GrepRow,
    text::{Phrase, UiText, t},
};

use super::FoundLine;

/// Строка списка окошка: файл (номер его первой найденной строки и число найденных в нём) или
/// найденная строка (её номер).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResultRow {
    File(usize, usize),
    Hit(usize),
}

/// Строки списка окошка: перед найденными строками каждого файла встаёт строка самого файла.
/// `paths` - файлы найденных строк по порядку, строки одного файла идут подряд.
pub fn entries<'a>(paths: impl Iterator<Item = &'a Path>) -> Vec<ResultRow> {
    let mut entries = Vec::new();
    let mut last_file: Option<(&Path, usize)> = None;
    for (index, path) in paths.enumerate() {
        match last_file {
            Some((file, file_row)) if file == path => {
                if let ResultRow::File(_, count) = &mut entries[file_row] {
                    *count += 1;
                }
            }
            _ => {
                last_file = Some((path, entries.len()));
                entries.push(ResultRow::File(index, 1));
            }
        }
        entries.push(ResultRow::Hit(index));
    }

    entries
}

/// Номер строки списка с найденной строкой `index`.
pub fn entry_of(entries: &[ResultRow], index: usize) -> usize {
    (entries.iter())
        .position(|&entry| entry == ResultRow::Hit(index))
        .unwrap_or(0)
}

/// Строка `entry` списка найденного `lines` для рисования. Файл показывается с числом найденного, а
/// при замене `replacement` - ещё и с флажком; найденная строка - с подсветкой, а при замене по
/// выражению - с уже подставленной заменой.
pub fn row<'a>(
    lines: &'a [FoundLine],
    entry: ResultRow,
    replacement: Option<(Option<&Query>, &str)>,
    is_checked: impl Fn(&Path) -> bool,
) -> GrepRow<'a> {
    match entry {
        ResultRow::File(first, count) => {
            let line = &lines[first];
            let name = &line.name;
            let (directory, file) = name.rsplit_once('/').unwrap_or(("", name));

            GrepRow::File {
                path: &line.path,
                name: file,
                dir: directory,
                count,
                is_checked: replacement.map(|_| is_checked(&line.path)),
            }
        }
        ResultRow::Hit(index) => {
            let replacement = replacement.and_then(|(query, template)| Some((query?, template)));

            hit_row(&lines[index], replacement)
        }
    }
}

/// Найденная строка `line` в списке. При замене на месте найденного показывается подставленный
/// шаблон, и отмечен он же; если строка целиком не известна, показано найденное. Подсветка до него
/// остаётся на месте, после него - сдвигается.
fn hit_row<'a>(line: &'a FoundLine, query_and_template: Option<(&Query, &str)>) -> GrepRow<'a> {
    let Some((query, template)) = query_and_template.filter(|_| line.is_source_known) else {
        return GrepRow::Hit {
            line: line.line,
            text: Cow::Borrowed(&line.text),
            colors: Cow::Borrowed(&line.colors),
            match_range: line.match_range,
        };
    };
    let (start, end) = line.match_range;
    let replacement = match &line.source {
        Some(source) => query.replacement_at(source, line.column, template),
        None => query.replacement_at(&line.text, start, template),
    };
    let byte_offset = |index| pepe_ui::util::byte(&line.text, index);
    let (start_byte, end_byte) = (byte_offset(start), byte_offset(end));
    let text = format!(
        "{}{replacement}{}",
        &line.text[..start_byte],
        &line.text[end_byte..]
    );
    let shifted_byte = |byte: u32| {
        (byte as usize + start_byte + replacement.len()).saturating_sub(end_byte) as u32
    };
    let colors = (line.colors.iter())
        .filter_map(|&(span_start, span_end, class)| match () {
            _ if span_end as usize <= start_byte => Some((span_start, span_end, class)),
            _ if span_start as usize >= end_byte => {
                Some((shifted_byte(span_start), shifted_byte(span_end), class))
            }
            _ => None,
        })
        .collect();

    GrepRow::Hit {
        line: line.line,
        text: Cow::Owned(text),
        colors: Cow::Owned(colors),
        match_range: (start, start + replacement.chars().count()),
    }
}

/// Сводка в поле запроса; `has_more` - найдено больше, чем показано.
pub fn status(
    (is_searching, has_query): (bool, bool),
    lines: &[FoundLine],
    has_more: bool,
) -> String {
    let files = entries(lines.iter().map(|line| line.path.as_path())).len() - lines.len();
    match (is_searching, lines.len()) {
        (true, _) => t(UiText::Searching).to_owned(),
        (_, 0) if !has_query => String::new(),
        (_, 0) => t(UiText::NoMatches).to_owned(),
        (_, match_count) => Phrase::MatchesInFiles {
            matches: match_count,
            has_more,
            files,
        }
        .to_string(),
    }
}

/// Надпись на месте пустого списка.
pub fn empty(is_searching: bool, has_query: bool) -> &'static str {
    match (is_searching, has_query) {
        (true, _) => t(UiText::Searching),
        (_, false) => t(UiText::WhatToSearch),
        (_, true) => t(UiText::NothingFound),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pepe_core::SearchFlags;
    use pepe_ui::syntax::HighlightKind;

    use super::*;

    #[test]
    fn lines_of_one_file_go_under_its_row() {
        let paths = ["a", "a", "b", "a"].map(Path::new);
        assert_eq!(
            entries(paths.into_iter()),
            [
                ResultRow::File(0, 2),
                ResultRow::Hit(0),
                ResultRow::Hit(1),
                ResultRow::File(2, 1),
                ResultRow::Hit(2),
                ResultRow::File(3, 1),
                ResultRow::Hit(3),
            ]
        );
        assert_eq!(entry_of(&entries(paths.into_iter()), 2), 4);
    }

    #[test]
    fn listed_line_shows_the_swap_in_place_of_the_match() {
        let flags = SearchFlags {
            regex: true,
            ..SearchFlags::default()
        };
        let query = Query::new(r"(\w+)\(", flags).unwrap();
        let line = FoundLine {
            path: PathBuf::from("a"),
            name: "a".into(),
            line: 0,
            column: 0,
            length: 4,
            text: "let x = run(1);".into(),
            source: None,
            is_source_known: true,
            match_range: (8, 12),
            colors: vec![(0, 3, HighlightKind(1)), (12, 13, HighlightKind(2))],
            spot: Default::default(),
        };
        let GrepRow::Hit {
            text,
            colors,
            match_range,
            ..
        } = hit_row(&line, Some((&query, "go_$1(")))
        else {
            panic!("строка найденного");
        };
        assert_eq!(text, "let x = go_run(1);");
        assert_eq!(match_range, (8, 15));
        assert_eq!(
            &*colors,
            [(0, 3, HighlightKind(1)), (15, 16, HighlightKind(2))]
        );
    }

    /// Строка показана без отступа и обрезана, а замену определяет строка файла целиком.
    #[test]
    fn swap_is_the_one_that_will_be_written() {
        let flags = SearchFlags {
            regex: true,
            ..SearchFlags::default()
        };
        let query = Query::new(r"(^|\s)foo(x*)", flags).unwrap();
        let source = format!(" foo{}", "x".repeat(500));
        let (start, end) = query.first(&source).unwrap();
        let found = super::super::scan::found_line;
        let line = found("a".into(), "a".into(), 0, &source, start, end - start);
        let GrepRow::Hit { text, .. } = hit_row(&line, Some((&query, "[$1|$2]"))) else {
            panic!("строка найденного");
        };
        let (written, _) = query.replace_text(&source, "[$1|$2]");
        assert!(text.starts_with(&written), "{text}");
    }

    /// Длинная строка не хранится целиком, а замену определяет и её невидимая часть: вместо
    /// неверной замены показано найденное.
    #[test]
    fn swap_in_a_very_long_line_is_not_guessed() {
        let flags = SearchFlags {
            regex: true,
            ..SearchFlags::default()
        };
        let query = Query::new("foo(x*)", flags).unwrap();
        let source = format!("foo{}", "x".repeat(20_000));
        let (start, end) = query.first(&source).unwrap();
        let found = super::super::scan::found_line;
        let line = found("a".into(), "a".into(), 0, &source, start, end - start);
        let GrepRow::Hit { text, .. } = hit_row(&line, Some((&query, "[$1]"))) else {
            panic!("строка найденного");
        };
        assert_eq!(text, line.text);
    }
}
