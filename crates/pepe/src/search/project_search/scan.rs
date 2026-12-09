//! Поиск строк по проекту в фоне: `git grep` по отслеживаемым файлам, свой обход остальных
//! и файлов не в UTF-8 (в кодировке вкладки или найденной по байтам), раскраска найденного,
//! догадка о регистре и опечатке.

use std::{
    collections::{HashMap, HashSet},
    io::BufReader,
    path::{Path, PathBuf},
    process::{ChildStdout, Command as Process, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use pepe_core::{Encoding, Query};

use super::{AROUND, BIG, LINES, Line};
use crate::infra::process::LOCAL;

/// Раскрашивает найденные строки по языкам их файлов, если модуль языка включён (`enabled`):
/// каждая строка разбирается отдельно, без остального файла.
pub(super) fn tint(lines: &mut [Line], enabled: &[bool]) {
    for line in lines {
        line.colors = crate::lang::syntax::line_colors(&line.path, &line.text, enabled);
    }
}

/// Кодировки открытых файлов не в UTF-8: их текст ищется в ней.
pub(crate) type Encodings = HashMap<PathBuf, Encoding>;

/// Строки проекта `root`, где есть `text`, и есть ли их больше показанных. В репозитории git
/// отслеживаемые файлы просматривает `git grep` (параллельно и с учётом `.gitignore`),
/// неотслеживаемые - сам редактор; без git - обход каталогов. Открытые файлы не в UTF-8
/// (`encodings`) редактор просматривает сам: `git grep` ищет байты UTF-8.
/// `stale` - поиск устарел: работа бросается.
pub(super) fn search(
    root: &Path,
    text: &str,
    encodings: &Encodings,
    stale: &(dyn Fn() -> bool + Sync),
) -> (Vec<Line>, bool) {
    let query = Query::new(text);
    // `git grep` идёт, пока перечисляются неотслеживаемые файлы.
    let (lines, untracked) = thread::scope(|scope| {
        let grepping = scope.spawn(|| tracked(root, text, &query, encodings, stale));
        let listed = ["ls-files", "-o", "--exclude-standard", "-z"];
        let untracked = crate::vcs::git::output(root, &listed, LOCAL).ok();

        (grepping.join().unwrap_or_default(), untracked)
    });
    let Some(untracked) = untracked else {
        let mut files = Vec::new();
        crate::search::prompt::walk(root, Path::new(""), &mut files, stale);

        return limit(look_all(root, &files, &query, encodings, LINES + 1, stale));
    };
    let mut lines = lines;
    let seen: HashSet<PathBuf> = lines.iter().map(|line| line.path.clone()).collect();
    let open = (encodings.iter())
        .filter(|(path, _)| !seen.contains(*path))
        .filter_map(|(path, &encoding)| Some((path.strip_prefix(root).ok()?, encoding)));
    for (file, encoding) in open {
        lines.extend(look(root, file, &query, Some(encoding)));
    }
    if lines.len() > LINES {
        return limit(lines);
    }
    let files = untracked
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty());
    let files: Vec<PathBuf> = files
        .map(|file| PathBuf::from(crate::platform::os_str(file)))
        .collect();
    let wanted = LINES + 1 - lines.len();
    let files: Vec<PathBuf> = (files.into_iter())
        .filter(|file| !encodings.contains_key(&root.join(file)))
        .collect();
    lines.extend(look_all(root, &files, &query, encodings, wanted, stale));

    limit(lines)
}

/// Строки файлов `files` проекта `root`, где есть искомое: файлы делятся между потоками по
/// числу ядер, порядок файлов сохраняется. Поток бросает чтение, когда его кусок вместе с
/// предыдущими нашёл `wanted` строк: первые `wanted` строк по порядку файлов найдены целиком.
pub(super) fn look_all(
    root: &Path,
    files: &[PathBuf],
    query: &Query,
    encodings: &Encodings,
    wanted: usize,
    stale: &(dyn Fn() -> bool + Sync),
) -> Vec<Line> {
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
                            let lines = look(root, file, query, encoding);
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
/// знака. Искомое не одним словом подсказки не получает. Слова читаются потоком, не больше
/// `WORDS` разных; `stale` - поиск устарел: `git grep` убивается.
pub(super) fn guess(root: &Path, text: &str, stale: &(dyn Fn() -> bool + Sync)) -> Option<String> {
    let word = pepe_core::is_word;
    let length = text.chars().count();
    if length < 4 || !text.chars().all(word) {
        return None;
    }
    let head: String = text.chars().take(2).collect();
    let pattern = format!("\\b{head}[[:alnum:]_]*");
    let mut command = Process::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["grep", "-h", "-o", "-I", "-i", "-E", "-e", &pattern]);
    let limit = (length / 4).max(1);
    let mut words = HashSet::new();
    read_while_fresh(&mut command, stale, |output| {
        for (word, _) in crate::infra::util::lines(BufReader::new(output), ROW) {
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
const ROW: u64 = 1 << 20;

fn limit(mut lines: Vec<Line>) -> (Vec<Line>, bool) {
    let more = lines.len() > LINES;
    lines.truncate(LINES);

    (lines, more)
}

/// Строки отслеживаемых файлов от `git grep`, регистр - по правилу `query`. Чтение
/// останавливается на `LINES + 1` строке.
pub(super) fn tracked(
    root: &Path,
    text: &str,
    query: &Query,
    encodings: &Encodings,
    stale: &(dyn Fn() -> bool + Sync),
) -> Vec<Line> {
    let mut command = Process::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["grep", "-n", "-I", "--column", "-z", "-F", "--no-color"]);
    if !query.is_exact() {
        command.arg("-i");
    }
    command.arg("-e").arg(text);
    let mut lines = Vec::new();
    read_while_fresh(&mut command, stale, |output| {
        for (row, _) in crate::infra::util::lines(BufReader::new(output), ROW) {
            if stale() {
                break;
            }
            lines.extend(parse(root, &row, text.chars().count()));
            if lines.len() > LINES {
                break;
            }
        }
    });

    renumber(root, lines, query, encodings, stale)
}

/// Одиночный `\r` git переводом строки не считает, а редактор считает, а строки файла не
/// в UTF-8 git отдаёт байтами: строки таких файлов ищутся заново по тексту файла в его
/// кодировке, на месте строк git. Открытые файлы не в UTF-8 (`encodings`) ищет `search`.
fn renumber(
    root: &Path,
    lines: Vec<Line>,
    query: &Query,
    encodings: &Encodings,
    stale: &(dyn Fn() -> bool + Sync),
) -> Vec<Line> {
    let mut checked: Vec<(PathBuf, bool)> = Vec::new();
    let mut renumbered = Vec::with_capacity(lines.len());
    for line in lines {
        if stale() {
            break;
        }
        if encodings.contains_key(&line.path) {
            continue;
        }
        let known = checked.iter().find(|(path, _)| *path == line.path);
        if let Some((_, again)) = known {
            if !again {
                renumbered.push(line);
            }
            continue;
        }
        let again = crate::infra::util::read_regular(&line.path, BIG).is_ok_and(|bytes| {
            (bytes.windows(2)).any(|pair| pair[0] == b'\r' && pair[1] != b'\n')
                || std::str::from_utf8(&bytes).is_err()
        });
        checked.push((line.path.clone(), again));
        match again {
            true => renumbered.extend(look(root, Path::new(&line.name), query, None)),
            false => renumbered.push(line),
        }
    }

    renumbered
}

/// Запускает `command` в своей группе процессов и отдаёт его stdout в `read`. Пока `read`
/// читает, раз в `WATCH` проверяется `stale`: устаревший поиск убивает группу, даже если
/// программа ничего не печатает. По концу чтения группа завершается. `None` - не запустилась.
pub(super) fn read_while_fresh(
    command: &mut Process,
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
                while over.recv_timeout(WATCH) == Err(RecvTimeoutError::Timeout) {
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
const WATCH: Duration = Duration::from_millis(50);

/// Строка вывода `git grep -n --column -z`: путь, номер строки, столбец в байтах и текст через
/// нулевые байты; `length` - длина искомого в символах.
pub(super) fn parse(root: &Path, row: &[u8], length: usize) -> Option<Line> {
    let mut parts = row.splitn(4, |&byte| byte == 0);
    let path = parts.next()?;
    let name = String::from_utf8_lossy(path).into_owned();
    let number = |part: &[u8]| std::str::from_utf8(part).ok()?.parse::<usize>().ok();
    let line = number(parts.next()?)?.checked_sub(1)?;
    let byte = number(parts.next()?)?.checked_sub(1)?;
    let source = String::from_utf8_lossy(parts.next()?);
    let column = source.get(..byte).map_or(0, |head| head.chars().count());

    Some(found(
        root.join(crate::platform::os_str(path)),
        name,
        line,
        &source,
        column,
        length,
    ))
}

/// Найденная строка: текст без отступа и место найденного в нём. От длинной строки остаётся
/// окно вокруг найденного: `AROUND` знаков с каждой стороны, обрезанный край - многоточием.
pub(super) fn found(
    path: PathBuf,
    name: String,
    line: usize,
    source: &str,
    column: usize,
    length: usize,
) -> Line {
    let indent = source
        .chars()
        .take_while(|sign| sign.is_whitespace())
        .count();
    let text = source.trim();
    let start = column.saturating_sub(indent);
    let from = start.saturating_sub(AROUND);
    let to = start + length + AROUND;
    let mut window: String = text.chars().skip(from).take(to - from).collect();
    if text.chars().count() > to {
        window.push('…');
    }
    let (text, start) = match from {
        0 => (window, start),
        _ => (format!("…{window}"), start - from + 1),
    };

    Line {
        path,
        name,
        line,
        column,
        text,
        found: (start, start + length),
        colors: Vec::new(),
    }
}

/// Строки файла `file` проекта `root`, где есть искомое; текст - в кодировке `encoding`, если
/// байты в ней читаются (`pepe_core::decode`). Файл, который не читается, велик или не похож
/// на текст, пропускается.
pub(super) fn look(
    root: &Path,
    file: &Path,
    query: &Query,
    encoding: Option<Encoding>,
) -> Vec<Line> {
    let path = root.join(file);
    let Ok(bytes) = crate::infra::util::read_regular(&path, BIG) else {
        return Vec::new();
    };
    let decoded = pepe_core::decode(&bytes, encoding).filter(|_| !bytes.contains(&0));
    let Some((text, _)) = decoded else {
        return Vec::new();
    };
    let text = text.replace("\r\n", "\n");
    let name = file.to_string_lossy().into_owned();
    let lines = text.split(['\n', '\r']).enumerate();
    let mut signs = Vec::new();

    lines
        .filter_map(|(line, source)| {
            let (start, end) = query.first(source, &mut signs)?;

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

    #[test]
    fn long_line_keeps_a_window_around_the_match() {
        let source = format!("  {}needle{}", "а".repeat(500), "б".repeat(500));
        let line = found(PathBuf::from("a"), "a".into(), 0, &source, 502, 6);
        let shown: Vec<char> = line.text.chars().collect();
        let (start, end) = line.found;
        assert_eq!(shown[start..end].iter().collect::<String>(), "needle");
        assert_eq!(shown.len(), 1 + AROUND + 6 + AROUND + 1);
        assert_eq!((shown[0], shown[shown.len() - 1]), ('…', '…'));
        let short = found(PathBuf::from("a"), "a".into(), 0, "  x needle", 4, 6);
        assert_eq!((short.text.as_str(), short.found), ("x needle", (2, 8)));
    }

    #[test]
    fn line_longer_than_a_row_is_found_by_its_start() {
        let root = crate::infra::util::TempDir::new("grep-row");
        root.git(&["init", "-q"]);
        let long = format!("needle {}\nneedle\n", "x".repeat(ROW as usize * 2));
        std::fs::write(root.join("long.txt"), long).unwrap();
        root.git(&["add", "long.txt"]);
        let found = tracked(
            &root,
            "needle",
            &Query::new("needle"),
            &Encodings::default(),
            &|| false,
        );

        assert_eq!(found.len(), 2);
        assert!(found[0].text.chars().count() < ROW as usize / 1000);
        assert_eq!(found[1].line, 1);
    }

    #[test]
    fn stale_search_drops_its_work() {
        let root = crate::infra::util::TempDir::new("grep-stale");
        root.git(&["init", "-q"]);
        // "noddle" равен "needle" по расстоянию и длине: подсказка - первый по алфавиту.
        std::fs::write(root.join("tracked.txt"), "a needle here\nnoddle\n").unwrap();
        root.git(&["add", "tracked.txt"]);
        std::fs::write(root.join("new.txt"), "another needle\n").unwrap();
        let none = Encodings::new();
        let (fresh, _) = search(&root, "needle", &none, &|| false);
        assert_eq!(fresh.len(), 2);
        let (stale, _) = search(&root, "needle", &none, &|| true);
        assert!(stale.is_empty());
        assert_eq!(guess(&root, "neddle", &|| false), Some("needle".into()));
    }

    #[test]
    fn stale_search_ends_a_silent_program() {
        let started = Instant::now();
        let mut command = Process::new("sh");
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
    fn git_grep_row_gives_the_place_in_characters() {
        let row = "app/Валидация.php\x0051\x0015\x00    $код = MATCHES;".as_bytes();
        let line = parse(Path::new("/p"), row, 7).unwrap();
        assert_eq!(line.path, Path::new("/p/app/Валидация.php"));
        assert_eq!((line.line, line.column), (50, 11));
        assert_eq!(line.text, "$код = MATCHES;");
        assert_eq!(line.found, (7, 14));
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
        crate::search::prompt::walk(&root, Path::new(""), &mut listed, &|| false);
        listed.sort();
        let query = Query::new("needle");
        let hits: Vec<_> = listed
            .iter()
            .flat_map(|file| look(&root, file, &query, None))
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
    fn tracked_file_with_a_lone_carriage_return_gets_the_editor_line() {
        let root = crate::infra::util::TempDir::new("cr");
        fs::write(root.join("mac.txt"), "a\rneedle\n").unwrap();
        fs::write(root.join("unix.txt"), "a\nb\nneedle\n").unwrap();
        root.git(&["init", "-q"]);
        root.git(&["add", "mac.txt", "unix.txt"]);
        let query = Query::new("needle");
        let found = tracked(&root, "needle", &query, &Encodings::new(), &|| false);

        let places: Vec<_> = (found.iter())
            .map(|line| (line.name.as_str(), line.line))
            .collect();
        assert_eq!(places, [("mac.txt", 1), ("unix.txt", 2)]);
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
        let query = Query::new("needle");
        let found = look_all(&root, &files, &query, &Encodings::new(), 5, &|| false);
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
