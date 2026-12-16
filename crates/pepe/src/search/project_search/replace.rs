//! Замена по проекту: замена в фоне по всем файлам проекта с искомым - открытые вкладки правкой с отменой
//! (вкладка становится несохранённой), остальные файлы записью в их кодировке через
//! `files/disk/save.rs`; итог и ошибки записи - в строке статуса.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use pepe_core::{Query, Snapshot};

use crate::search::msg::ReplaceResult;
use crate::text::Phrase;
use pepe_lib::search::project_search::swap::swapped;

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
        let (text, encoding, count) = match swapped(&path, (query, with)) {
            Ok(Some(swapped)) => swapped,
            Ok(None) => continue,
            Err(sign) => {
                let name = file.display();
                replaced
                    .failed
                    .push(Phrase::Unencodable(&name, sign).to_string());
                continue;
            }
        };
        let write =
            |writer: &mut dyn std::io::Write| encoding.write(std::iter::once(&*text), writer);
        match pepe_lib::files::disk::save::replace(&path, write) {
            Ok(()) => replaced.written.push(count),
            Err(error) => (replaced.failed).push(format!("{}: {error}", file.display())),
        }
    }

    replaced
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::msg::SearchMsg;
    use pepe_core::Command;
    use pepe_core::{Buffer, Editor, Flags};
    use std::fs;

    #[test]
    fn project_replace_edits_open_tabs_with_undo_and_writes_closed_files() {
        let root = crate::infra::util::TempDir::new("replace");
        fs::write(root.join("open.txt"), "id1 id2\n").unwrap();
        fs::write(root.join("closed.txt"), "x id3\r\nid4\n").unwrap();
        fs::write(root.join("skipped.txt"), "id5\n").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        crate::app::tests::open_project(&mut app, root.to_path_buf());
        let open = root.join("open.txt");
        crate::app::tests::add_tab(&mut app, Editor::new(Buffer::open(&open).unwrap()));
        crate::app::tests::opened(&mut app, 0);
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
        app.send(SearchMsg::Replaced(replaced));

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
        let encoded = |text| pepe_lib::files::disk::encodings::tests::encoded(text, cp1251);
        let sample = pepe_lib::files::disk::encodings::tests::SAMPLE;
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
        crate::app::tests::opened(&mut app, 0);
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
        app.send(SearchMsg::Replaced(replaced));
        assert_eq!(crate::app::tests::text(&app), "!id\n");
    }
}
