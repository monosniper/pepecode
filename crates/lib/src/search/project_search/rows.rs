//! Список окошка поиска по проекту: строки файлов и найденного, замена на месте найденного,
//! сводка.

use std::{borrow::Cow, path::Path};

use pepe_core::Query;
use pepe_ui::{
    draw::parts::GrepRow,
    text::{Phrase, UiText, t},
};

use super::FoundLine;

/// Строка списка окошка: файл (номер его первой найденной строки и сколько их) или
/// найденная строка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResultRow {
    File(usize, usize),
    Hit(usize),
}

/// Строки списка по найденным строкам в файлах `paths` (по порядку, строки одного файла
/// подряд): перед строками каждого файла - строка файла.
pub fn entries<'a>(paths: impl Iterator<Item = &'a Path>) -> Vec<ResultRow> {
    let mut entries = Vec::new();
    let mut last: Option<(&Path, usize)> = None;
    for (index, path) in paths.enumerate() {
        match last {
            Some((file, header)) if file == path => {
                if let ResultRow::File(_, count) = &mut entries[header] {
                    *count += 1;
                }
            }
            _ => {
                last = Some((path, entries.len()));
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

/// Строка `entry` списка найденного `lines`: файл с числом найденного (при замене `swap` - с
/// флажком) или найденная строка с подсветкой (при замене выражением - с заменой на месте
/// найденного).
pub fn row<'a>(
    lines: &'a [FoundLine],
    entry: ResultRow,
    swap: Option<(Option<&Query>, &str)>,
    checked: impl Fn(&Path) -> bool,
) -> GrepRow<'a> {
    match entry {
        ResultRow::File(first, count) => {
            let line = &lines[first];
            let name = &line.name;
            let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));

            GrepRow::File {
                path: &line.path,
                name: file,
                dir,
                count,
                checked: swap.map(|_| checked(&line.path)),
            }
        }
        ResultRow::Hit(index) => {
            let swap = swap.and_then(|(query, with)| Some((query?, with)));

            hit_row(&lines[index], swap)
        }
    }
}

/// Найденная строка `line` в списке; при замене выражения шаблоном на месте найденного -
/// замена: подсветка до неё остаётся, после - сдвигается, найденное отмечает замену.
fn hit_row<'a>(line: &'a FoundLine, swap: Option<(&Query, &str)>) -> GrepRow<'a> {
    let Some((query, with)) = swap else {
        return GrepRow::Hit {
            line: line.line,
            text: Cow::Borrowed(&line.text),
            colors: Cow::Borrowed(&line.colors),
            found: line.found,
        };
    };
    let (start, end) = line.found;
    let swap = query.replacement_at(&line.text, start, with);
    let byte = |index| pepe_ui::util::byte(&line.text, index);
    let (from, to) = (byte(start), byte(end));
    let text = format!("{}{swap}{}", &line.text[..from], &line.text[to..]);
    let shift = |at: u32| (at as usize + from + swap.len()).saturating_sub(to) as u32;
    let colors = (line.colors.iter())
        .filter_map(|&(left, right, class)| match () {
            _ if right as usize <= from => Some((left, right, class)),
            _ if left as usize >= to => Some((shift(left), shift(right), class)),
            _ => None,
        })
        .collect();

    GrepRow::Hit {
        line: line.line,
        text: Cow::Owned(text),
        colors: Cow::Owned(colors),
        found: (start, start + swap.chars().count()),
    }
}

/// Сводка в поле запроса; `busy` - поиск идёт, `typed` - набрано ли что-то, `more` - найдено
/// больше показанного.
pub fn status((busy, typed): (bool, bool), lines: &[FoundLine], more: bool) -> String {
    let files = entries(lines.iter().map(|line| line.path.as_path())).len() - lines.len();
    match (busy, lines.len()) {
        (true, _) => t(UiText::Searching).to_owned(),
        (_, 0) if !typed => String::new(),
        (_, 0) => t(UiText::NoMatches).to_owned(),
        (_, matches) => Phrase::MatchesInFiles {
            matches,
            more,
            files,
        }
        .to_string(),
    }
}

/// Надпись на месте пустого списка; `busy` - поиск идёт, `typed` - набрано ли что-то.
pub fn empty(busy: bool, typed: bool) -> &'static str {
    match (busy, typed) {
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
            text: "let x = run(1);".into(),
            found: (8, 12),
            colors: vec![(0, 3, HighlightKind(1)), (12, 13, HighlightKind(2))],
            spot: Default::default(),
        };
        let GrepRow::Hit {
            text,
            colors,
            found,
            ..
        } = hit_row(&line, Some((&query, "go_$1(")))
        else {
            panic!("строка найденного");
        };
        assert_eq!(text, "let x = go_run(1);");
        assert_eq!(found, (8, 15));
        assert_eq!(
            &*colors,
            [(0, 3, HighlightKind(1)), (15, 16, HighlightKind(2))]
        );
    }
}
