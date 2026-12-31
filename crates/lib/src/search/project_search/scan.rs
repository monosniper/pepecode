//! Ищет строки по всему проекту в фоне. Файлы берутся из `git ls-files`, а без git - обходом
//! каталогов; в открытых файлах ищется текст вкладки, остальные читаются с диска в кодировке,
//! угаданной по байтам. Здесь же подсказка с похожим именем, если в искомом опечатка.

use std::{
    collections::{HashMap, HashSet},
    io::{self, BufReader},
    path::{Path, PathBuf},
    process::{ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use pepe_core::{Query, Snapshot};

use super::{CONTEXT_CHARS, FoundLine, MAX_LINES, MAX_SEARCHED_FILE_SIZE, MAX_SOURCE_LEN};
use crate::infra::process_log::ProcessLog;
use crate::search::{
    files::{ProjectFiles, project_files},
    scope::SearchScope,
};
use crate::vcs::{git, queries};

/// Тексты открытых файлов: в них бывают несохранённые правки.
pub type OpenTexts = HashMap<PathBuf, Snapshot>;

/// Найденное в проекте.
#[derive(Debug, Default, PartialEq)]
pub struct FoundLines {
    pub lines: Vec<FoundLine>,
    /// Строк больше, чем в `lines`.
    pub is_truncated: bool,
    /// Часть файлов не просмотрена: файл не прочитался, поток поиска запаниковал, git не перечислил
    /// файлы или без него их слишком много.
    pub is_incomplete: bool,
}

/// Строки файлов области `scope` проекта `root`, где есть искомое, не больше `MAX_LINES`. Работа
/// прекращается, как только `is_stale` скажет, что поиск устарел.
pub fn search(
    (root, scope): (&Path, &SearchScope),
    query: &Query,
    open_texts: &OpenTexts,
    is_stale: &(dyn Fn() -> bool + Sync),
) -> FoundLines {
    let files = project_files(root, scope, is_stale).unwrap_or_else(|error| {
        log!("файлы проекта: {error}");

        ProjectFiles {
            is_truncated: true,
            ..ProjectFiles::default()
        }
    });

    search_in(root, &files, query, open_texts, is_stale)
}

/// Строки файлов `files` проекта `root`, где есть искомое, не больше `MAX_LINES`.
fn search_in(
    root: &Path,
    files: &ProjectFiles,
    query: &Query,
    open_texts: &OpenTexts,
    is_stale: &(dyn Fn() -> bool + Sync),
) -> FoundLines {
    let search = |file: &Path| search_file(root, file, query, open_texts);
    let (mut lines, is_incomplete) = search_files(&files.paths, (MAX_LINES + 1, is_stale), search);
    let is_truncated = lines.len() > MAX_LINES;
    lines.truncate(MAX_LINES);

    FoundLines {
        lines,
        is_truncated,
        is_incomplete: is_incomplete || files.is_truncated,
    }
}

/// Строки файлов `files`, которые нашёл в них `search`, в порядке файлов, и признак, что просмотрены
/// не все: какой-то файл не прочитался (`search` вернул `None`) или один из потоков запаниковал.
/// Файлы делятся на куски между потоками по числу ядер. Поток перестаёт читать, когда в его куске и
/// всех предыдущих уже нашлось `max_lines` строк: первые `max_lines` по порядку файлов к этому
/// времени найдены.
pub(super) fn search_files(
    files: &[PathBuf],
    (max_lines, is_stale): (usize, &(dyn Fn() -> bool + Sync)),
    search: impl Fn(&Path) -> Option<Vec<FoundLine>> + Sync,
) -> (Vec<FoundLine>, bool) {
    let thread_count = thread::available_parallelism().map_or(1, |count| count.get());
    let chunk_size = files.len().div_ceil(thread_count).max(1);
    let line_counts: Vec<AtomicUsize> = (0..thread_count).map(|_| AtomicUsize::new(0)).collect();
    let (line_counts, search) = (&line_counts, &search);

    thread::scope(|scope| {
        let workers: Vec<_> = files
            .chunks(chunk_size)
            .enumerate()
            .map(|(chunk_index, chunk)| {
                let lines_so_far = move || -> usize {
                    (line_counts[..=chunk_index].iter())
                        .map(|count| count.load(Ordering::Relaxed))
                        .sum()
                };
                scope.spawn(move || {
                    let (mut chunk_lines, mut has_unread) = (Vec::new(), false);
                    let searched_files =
                        (chunk.iter()).take_while(|_| !is_stale() && lines_so_far() < max_lines);
                    for file in searched_files {
                        let lines = search(file);
                        has_unread |= lines.is_none();
                        let lines = lines.unwrap_or_default();
                        line_counts[chunk_index].fetch_add(lines.len(), Ordering::Relaxed);
                        chunk_lines.extend(lines);
                    }

                    (chunk_lines, has_unread)
                })
            })
            .collect();

        let (mut lines, mut is_incomplete) = (Vec::new(), false);
        for worker in workers {
            match worker.join() {
                Ok((found_lines, has_unread)) => {
                    lines.extend(found_lines);
                    is_incomplete |= has_unread;
                }
                Err(_) => is_incomplete = true,
            }
        }

        (lines, is_incomplete)
    })
}

/// Имя из области `scope` проекта `root`, похожее на искомое `text`, в котором, видимо, опечатка.
/// Перебираются слова отслеживаемых файлов, начинающиеся с тех же двух букв, не больше `MAX_WORDS` разных; подходит
/// ближайшее, если от искомого его отделяет не больше одной правки на четыре символа. Искомое из
/// нескольких слов подсказки не получает. Когда поиск устаревает (`is_stale`) или проходит
/// `SUGGESTION_TIMEOUT`, `git grep` убивается, а подсказки нет.
pub fn suggest_name(
    (root, scope): (&Path, &SearchScope),
    text: &str,
    is_stale: &(dyn Fn() -> bool + Sync),
) -> Option<String> {
    let is_word_char = pepe_core::is_word;
    let length = text.chars().count();
    if length < 4 || !text.chars().all(is_word_char) {
        return None;
    }
    let first_letters: String = text.chars().take(2).collect();
    let args = queries::words_args(&first_letters);
    let base = root.join(scope.base());
    let (mut command, limit) = git::command(&base, &args, SUGGESTION_TIMEOUT).ok()?;
    let started_at = Instant::now();
    let is_over = || is_stale() || started_at.elapsed() > limit;
    let max_distance = (length / 4).max(1);
    let mut words = HashSet::new();
    read_while_fresh(&mut command, &is_over, |output| {
        // Путь файла git печатает перед каждым словом, а слова одного файла идут подряд.
        let (mut last_file, mut is_in_scope) = (Vec::new(), false);
        // Начало пути, в котором есть перевод строки.
        let mut path_start = Vec::new();
        for (line, _) in crate::infra::util::lines(BufReader::new(output), MAX_GREP_LINE) {
            if is_over() || words.len() >= MAX_WORDS {
                break;
            }
            let Some(file_length) = line.iter().position(|&byte| byte == 0) else {
                path_start.extend(line);
                path_start.push(b'\n');
                continue;
            };
            let (path_end, word) = (&line[..file_length], &line[file_length + 1..]);
            let is_same_file = last_file.strip_prefix(&*path_start) == Some(path_end);
            if !is_same_file {
                last_file = [&path_start, path_end].concat();
                let path = crate::platform::os_str(&last_file).map(|file| scope.base().join(file));
                is_in_scope = path.is_some_and(|path| scope.contains(&path));
            }
            path_start.clear();
            let Some(word) = std::str::from_utf8(word).ok().filter(|_| is_in_scope) else {
                continue;
            };
            if word != text && word.chars().count().abs_diff(length) <= max_distance {
                words.insert(word.to_owned());
            }
        }
    })?;
    if is_over() {
        return None;
    }
    let lowercase_text = crate::search::fuzzy::lower(text);

    words
        .into_iter()
        .map(|word| {
            (
                crate::search::fuzzy::distance(
                    &lowercase_text,
                    &crate::search::fuzzy::lower(&word),
                ),
                word,
            )
        })
        .filter(|&(distance, _)| distance <= max_distance)
        // Из равных по расстоянию и длине - первое по алфавиту: подсказка не меняется от
        // поиска к поиску.
        .min_by(|a, b| (a.0, a.1.len(), &a.1).cmp(&(b.0, b.1.len(), &b.1)))
        .map(|(_, word)| word)
}

/// Сколько ждать подсказку об опечатке вместе с чтением настроек git.
const SUGGESTION_TIMEOUT: Duration = Duration::from_secs(2);

/// Сколько разных слов читается для подсказки об опечатке.
const MAX_WORDS: usize = 100_000;

/// Предел строки вывода `git grep`, байт: от длинной строки остаётся начало, найденное за ним
/// показывается с начала строки.
const MAX_GREP_LINE: u64 = 1 << 20;

/// Запускает `command` в своей группе процессов и отдаёт его stdout в `read`. Пока `read` читает,
/// раз в `CANCEL_CHECK_INTERVAL` проверяется `is_stale`: группа устаревшего поиска убивается, даже
/// если программа ничего не печатает. Когда чтение кончилось, группа завершается. `None` -
/// программа не запустилась.
pub(super) fn read_while_fresh(
    command: &mut Command,
    is_stale: &(dyn Fn() -> bool + Sync),
    read: impl FnOnce(ChildStdout),
) -> Option<()> {
    let process_log = ProcessLog::start(command);
    let mut child = (crate::platform::own_group(command))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let group = child.id();
    if let Some(output) = child.stdout.take() {
        let (finished_sender, finished) = mpsc::channel::<()>();
        thread::scope(|scope| {
            scope.spawn(move || {
                while finished.recv_timeout(CANCEL_CHECK_INTERVAL) == Err(RecvTimeoutError::Timeout)
                {
                    if is_stale() {
                        let _ = crate::platform::kill_group(group);
                        break;
                    }
                }
            });
            read(output);
            drop(finished_sender);
        });
    }
    crate::infra::process::end(child);
    process_log.into_iter().for_each(ProcessLog::stopped);

    Some(())
}

/// Как часто чтение вывода `git grep` проверяет, не устарел ли поиск.
const CANCEL_CHECK_INTERVAL: Duration = Duration::from_millis(50);

/// Найденная строка: текст `source` без отступа и место найденного в нём. От длинной строки
/// остаётся не больше `CONTEXT_CHARS` символов найденного и по столько же с каждой его стороны, а на
/// обрезанном краю ставится многоточие. Часть найденного, попавшая в отступ, не показывается.
pub fn found_line(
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
    let text = source.trim_start();
    let start = column.saturating_sub(indent);
    let shown_length = length
        .saturating_sub(indent.saturating_sub(column))
        .min(CONTEXT_CHARS);
    let window_start = start.saturating_sub(CONTEXT_CHARS);
    let window_end = start + shown_length + CONTEXT_CHARS;
    let mut window: String = text
        .chars()
        .skip(window_start)
        .take(window_end - window_start)
        .collect();
    let source_start = pepe_ui::util::byte(source, indent + window_start);
    let source_end = source_start + window.len();
    let snippet_start = usize::from(window_start > 0) * '…'.len_utf8();
    if text.chars().count() > window_end {
        window.push('…');
    }
    let (text, start) = match window_start {
        0 => (window, start),
        _ => (format!("…{window}"), start - window_start + 1),
    };

    FoundLine {
        path,
        name,
        line,
        column,
        length,
        is_source_known: text == source || source.len() <= MAX_SOURCE_LEN,
        source: (text != source && source.len() <= MAX_SOURCE_LEN).then(|| source.into()),
        text,
        match_range: (start, start + shown_length),
        colors: Vec::new(),
        spot: crate::lang::syntax::snippets::SnippetRange {
            start: source_start,
            end: source_end,
            snippet_start,
        },
    }
}

/// Текст файла `path` на диске; `Ok(None)` - искать в нём нечего: он пропал, велик или не похож на
/// текст. Ошибка - файл есть, но не прочитался.
fn text_on_disk(path: &Path) -> io::Result<Option<String>> {
    let bytes = match crate::infra::util::read_regular(path, MAX_SEARCHED_FILE_SIZE) {
        Ok(bytes) => bytes,
        Err(error) => {
            let is_gone = matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            );
            // О большом и необычном файле говорит сам редактор, а не система.
            let is_refused_by_system = error.raw_os_error().is_some() && !is_gone;

            return if is_refused_by_system {
                Err(error)
            } else {
                Ok(None)
            };
        }
    };
    if pepe_core::is_binary(&bytes) {
        return Ok(None);
    }

    Ok(pepe_core::decode(&bytes, None).map(|(text, _)| text))
}

/// Строки файла `file` проекта `root`, где есть искомое, не больше `MAX_LINES + 1`: по лишней видно,
/// что найденное обрезано. Если файл открыт, ищется в его тексте из `open_texts`, иначе - на диске.
/// `None` - файл не прочитался.
pub fn search_file(
    root: &Path,
    file: &Path,
    query: &Query,
    open_texts: &OpenTexts,
) -> Option<Vec<FoundLine>> {
    let path = root.join(file);
    let text = match open_texts.get(&path) {
        Some(text) => Some(text.text()),
        None => text_on_disk(&path)
            .inspect_err(|error| log!("поиск: {} не прочитан: {error}", path.display()))
            .ok()?,
    };
    let Some(text) = text.filter(|text| query.may_be_in(text)) else {
        return Some(Vec::new());
    };
    let text = text.replace("\r\n", "\n");
    let name = file.to_string_lossy().into_owned();
    let lines = text.split(['\n', '\r']).enumerate();
    let found_lines = lines
        .filter_map(|(line, source)| {
            let (start, end) = query.first(source)?;

            Some(found_line(
                path.clone(),
                name.clone(),
                line,
                source,
                start,
                end - start,
            ))
        })
        .take(MAX_LINES + 1)
        .collect();

    Some(found_lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::scope::{FileMask, ScopeDirectory};
    use std::fs;

    fn literal_query(text: &str) -> Query {
        Query::new(text, pepe_core::SearchFlags::default()).unwrap()
    }

    #[test]
    fn long_line_keeps_a_window_around_the_match() {
        let context = CONTEXT_CHARS + 1;
        let source = format!("  {}needle{}", "а".repeat(context), "б".repeat(context));
        let long_line = found_line(PathBuf::from("a"), "a".into(), 0, &source, 2 + context, 6);
        let shown_letters: Vec<char> = long_line.text.chars().collect();
        let (start, end) = long_line.match_range;
        assert_eq!(
            shown_letters[start..end].iter().collect::<String>(),
            "needle"
        );
        assert_eq!(
            shown_letters.len(),
            1 + CONTEXT_CHARS + 6 + CONTEXT_CHARS + 1
        );
        assert_eq!(
            (shown_letters[0], shown_letters[shown_letters.len() - 1]),
            ('…', '…')
        );
        let short_line = found_line(PathBuf::from("a"), "a".into(), 0, "  x needle", 4, 6);
        assert_eq!(
            (short_line.text.as_str(), short_line.match_range),
            ("x needle", (2, 8))
        );
        // Найденное начинается в отступе: видна только его часть после отступа.
        let shown_line = |column, length| {
            found_line(
                PathBuf::from("a"),
                "a".into(),
                0,
                "    foo bar",
                column,
                length,
            )
            .match_range
        };
        assert_eq!([shown_line(2, 5), shown_line(0, 2)], [(0, 3), (0, 0)]);
    }

    #[test]
    fn found_trailing_spaces_stay_in_the_text() {
        let line = found_line(PathBuf::from("a"), "a".into(), 0, "abc   ", 3, 3);
        assert_eq!((line.text.as_str(), line.match_range), ("abc   ", (3, 6)));
        assert!(line.match_range.1 <= line.text.chars().count());
    }

    #[test]
    fn long_match_is_cut_but_keeps_its_length() {
        let source = "a".repeat(3 * CONTEXT_CHARS);
        let line = found_line(PathBuf::from("a"), "a".into(), 0, &source, 0, source.len());
        assert_eq!(line.text.chars().count(), 2 * CONTEXT_CHARS + 1);
        assert!(line.text.ends_with('…'));
        assert_eq!(line.match_range, (0, CONTEXT_CHARS));
        assert_eq!(line.length, 3 * CONTEXT_CHARS);
    }

    #[test]
    fn stale_search_ends_a_silent_program() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30; echo дожила"]);
        let mut read = Vec::new();
        assert!(
            read_while_fresh(&mut command, &|| true, |mut output| {
                let _ = std::io::Read::read_to_end(&mut output, &mut read);
            })
            .is_some()
        );
        assert!(read.is_empty(), "программа не завершена");
    }

    #[test]
    fn stale_or_late_suggestion_does_not_come() {
        let name = "search::project_search::scan::tests::stale_or_late_suggestion_does_not_come";
        let programs = crate::infra::util::TempDir::new("suggest-programs");
        // Поиск находит слово сразу, но не кончается, пока на месте файл `slow`.
        let slow_mark = programs.join("slow");
        let script = format!(
            "case \"$*\" in *grep*) printf 'a.txt\\0needle\\n'; [ ! -e {0} ] || {{ sleep 60; touch {0}-ended; }};; esac",
            slow_mark.display()
        );
        crate::infra::util::write_program(&programs.join("git"), &script);
        fs::write(&slow_mark, "").unwrap();
        let prefix = format!("PATH={0}:$PATH SLOW={0}/slow", programs.display());
        if !crate::infra::util::is_rerun(&prefix, name) {
            return;
        }
        let slow_mark = PathBuf::from(std::env::var_os("SLOW").unwrap());
        let ended_mark = slow_mark.with_file_name("slow-ended");
        let scope = SearchScope::default();
        let suggest = |is_stale| suggest_name((&programs, &scope), "neddle", &move || is_stale);
        for (is_stale, time) in [(true, Duration::ZERO), (false, SUGGESTION_TIMEOUT)] {
            let started_at = Instant::now();
            assert_eq!(suggest(is_stale), None);
            assert!(started_at.elapsed() >= time);
            assert!(!ended_mark.exists(), "программа не завершена");
        }
        fs::remove_file(&slow_mark).unwrap();
        assert_eq!(suggest(false), Some("needle".into()));
    }

    /// Настройки `grep.*` репозитория не меняют вывода, из которого берутся слова.
    #[test]
    fn suggestion_does_not_depend_on_the_settings_of_grep() {
        let root = crate::infra::util::TempDir::new("suggest-settings");
        let git = |arguments: &[&str]| crate::vcs::test_repository::git(&root, arguments);
        git(&["init", "-q"]);
        for (key, value) in [
            ("grep.lineNumber", "true"),
            ("grep.column", "true"),
            ("color.grep", "always"),
            ("grep.fullName", "true"),
        ] {
            git(&["config", key, value]);
        }
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/a.txt"), "x needle\n").unwrap();
        git(&["add", "-A"]);
        let folder_scope = SearchScope {
            directory: Some(ScopeDirectory {
                path: "src".into(),
                is_nested: false,
            }),
            ..SearchScope::default()
        };
        for scope in [SearchScope::default(), folder_scope] {
            let suggested = suggest_name((&root, &scope), "neddle", &|| false);
            assert_eq!(suggested, Some("needle".into()), "{scope:?}");
        }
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
        let mut files = project_files(&root, &SearchScope::default(), &|| false)
            .unwrap()
            .paths;
        files.sort();
        let query = literal_query("needle");
        let found_lines: Vec<_> = files
            .iter()
            .flat_map(|file| search_file(&root, file, &query, &OpenTexts::new()).unwrap())
            .collect();

        let names = ["src/a.rs", "src/bin.dat", "src/deep/b.rs"];
        assert_eq!(files, names.map(PathBuf::from));
        let results: Vec<_> = (found_lines.iter())
            .map(|line| {
                (
                    line.name.as_str(),
                    line.line,
                    line.column,
                    line.text.as_str(),
                    line.match_range,
                )
            })
            .collect();
        assert_eq!(
            results,
            [
                ("src/a.rs", 1, 8, "let Needle = 1;", (4, 10)),
                ("src/deep/b.rs", 0, 0, "needle", (0, 6)),
            ]
        );
    }

    /// Список файлов обрезан: найденное есть, но просмотрено не всё.
    #[test]
    fn cut_list_of_files_makes_the_result_incomplete() {
        let root = crate::infra::util::TempDir::new("grep-cut");
        fs::write(root.join("a.txt"), "needle\n").unwrap();
        let search_result = |is_truncated| {
            let files = ProjectFiles {
                paths: vec!["a.txt".into()],
                is_truncated,
            };

            search_in(
                &root,
                &files,
                &literal_query("needle"),
                &OpenTexts::new(),
                &|| false,
            )
        };
        let result = search_result(true);
        assert_eq!((result.lines.len(), result.is_incomplete), (1, true));
        assert!(!search_result(false).is_incomplete);
    }

    #[test]
    fn file_not_in_utf8_is_searched_in_its_encoding() {
        let root = crate::infra::util::TempDir::new("cp1251");
        let cp1251 = pepe_core::FileEncoding::named("windows-1251").unwrap();
        let sample = crate::files::disk::encodings::tests::SAMPLE;
        let bytes = crate::files::disk::encodings::tests::encoded(sample, cp1251);
        fs::write(root.join("a.txt"), bytes).unwrap();
        let search_result = search(
            (&root, &SearchScope::default()),
            &literal_query("мягких"),
            &OpenTexts::new(),
            &|| false,
        );

        let texts: Vec<_> = search_result
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(texts, [sample]);
    }

    /// Файлы вне области не занимают места в пределе найденных строк.
    #[test]
    fn files_out_of_the_scope_do_not_spend_the_limit_of_lines() {
        let root = crate::infra::util::TempDir::new("scoped-search");
        fs::create_dir(root.join("app")).unwrap();
        fs::write(root.join("a.txt"), "needle\n".repeat(MAX_LINES + 1)).unwrap();
        fs::write(root.join("app/b.txt"), "needle\n").unwrap();
        fs::write(root.join("app/c.md"), "needle\n").unwrap();
        let scope = SearchScope {
            directory: Some(ScopeDirectory {
                path: "app".into(),
                is_nested: true,
            }),
            mask: FileMask::parse("*.txt").unwrap(),
            ..SearchScope::default()
        };
        let query = literal_query("needle");
        let result = search((&root, &scope), &query, &OpenTexts::new(), &|| false);
        let names: Vec<_> = result.lines.iter().map(|line| line.name.as_str()).collect();
        assert_eq!((names, result.is_truncated), (vec!["app/b.txt"], false));
        // Один файл отдаёт не больше строк, чем нужно, чтобы увидеть, что найденное обрезано.
        fs::write(root.join("a.txt"), "needle\n".repeat(MAX_LINES + 2)).unwrap();
        let lines = search_file(&root, Path::new("a.txt"), &query, &OpenTexts::new());
        assert_eq!(lines.unwrap().len(), MAX_LINES + 1);
        let everywhere = SearchScope::default();
        let result = search((&root, &everywhere), &query, &OpenTexts::new(), &|| false);
        assert_eq!((result.lines.len(), result.is_truncated), (MAX_LINES, true));
    }

    #[test]
    fn suggested_name_is_from_the_scope() {
        let root = crate::infra::util::TempDir::new("scoped-suggestion");
        fs::create_dir(root.join("app")).unwrap();
        fs::write(root.join("a.txt"), "needle\n").unwrap();
        fs::write(root.join("app/b.txt"), "neddles\n").unwrap();
        fs::create_dir(root.join("app\nx")).unwrap();
        fs::write(root.join("app\nx/c.txt"), "neddlee\n").unwrap();
        for arguments in [&["init", "-q"][..], &["add", "."]] {
            crate::vcs::test_repository::git(&root, arguments);
        }
        let suggest = |directory: Option<&str>, mask| {
            let scope = SearchScope {
                directory: directory.map(|path| ScopeDirectory {
                    path: path.into(),
                    is_nested: true,
                }),
                mask: FileMask::parse(mask).unwrap(),
                ..SearchScope::default()
            };

            suggest_name((&root, &scope), "needlee", &|| false)
        };
        assert_eq!(suggest(None, "").as_deref(), Some("needle"));
        assert_eq!(suggest(Some("app"), ""), None);
        assert_eq!(suggest(Some("app\nx"), "").as_deref(), Some("neddlee"));
        assert_eq!(suggest(None, "*.md"), None);
    }

    #[test]
    fn untracked_files_stop_being_read_once_enough_is_found() {
        let root = crate::infra::util::TempDir::new("look");
        // Файлов на поток вчетверо больше, чем нужно строк: лишнее чтение видно при любом их числе.
        let thread_count = thread::available_parallelism().map_or(1, |count| count.get());
        let files: Vec<PathBuf> = (0..20 * thread_count)
            .map(|index| PathBuf::from(format!("{index}.txt")))
            .collect();
        for file in &files {
            fs::write(root.join(file), "needle\n").unwrap();
        }
        let open_texts = OpenTexts::new();
        let query = literal_query("needle");
        let search = |file: &Path| search_file(&root, file, &query, &open_texts);
        let (found_lines, is_incomplete) = search_files(&files, (5, &|| false), search);
        assert!(!is_incomplete);
        assert!(
            found_lines.len() >= 5 && found_lines.len() <= 5 * thread_count,
            "{}",
            found_lines.len()
        );
        // Первые найденные - первые файлы по порядку, без пропусков.
        let first_paths: Vec<&Path> = found_lines[..5]
            .iter()
            .map(|line| line.path.as_path())
            .collect();
        let files: Vec<PathBuf> = files[..5].iter().map(|file| root.join(file)).collect();
        assert_eq!(
            first_paths,
            files.iter().map(PathBuf::as_path).collect::<Vec<_>>()
        );
    }

    /// Пропавший файл искать негде, а о том, который система не отдала, надо сказать.
    #[test]
    fn unread_file_makes_the_result_incomplete() {
        let root = crate::infra::util::TempDir::new("search-unread");
        fs::write(root.join("a.txt"), "needle\n").unwrap();
        let query = literal_query("needle");
        let result = |names: &[&str]| {
            let files = ProjectFiles {
                paths: names.iter().map(PathBuf::from).collect(),
                ..ProjectFiles::default()
            };
            let result = search_in(&root, &files, &query, &OpenTexts::new(), &|| false);

            (result.lines.len(), result.is_incomplete)
        };
        assert_eq!(result(&["a.txt", "gone.txt"]), (1, false));
        // Ссылку на саму себя система не открывает никому, даже суперпользователю.
        let endless_link = root.join("loop.txt");
        crate::platform::symlink(&endless_link, &endless_link).unwrap();
        assert_eq!(result(&["loop.txt", "a.txt"]), (1, true));
    }

    #[test]
    fn panic_of_a_thread_makes_the_result_incomplete() {
        let files = [PathBuf::from("a"), PathBuf::from("b")];
        let search = |file: &Path| {
            assert!(file != Path::new("b"), "поиск упал");

            Some(vec![found_line(file.to_owned(), "a".into(), 0, "x", 0, 1)])
        };
        let (lines, is_incomplete) = search_files(&files, (5, &|| false), search);
        assert!(is_incomplete);
        // Оба файла достаются одному потоку только на одном ядре: тогда потеряны обе строки.
        let is_alone = thread::available_parallelism().map_or(1, |count| count.get()) == 1;
        assert_eq!(lines.len(), usize::from(!is_alone));
        assert!(lines.iter().all(|line| line.path == Path::new("a")));
    }

    /// В UTF-16 половина байтов - нули, но с меткой порядка байтов это текст.
    #[test]
    fn utf16_file_is_searched_and_replaced() {
        let root = crate::infra::util::TempDir::new("search-utf16");
        let utf16 =
            |text: &str| -> Vec<u8> { (text.encode_utf16()).flat_map(u16::to_le_bytes).collect() };
        fs::write(root.join("a.txt"), utf16("\u{feff}один\nдва\n")).unwrap();
        std::fs::write(root.join("b.bin"), "\0два").unwrap();
        let query = literal_query("два");
        let lines = |name: &str| {
            let found = search_file(&root, Path::new(name), &query, &OpenTexts::default()).unwrap();

            found.iter().map(|line| line.line).collect::<Vec<_>>()
        };
        assert_eq!((lines("a.txt"), lines("b.bin")), (vec![1], vec![]));
        let path = root.join("a.txt");
        let prepared = super::super::replace::prepare_replacement(&path, (&query, "три"));
        assert_eq!(prepared.unwrap().unwrap().write(None).unwrap(), 1);
        assert_eq!(fs::read(&path).unwrap(), utf16("\u{feff}один\nтри\n"));
    }
}
