//! Поиск строк по проекту в фоне: свой проход по файлам из `git ls-files` (без git - по обходу
//! каталогов), текст файлов не в UTF-8 - в кодировке вкладки или найденной по байтам,
//! догадка об опечатке.

use std::{
    collections::{HashMap, HashSet},
    io::BufReader,
    path::{Path, PathBuf},
    process::{ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use pepe_core::{FileEncoding, Query};

use super::{CONTEXT_CHARS, FoundLine, LINES, MAX_SEARCHED_FILE_SIZE};
use crate::infra::process::LOCAL_TIMEOUT;
use crate::search::files::project_files;
use crate::vcs::git;

/// Кодировки открытых файлов не в UTF-8: их текст ищется в ней.
pub type Encodings = HashMap<PathBuf, FileEncoding>;

/// Строки проекта `root`, где есть искомое, и есть ли их больше показанных. Текст открытых
/// файлов не в UTF-8 читается в кодировке вкладки (`encodings`).
/// `stale` - поиск устарел: работа бросается.
pub fn search(
    root: &Path,
    query: &Query,
    encodings: &Encodings,
    stale: &(dyn Fn() -> bool + Sync),
) -> (Vec<FoundLine>, bool) {
    let (files, _) = project_files(root, stale);

    limit(search_files(
        root,
        &files,
        query,
        encodings,
        LINES + 1,
        stale,
    ))
}

/// Строки файлов `files` проекта `root`, где есть искомое: файлы делятся между потоками по
/// числу ядер, порядок файлов сохраняется. Поток бросает чтение, когда его кусок вместе с
/// предыдущими нашёл `wanted` строк: первые `wanted` строк по порядку файлов найдены целиком.
pub(super) fn search_files(
    root: &Path,
    files: &[PathBuf],
    query: &Query,
    encodings: &Encodings,
    wanted: usize,
    stale: &(dyn Fn() -> bool + Sync),
) -> Vec<FoundLine> {
    let threads = thread::available_parallelism().map_or(1, |count| count.get());
    let chunk = files.len().div_ceil(threads).max(1);
    let found: Vec<AtomicUsize> = (0..threads).map(|_| AtomicUsize::new(0)).collect();
    let found = &found;

    thread::scope(|scope| {
        let workers: Vec<_> = files
            .chunks(chunk)
            .enumerate()
            .map(|(place, part)| {
                let before = move || -> usize {
                    (found[..=place].iter())
                        .map(|count| count.load(Ordering::Relaxed))
                        .sum()
                };
                scope.spawn(move || {
                    part.iter()
                        .take_while(|_| !stale() && before() < wanted)
                        .flat_map(|file| {
                            let encoding = encodings.get(&root.join(file)).copied();
                            let lines = search_file(root, file, query, encoding);
                            found[place].fetch_add(lines.len(), Ordering::Relaxed);

                            lines
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();

        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    })
}

/// Имя из проекта, ближайшее к искомому `text` с опечаткой: из слов отслеживаемых файлов,
/// начинающихся с тех же двух букв, - отличающееся не больше чем на одну правку на четыре
/// символа. Искомое не одним словом подсказки не получает. Слова читаются потоком, не больше
/// `WORDS` разных; `stale` - поиск устарел: `git grep` убивается.
pub fn suggest_name(root: &Path, text: &str, stale: &(dyn Fn() -> bool + Sync)) -> Option<String> {
    let word = pepe_core::is_word;
    let length = text.chars().count();
    if length < 4 || !text.chars().all(word) {
        return None;
    }
    let head: String = text.chars().take(2).collect();
    let pattern = format!("\\b{head}[[:alnum:]_]*");
    let grep = ["grep", "-h", "-o", "-I", "-i", "-E", "-e", &pattern];
    let mut command = git::command(root, &grep, LOCAL_TIMEOUT).ok()?;
    let limit = (length / 4).max(1);
    let mut words = HashSet::new();
    read_while_fresh(&mut command, stale, |output| {
        for (word, _) in crate::infra::util::lines(BufReader::new(output), MAX_GREP_LINE) {
            if stale() || words.len() >= WORDS {
                break;
            }
            let Ok(word) = String::from_utf8(word) else {
                continue;
            };
            if word != text && word.chars().count().abs_diff(length) <= limit {
                words.insert(word);
            }
        }
    })?;
    let wanted = crate::search::fuzzy::lower(text);

    words
        .into_iter()
        .map(|word| {
            (
                crate::search::fuzzy::distance(&wanted, &crate::search::fuzzy::lower(&word)),
                word,
            )
        })
        .filter(|&(distance, _)| distance <= limit)
        // Из равных по расстоянию и длине - первое по алфавиту: подсказка не меняется от
        // поиска к поиску.
        .min_by(|a, b| (a.0, a.1.len(), &a.1).cmp(&(b.0, b.1.len(), &b.1)))
        .map(|(_, word)| word)
}

/// Сколько разных слов читается для подсказки об опечатке.
const WORDS: usize = 100_000;

/// Предел строки вывода `git grep`, байт: от длинной строки остаётся начало, найденное за ним
/// показывается с начала строки.
const MAX_GREP_LINE: u64 = 1 << 20;

fn limit(mut lines: Vec<FoundLine>) -> (Vec<FoundLine>, bool) {
    let more = lines.len() > LINES;
    lines.truncate(LINES);

    (lines, more)
}

/// Запускает `command` в своей группе процессов и отдаёт его stdout в `read`. Пока `read`
/// читает, раз в `CANCEL_CHECK_INTERVAL` проверяется `stale`: устаревший поиск убивает группу, даже если
/// программа ничего не печатает. По концу чтения группа завершается. `None` - не запустилась.
pub(super) fn read_while_fresh(
    command: &mut Command,
    stale: &(dyn Fn() -> bool + Sync),
    read: impl FnOnce(ChildStdout),
) -> Option<()> {
    let mut child = (crate::platform::own_group(command))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let group = child.id();
    if let Some(output) = child.stdout.take() {
        let (done, over) = mpsc::channel::<()>();
        thread::scope(|scope| {
            scope.spawn(move || {
                while over.recv_timeout(CANCEL_CHECK_INTERVAL) == Err(RecvTimeoutError::Timeout) {
                    if stale() {
                        let _ = crate::platform::kill_group(group).map(|mut killer| killer.wait());
                        break;
                    }
                }
            });
            read(output);
            drop(done);
        });
    }
    crate::infra::process::end(child);

    Some(())
}

/// Как часто чтение вывода `git grep` проверяет, не устарел ли поиск.
const CANCEL_CHECK_INTERVAL: Duration = Duration::from_millis(50);

/// Найденная строка: текст без отступа и место найденного в нём. От длинной строки остаётся
/// окно вокруг найденного: `CONTEXT_CHARS` символов с каждой стороны, обрезанный край - многоточием.
pub fn found(
    path: PathBuf,
    name: String,
    line: usize,
    source: &str,
    column: usize,
    length: usize,
) -> FoundLine {
    let indent = source
        .chars()
        .take_while(|sign| sign.is_whitespace())
        .count();
    let text = source.trim();
    let start = column.saturating_sub(indent);
    let from = start.saturating_sub(CONTEXT_CHARS);
    let to = start + length + CONTEXT_CHARS;
    let mut window: String = text.chars().skip(from).take(to - from).collect();
    let source_from = pepe_ui::util::byte(source, indent + from);
    let source_to = source_from + window.len();
    let at = usize::from(from > 0) * '…'.len_utf8();
    if text.chars().count() > to {
        window.push('…');
    }
    let (text, start) = match from {
        0 => (window, start),
        _ => (format!("…{window}"), start - from + 1),
    };

    FoundLine {
        path,
        name,
        line,
        column,
        text,
        found: (start, start + length),
        colors: Vec::new(),
        spot: crate::lang::syntax::snippets::SnippetRange {
            from: source_from,
            to: source_to,
            at,
        },
    }
}

/// Строки файла `file` проекта `root`, где есть искомое; текст - в кодировке `encoding`, если
/// байты в ней читаются (`pepe_core::decode`). Файл, который не читается, велик или не похож
/// на текст, пропускается.
pub fn search_file(
    root: &Path,
    file: &Path,
    query: &Query,
    encoding: Option<FileEncoding>,
) -> Vec<FoundLine> {
    let path = root.join(file);
    let Ok(bytes) = crate::infra::util::read_regular(&path, MAX_SEARCHED_FILE_SIZE) else {
        return Vec::new();
    };
    if bytes.contains(&0) {
        return Vec::new();
    }
    let Some((text, _)) = pepe_core::decode(&bytes, encoding) else {
        return Vec::new();
    };
    if !query.may_be_in(&text) {
        return Vec::new();
    }
    let text = text.replace("\r\n", "\n");
    let name = file.to_string_lossy().into_owned();
    let lines = text.split(['\n', '\r']).enumerate();

    lines
        .filter_map(|(line, source)| {
            let (start, end) = query.first(source)?;

            Some(found(
                path.clone(),
                name.clone(),
                line,
                source,
                start,
                end - start,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Instant;

    fn plain(text: &str) -> Query {
        Query::new(text, pepe_core::SearchFlags::default()).unwrap()
    }

    #[test]
    fn long_line_keeps_a_window_around_the_match() {
        let long = CONTEXT_CHARS + 1;
        let source = format!("  {}needle{}", "а".repeat(long), "б".repeat(long));
        let line = found(PathBuf::from("a"), "a".into(), 0, &source, 2 + long, 6);
        let shown: Vec<char> = line.text.chars().collect();
        let (start, end) = line.found;
        assert_eq!(shown[start..end].iter().collect::<String>(), "needle");
        assert_eq!(shown.len(), 1 + CONTEXT_CHARS + 6 + CONTEXT_CHARS + 1);
        assert_eq!((shown[0], shown[shown.len() - 1]), ('…', '…'));
        let short = found(PathBuf::from("a"), "a".into(), 0, "  x needle", 4, 6);
        assert_eq!((short.text.as_str(), short.found), ("x needle", (2, 8)));
    }

    #[test]
    fn stale_search_ends_a_silent_program() {
        let started = Instant::now();
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30"]);
        let mut read = Vec::new();
        assert!(
            read_while_fresh(&mut command, &|| true, |mut output| {
                let _ = std::io::Read::read_to_end(&mut output, &mut read);
            })
            .is_some()
        );
        assert!(read.is_empty());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn project_files_are_walked_and_searched() {
        let root = crate::infra::util::TempDir::new("grep");
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(
            root.join("src/a.rs"),
            "fn main() {}\r    let Needle = 1;\r\n",
        )
        .unwrap();
        fs::write(root.join("src/deep/b.rs"), "needle\n").unwrap();
        fs::write(root.join("src/bin.dat"), b"needle\0").unwrap();
        fs::write(root.join("target/c.rs"), "needle\n").unwrap();
        fs::write(root.join(".hidden/d.rs"), "needle\n").unwrap();
        let mut listed = Vec::new();
        crate::search::files::walk(&root, Path::new(""), &mut listed, &|| false);
        listed.sort();
        let query = plain("needle");
        let hits: Vec<_> = listed
            .iter()
            .flat_map(|file| search_file(&root, file, &query, None))
            .collect();

        let names = ["src/a.rs", "src/bin.dat", "src/deep/b.rs"];
        assert_eq!(listed, names.map(PathBuf::from));
        let found: Vec<_> = (hits.iter())
            .map(|hit| {
                (
                    hit.name.as_str(),
                    hit.line,
                    hit.column,
                    hit.text.as_str(),
                    hit.found,
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("src/a.rs", 1, 8, "let Needle = 1;", (4, 10)),
                ("src/deep/b.rs", 0, 0, "needle", (0, 6)),
            ]
        );
    }

    #[test]
    fn file_not_in_utf8_is_searched_in_its_encoding() {
        let root = crate::infra::util::TempDir::new("cp1251");
        let cp1251 = FileEncoding::named("windows-1251").unwrap();
        let sample = crate::files::disk::encodings::tests::SAMPLE;
        let bytes = crate::files::disk::encodings::tests::encoded(sample, cp1251);
        fs::write(root.join("a.txt"), bytes).unwrap();
        let (found, _) = search(&root, &plain("мягких"), &Encodings::new(), &|| false);

        let texts: Vec<_> = found.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, [sample]);
    }

    #[test]
    fn untracked_files_stop_being_read_once_enough_is_found() {
        let root = crate::infra::util::TempDir::new("look");
        let files: Vec<PathBuf> = (0..100)
            .map(|n| PathBuf::from(format!("{n}.txt")))
            .collect();
        for file in &files {
            fs::write(root.join(file), "needle\n").unwrap();
        }
        let none = Encodings::new();
        let found = search_files(&root, &files, &plain("needle"), &none, 5, &|| false);
        let threads = thread::available_parallelism().map_or(1, |count| count.get());
        assert!(
            found.len() >= 5 && found.len() <= 5 * threads,
            "{}",
            found.len()
        );
        // Первые найденные - первые файлы по порядку, без пропусков.
        let first: Vec<&Path> = found[..5].iter().map(|line| line.path.as_path()).collect();
        let files: Vec<PathBuf> = files[..5].iter().map(|file| root.join(file)).collect();
        assert_eq!(
            first,
            files.iter().map(PathBuf::as_path).collect::<Vec<_>>()
        );
    }
}
