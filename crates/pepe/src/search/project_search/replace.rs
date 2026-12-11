//! Замена по проекту: флажки файлов в списке, строка списка с заменой на месте найденного,
//! замена в фоне по всем файлам проекта с искомым - открытые вкладки правкой с отменой
//! (вкладка становится несохранённой), остальные файлы записью в их кодировке через
//! `files/disk/save.rs`; итог и ошибки записи - в строке статуса.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use pepe_core::{Cursor, Query, Snapshot};

use super::{BIG, Grep, Line};
use crate::text::Phrase;

/// Правки текста одной командой `Command::Replace`: места и тексты.
type TextEdits = Vec<(Cursor, Cursor, String)>;

/// Итог замены по проекту в фоне.
#[derive(Default)]
pub struct ReplaceResult {
    /// Правки открытых вкладок: файл, номер текста, в котором они найдены, и правки.
    pub(crate) tabs: Vec<(PathBuf, u64, TextEdits)>,
    /// Сколько замен в каждом записанном файле.
    pub(crate) written: Vec<usize>,
    /// Не записанные файлы: путь от корня и ошибка.
    pub(crate) failed: Vec<String>,
}

impl Grep {
    /// Найденная строка `line` в списке; при замене шаблоном `with` на месте найденного -
    /// замена: подсветка до неё остаётся, после - сдвигается, найденное отмечает замену.
    pub(super) fn hit_row<'a>(
        &self,
        line: &'a Line,
        with: Option<&str>,
    ) -> crate::paint::GrepRow<'a> {
        let (Some(with), Some(query)) = (with, &self.matcher) else {
            return crate::paint::GrepRow::Hit {
                line: line.line,
                text: Cow::Borrowed(&line.text),
                colors: Cow::Borrowed(&line.colors),
                found: line.found,
            };
        };
        let (start, end) = line.found;
        let swap = query.swap_at(&line.text, start, with);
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

        crate::paint::GrepRow::Hit {
            line: line.line,
            text: Cow::Owned(text),
            colors: Cow::Owned(colors),
            found: (start, start + swap.chars().count()),
        }
    }

    /// Отмечен ли файл `path` к замене.
    pub(super) fn checked(&self, path: &Path) -> bool {
        !self.skipped.contains(path)
    }
}

/// Заменяет искомое шаблоном `with` в файлах `files` проекта `root`, кроме `skipped`: правки
/// открытых (`open` - их тексты) возвращает, остальные файлы пишет в их кодировке
/// (`pepe_core::decode`, как при поиске). Большой или не похожий на текст файл не трогается,
/// файл, в кодировке которого нет знака замены, - в список ошибок.
pub(crate) fn replace_files(
    root: &Path,
    files: &[PathBuf],
    (query, with): (&Query, &str),
    (open, skipped): (&HashMap<PathBuf, Snapshot>, &HashSet<PathBuf>),
) -> ReplaceResult {
    let mut replaced = ReplaceResult::default();
    for file in files {
        let path = root.join(file);
        if skipped.contains(&path) {
            continue;
        }
        if let Some(snapshot) = open.get(&path) {
            let swaps = snapshot.swaps(query, with, || true).unwrap_or_default();
            if !swaps.is_empty() {
                replaced.tabs.push((path, snapshot.revision(), swaps));
            }
            continue;
        }
        let bytes = crate::infra::util::read_regular(&path, BIG).unwrap_or_default();
        if bytes.contains(&0) {
            continue;
        }
        let Some((text, encoding)) = pepe_core::decode(&bytes, None) else {
            continue;
        };
        if !query.may_be_in(&text) {
            continue;
        }
        let (text, count) = query.replace_text(&text, with);
        if count == 0 {
            continue;
        }
        if let Some(sign) = encoding.unencodable(std::iter::once(text.as_str())) {
            let name = file.display();
            replaced
                .failed
                .push(Phrase::Unencodable(&name, sign).to_string());
            continue;
        }
        let write =
            |writer: &mut dyn std::io::Write| encoding.write(std::iter::once(&*text), writer);
        match crate::files::disk::save::replace(&path, write) {
            Ok(()) => replaced.written.push(count),
            Err(error) => (replaced.failed).push(format!("{}: {error}", file.display())),
        }
    }

    replaced
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_core::Command;
    use pepe_core::{Buffer, Editor, Flags};
    use pepe_ui::syntax::Class;
    use std::fs;

    #[test]
    fn project_replace_edits_open_tabs_with_undo_and_writes_closed_files() {
        let root = crate::infra::util::TempDir::new("replace");
        fs::write(root.join("open.txt"), "id1 id2\n").unwrap();
        fs::write(root.join("closed.txt"), "x id3\r\nid4\n").unwrap();
        fs::write(root.join("skipped.txt"), "id5\n").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.files.open_project(root.to_path_buf());
        let open = root.join("open.txt");
        crate::app::tests::add_tab(&mut app, Editor::new(Buffer::open(&open).unwrap()));
        let flags = Flags {
            regex: true,
            ..Flags::default()
        };
        let query = Query::new(r"id(\d)", flags).unwrap();
        let snapshot = app.parts.texts[&app.parts.panes[0]].buffer().snapshot();
        let tabs = HashMap::from([(open.clone(), snapshot)]);
        let skipped = HashSet::from([root.join("skipped.txt")]);
        let files = ["open.txt", "closed.txt", "skipped.txt"].map(PathBuf::from);
        let replaced = replace_files(&root, &files, (&query, "n$1"), (&tabs, &skipped));
        app.replaced(replaced);

        assert_eq!(crate::app::tests::text(&app), "n1 n2\n");
        assert!(crate::app::tests::tab(&app, 0).is_dirty());
        let closed = fs::read_to_string(root.join("closed.txt")).unwrap();
        assert_eq!(closed, "x n3\r\nn4\n");
        assert_eq!(
            fs::read_to_string(root.join("skipped.txt")).unwrap(),
            "id5\n"
        );
        // Вкладка, открытая на диске, не записана: правка отменяется одной записью.
        assert_eq!(fs::read_to_string(&open).unwrap(), "id1 id2\n");
        assert!(crate::app::tests::tab_mut(&mut app, 0).apply(Command::Undo));
        assert_eq!(crate::app::tests::text(&app), "id1 id2\n");
    }

    #[test]
    fn closed_file_not_in_utf8_is_written_in_its_encoding_or_left_alone() {
        let root = crate::infra::util::TempDir::new("replace-cp1251");
        let cp1251 = pepe_core::Encoding::named("windows-1251").unwrap();
        let encoded = |text| crate::files::disk::encodings::tests::encoded(text, cp1251);
        let sample = crate::files::disk::encodings::tests::SAMPLE;
        fs::write(root.join("a.txt"), encoded(sample)).unwrap();
        let query = Query::new("булок", Flags::default()).unwrap();
        let files = [PathBuf::from("a.txt")];
        let none = (&HashMap::new(), &HashSet::new());
        let replaced = replace_files(&root, &files, (&query, "中"), none);
        assert_eq!((replaced.written.len(), replaced.failed.len()), (0, 1));
        assert_eq!(fs::read(root.join("a.txt")).unwrap(), encoded(sample));
        let replaced = replace_files(&root, &files, (&query, "пирожков"), none);
        assert_eq!(replaced.written, [1]);
        let swapped = sample.replace("булок", "пирожков");
        assert_eq!(fs::read(root.join("a.txt")).unwrap(), encoded(&swapped));
    }

    #[test]
    fn tab_changed_while_replacing_is_left_alone_and_reported() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "id\n");
        let query = Query::new("id", Flags::default()).unwrap();
        let path = app.parts.panes[0].to_owned();
        let tabs = HashMap::from([(path, crate::app::tests::tab(&app, 0).buffer().snapshot())]);
        let files = [PathBuf::from(
            crate::app::tests::tab(&app, 0).buffer().path(),
        )];
        let replaced = replace_files(
            Path::new("/"),
            &files,
            (&query, "x"),
            (&tabs, &HashSet::new()),
        );
        app.parts
            .texts
            .apply(app.parts.panes.get(0), Command::Type("!".into()));
        app.replaced(replaced);
        assert_eq!(crate::app::tests::text(&app), "!id\n");
    }

    #[test]
    fn listed_line_shows_the_swap_in_place_of_the_match() {
        let mut grep = Grep::default();
        let flags = Flags {
            regex: true,
            ..Flags::default()
        };
        grep.matcher = Some(Query::new(r"(\w+)\(", flags).unwrap().into());
        let line = Line {
            path: PathBuf::from("a"),
            name: "a".into(),
            line: 0,
            column: 0,
            text: "let x = run(1);".into(),
            found: (8, 12),
            colors: vec![(0, 3, Class(1)), (12, 13, Class(2))],
            spot: Default::default(),
        };
        let crate::paint::GrepRow::Hit {
            text,
            colors,
            found,
            ..
        } = grep.hit_row(&line, Some("go_$1("))
        else {
            panic!("строка найденного");
        };
        assert_eq!(text, "let x = go_run(1);");
        assert_eq!(found, (8, 15));
        assert_eq!(&*colors, [(0, 3, Class(1)), (15, 16, Class(2))]);
    }
}
