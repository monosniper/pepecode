//! Свои проверки кода из настроек: команды, которые выводят замечания строками `файл:строка:
//! сообщение`. Модуль запускает их по файлам задания и разбирает вывод. Файл с несохранёнными
//! правками проверяется по копии, которая создаётся рядом с ним.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use pepe_core::{FileEncoding, Snapshot};

use super::{COPY_PREFIX, CheckProblem, CheckResults, CheckRun, Problem};
use crate::{
    config::settings::Check,
    files::disk::save::MAX_NAME_LEN,
    infra::{
        failure::Failure,
        process::{self, LOCAL_TIMEOUT, ProcessOutput, Watch},
        util::create_private,
    },
    platform::shell,
    text::{Phrase, UiText, Wording, shown},
    vcs::{
        git,
        path::RepoPath,
        queries::{self, ListedFiles},
    },
};

/// Срок одной команды проверки.
const CHECK_TIMEOUT: Duration = Duration::from_secs(120);

/// Сколько ждать после правки, прежде чем проверить файл.
pub const EDIT_PAUSE: Duration = Duration::from_millis(800);

/// Сколько файлов передаётся одному запуску команды.
const BATCH: usize = 100;

/// Файл, который нужно проверить, и его текст, если в редакторе есть несохранённые правки.
#[derive(Debug)]
pub struct CheckTarget {
    pub path: PathBuf,
    pub text: Option<Snapshot>,
}

/// Задание потоку проверок.
#[derive(Debug)]
pub struct CheckJob {
    pub root: PathBuf,
    pub checks: Vec<Check>,
    pub targets: Vec<CheckTarget>,
    /// Проверяется вся область: замечания с файлов, выпавших из неё, снимаются.
    pub covers_all: bool,
    pub lines_only: bool,
    /// Номер задания. По нему устаревший итог не затирает свежий; он же входит в имена копий и
    /// временных файлов.
    pub generation: u64,
}

/// Проверяет файлы задания, а если оно охватывает всю область - и остальные файлы области. Когда
/// итог больше не нужен, идущая проверка останавливается, а новые не начинаются.
pub fn inspect_job(job: CheckJob, is_needed: &dyn Fn() -> bool) -> CheckResults {
    let CheckJob {
        root,
        checks,
        mut targets,
        covers_all,
        lines_only,
        generation,
    } = job;
    let mut is_scope_known = false;
    if covers_all && let Some(scope_paths) = files_to_check(&root, !lines_only) {
        is_scope_known = true;
        let target_paths: HashSet<PathBuf> =
            targets.iter().map(|target| target.path.clone()).collect();
        let scope_paths = (scope_paths.into_iter()).filter(|path| !target_paths.contains(path));
        targets.extend(scope_paths.map(|path| CheckTarget { path, text: None }));
    }

    CheckResults {
        is_full_scope: is_scope_known,
        ..inspect(&root, &checks, targets, (lines_only, generation), is_needed)
    }
}

/// Сливает задания из очереди в два: проверку области и проверку отдельных файлов. Из проверок
/// области берётся последняя: в ней все несохранённые тексты, а текст из прежней мог быть уже
/// записан. Отдельные файлы объединяются по пути, и текст берётся из более нового задания;
/// остальное берётся из последнего.
pub fn coalesce(jobs: impl Iterator<Item = CheckJob>) -> (Option<CheckJob>, Option<CheckJob>) {
    let (mut scope_job, mut files_job): (Option<CheckJob>, Option<CheckJob>) = (None, None);
    for job in jobs {
        if job.covers_all {
            scope_job = Some(job);
            continue;
        }
        let Some(queued_target) = files_job.take() else {
            files_job = Some(job);
            continue;
        };
        let mut merged_targets: HashMap<PathBuf, CheckTarget> = (queued_target.targets.into_iter())
            .map(|target| (target.path.clone(), target))
            .collect();
        let CheckJob {
            root,
            checks,
            targets,
            covers_all,
            lines_only,
            generation,
        } = job;
        merged_targets.extend((targets.into_iter()).map(|target| (target.path.clone(), target)));
        files_job = Some(CheckJob {
            root,
            checks,
            targets: merged_targets.into_values().collect(),
            covers_all,
            lines_only,
            generation,
        });
    }

    (scope_job, files_job)
}

/// Проверяет ли `check` файл `path`: она включена, а расширение файла есть в её списке.
pub fn applies_to(check: &Check, path: &Path) -> bool {
    let name = crate::platform::bytes(path.file_name().unwrap_or_default());
    // Расширение бывает и составным: `blade.php`.
    let has_extension = |extension: &String| {
        let stem = name.strip_suffix(extension.as_bytes());
        let stem = stem.and_then(|name| name.strip_suffix(b"."));

        stem.is_some_and(|stem| !stem.is_empty())
    };

    check.enabled && (check.extensions.is_empty() || check.extensions.iter().any(has_extension))
}

/// Есть ли в репозитории `root` хоть один коммит. Если git не ответил, считается, что есть.
fn has_commits(root: &Path) -> bool {
    let head = git::answer(root, &queries::commit("HEAD"), LOCAL_TIMEOUT);

    head.map_or_else(
        |error| !git::is_silent_refusal("rev-parse", &error),
        |_| true,
    )
}

/// Файлы области проверки, каждый один раз: изменённые и новые в git, а с `whole_project` - все
/// отслеживаемые и новые. В каталоге без git список пуст, и проверяются только вкладки с правками.
/// `None` - git не ответил, и область неизвестна.
fn files_to_check(root: &Path, whole_project: bool) -> Option<Vec<PathBuf>> {
    if !root
        .ancestors()
        .any(|directory| directory.join(".git").exists())
    {
        return Some(Vec::new());
    }
    let list = |listed| {
        git::answer(root, &queries::files(listed, root), LOCAL_TIMEOUT)
            .inspect_err(|error| log!("область проверки неизвестна: {error}"))
            .ok()
    };
    // До первого коммита сравнивать не с чем, и новыми считаются все файлы.
    let listed_paths = match whole_project || !has_commits(root) {
        // Иначе файл с конфликтом назван по разу на каждую свою версию.
        true => list(ListedFiles::OwnOnce)?,
        false => [list(ListedFiles::Changed)?, list(ListedFiles::New)?].concat(),
    };
    let paths = (listed_paths.into_iter())
        .filter(|path| path.is_file())
        // Копия текста, попавшая в список во время проверки, не файл проекта.
        .filter(|path| {
            !(path.file_name()).is_some_and(|name| name.to_string_lossy().starts_with(COPY_PREFIX))
        });

    Some(paths.collect())
}

/// Прогоняет проверки по файлам `targets`, к которым подходит хотя бы одна из них; файл с
/// несохранёнными правками проверяется по копии рядом. Текст файла читается, только когда к нему
/// есть замечание. С `lines_only` остаются замечания лишь к строкам, изменённым от `HEAD` (новый
/// файл изменён весь); `generation` входит в имена копий и временных файлов.
fn inspect(
    root: &Path,
    checks: &[Check],
    targets: Vec<CheckTarget>,
    (lines_only, generation): (bool, u64),
    is_needed: &dyn Fn() -> bool,
) -> CheckResults {
    let has_check = |path: &Path| checks.iter().any(|check| applies_to(check, path));
    let mut copies = Copies::default();
    // Кодировка известна у открытых текстов, у прочитанных с диска она определяется по байтам.
    let mut texts: HashMap<PathBuf, (String, Option<FileEncoding>)> = HashMap::new();
    let mut files = Vec::new();
    // Тексты, копию которых не удалось записать: их файлы не проверены.
    let mut not_copied: Vec<(PathBuf, Failure)> = Vec::new();
    // Другое окно может проверять тот же проект под такими же номерами заданий.
    let process_id = std::process::id();
    let copy_directories: HashSet<&Path> = (targets.iter())
        .filter(|target| target.text.is_some())
        .filter_map(|target| target.path.parent())
        .collect();
    (copy_directories.into_iter()).for_each(remove_abandoned_copies);
    for (index, target) in targets.into_iter().enumerate() {
        // Файл, удалённый с диска после события, не проверяется.
        if !has_check(&target.path) || target.text.is_none() && !target.path.is_file() {
            continue;
        }
        let checked_path = match &target.text {
            // Копия лежит рядом с файлом, и её имя кончается его именем: проверки ищут окружение
            // файла (`vendor`, git) вверх по каталогам и смотрят на имя.
            Some(snapshot) => {
                let text = snapshot.text();
                let name = target
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                let prefix = format!("{COPY_PREFIX}{process_id}-{generation}-{index}-");
                // От имени, которое с приставкой не поместилось бы, остаётся конец с расширением.
                let max_len = MAX_NAME_LEN - prefix.len();
                let start = name.ceil_char_boundary(name.len().saturating_sub(max_len));
                let copy = target
                    .path
                    .with_file_name(format!("{prefix}{}", &name[start..]));
                if let Err(error) = write_copy(&copy, &target.path, snapshot) {
                    let failure = Failure::from(error).of(Phrase::CheckCopyFailed(shown(name)));
                    log!("{}: {}", copy.display(), failure.full_text());
                    not_copied.push((target.path, failure));
                    continue;
                }
                copies.0.insert(copy.clone(), target.path.clone());
                texts.insert(target.path.clone(), (text, Some(snapshot.encoding())));
                copy
            }
            None => target.path.clone(),
        };
        files.push((checked_path, target.path));
    }
    let checked_files: HashSet<PathBuf> =
        files.iter().map(|(_, original)| original.clone()).collect();
    let mut problems: HashMap<PathBuf, Vec<CheckProblem>> = HashMap::new();
    let mut runs = Vec::new();
    let mut lines_by_file: HashMap<PathBuf, Option<HashSet<usize>>> = HashMap::new();
    // Отступ каждой строки файла в символах; считается один раз на файл, а не на каждое замечание.
    let mut indents_by_file: HashMap<PathBuf, Vec<usize>> = HashMap::new();
    for check in checks.iter().filter(|check| check.enabled) {
        let check_files: Vec<&(PathBuf, PathBuf)> = files
            .iter()
            .filter(|(_, original)| applies_to(check, original))
            .collect();
        let mut run = CheckRun {
            check: check.name.clone(),
            failure: None,
            unchecked: HashSet::new(),
        };
        for (path, reason) in not_copied
            .iter()
            .filter(|(path, _)| applies_to(check, path))
        {
            run.failure.get_or_insert_with(|| reason.clone());
            run.unchecked.insert(path.clone());
        }
        for batch in check_files.chunks(BATCH) {
            let paths: Vec<&Path> = batch
                .iter()
                .map(|(checked_path, _)| checked_path.as_path())
                .collect();
            let remarks = match run_check(root, check, &paths, is_needed) {
                Ok(remarks) => remarks,
                Err(reason) => {
                    log!("проверка {}: {}", check.name, reason.full_text());
                    run.failure.get_or_insert(reason);
                    let originals = batch.iter().map(|(_, original)| original.clone());
                    run.unchecked.extend(originals);
                    continue;
                }
            };
            for (file, line, message) in remarks {
                let file = copies.0.get(&file).cloned().unwrap_or(file);
                if !checked_files.contains(&file) {
                    continue;
                }
                let (text, encoding) = texts.entry(file.clone()).or_insert_with(|| {
                    let text = crate::infra::util::read_text(&file).unwrap_or_default();

                    (text, None)
                });
                if lines_only {
                    let tag = format!("{generation}-{}", lines_by_file.len());
                    let lines = lines_by_file
                        .entry(file.clone())
                        .or_insert_with(|| changed_lines(root, &file, (text, *encoding), &tag));
                    if lines.as_ref().is_some_and(|lines| !lines.contains(&line)) {
                        continue;
                    }
                }
                let indents = indents_by_file.entry(file.clone()).or_insert_with(|| {
                    let indent = |source: &str| {
                        (source.chars())
                            .take_while(|char| char.is_whitespace())
                            .count()
                    };
                    (crate::lang::syntax::lines(text.as_bytes()))
                        .map(|range| indent(&text[range]))
                        .collect()
                });
                let column = indents.get(line).copied().unwrap_or(0);
                let problem = Problem::from_check(&check.name, line, column, &message);
                problems.entry(file).or_default().push(CheckProblem {
                    check: check.name.clone(),
                    problem,
                });
            }
        }
        if !check_files.is_empty() || !run.unchecked.is_empty() {
            runs.push(run);
        }
    }
    CheckResults {
        problems_by_file: problems.into_iter().collect(),
        checked_files,
        runs,
        is_full_scope: false,
        generation,
    }
}

/// Копии несохранённых текстов: копия и её файл. Лежат в каталоге проекта, поэтому удаляются, чем бы
/// проверка ни кончилась.
#[derive(Default)]
struct Copies(HashMap<PathBuf, PathBuf>);

impl Drop for Copies {
    fn drop(&mut self) {
        for copy in self.0.keys() {
            let _ = fs::remove_file(copy);
        }
    }
}

/// Удаляет из каталога `directory` копии, которые остались от оборвавшихся процессов.
fn remove_abandoned_copies(directory: &Path) {
    let process_of = |name: &OsStr| -> Option<u32> {
        let rest = name.to_str()?.strip_prefix(COPY_PREFIX)?;

        rest.split('-').next()?.parse().ok()
    };
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let is_abandoned = |process| !crate::platform::is_process_alive(process);
        if process_of(&entry.file_name()).is_some_and(is_abandoned) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Пишет `text` в новый файл `copy` в кодировке файла `original` и с его правами. При ошибке недописанная копия
/// удаляется.
fn write_copy(copy: &Path, original: &Path, text: &Snapshot) -> io::Result<()> {
    let mut file = create_private(copy)?;
    let result = fs::metadata(original)
        .map_or(Ok(()), |metadata| {
            file.set_permissions(metadata.permissions())
        })
        .and_then(|()| text.write_to(&mut file));
    if result.is_err() {
        let _ = fs::remove_file(copy);
    }

    result
}

/// Номера строк (от нуля) текста `text`, которые изменены или добавлены с версии файла `file` в
/// `HEAD`. `None` - файла нет в `HEAD` или нет git, и новым считается весь файл. У файла из
/// `.gitignore` изменённых строк нет. Версия из `HEAD` читается в кодировке текста `encoding`, а без
/// неё - в определённой по байтам. `tag` входит в имя временного каталога.
fn changed_lines(
    root: &Path,
    file: &Path,
    (text, encoding): (&str, Option<FileEncoding>),
    tag: &str,
) -> Option<HashSet<usize>> {
    let path = RepoPath::of(root, file)?;
    let Ok(head_bytes) = git::answer(root, &queries::committed_text(&path), LOCAL_TIMEOUT) else {
        let is_ignored = git::answer(root, &queries::is_ignored(&path), LOCAL_TIMEOUT);

        return is_ignored.is_ok().then(HashSet::new);
    };
    let head_text = pepe_core::decode(&head_bytes, encoding)
        .map_or(head_bytes, |(head_text, _)| head_text.into_bytes());
    let dir = std::env::temp_dir().join(format!("pepe-diff-{}-{tag}", std::process::id()));
    // Временный каталог системы общий, поэтому каталог с таким именем, созданный кем-то другим, не
    // используется, а свой недоступен другим пользователям.
    crate::platform::create_private_dir(&dir).ok()?;
    let line_count = crate::lang::syntax::lines(text.as_bytes()).count();
    let written =
        fs::write(dir.join("before"), &head_text).and_then(|()| fs::write(dir.join("after"), text));
    let files = ["before", "after"];
    let changed_lines = (written.ok())
        .and_then(|()| git::lines_changed_between(&dir, files, line_count, LOCAL_TIMEOUT));
    let _ = fs::remove_dir_all(&dir);

    Some(changed_lines?.into_iter().collect())
}

/// Запускает проверку `check` по файлам `paths` и читает её замечания: файл, строка (от нуля) и
/// сообщение. Команду выполняет оболочка системы с пониженным приоритетом в каталоге проекта. `Err` -
/// проверка не выполнена.
fn run_check(
    root: &Path,
    check: &Check,
    paths: &[&Path],
    is_needed: &dyn Fn() -> bool,
) -> Result<Vec<(PathBuf, usize, String)>, Failure> {
    let stopped = || Failure::from(UiText::ProcessKilled);
    if !is_needed() {
        return Err(stopped());
    }
    let home = crate::platform::home().unwrap_or_default();
    let command = crate::infra::dirs::expand_home_in_shell(&check.command, &home);
    let command = match command.contains("{files}") {
        true => command,
        false => format!("{command} {{files}}"),
    };
    let command = shell::with_paths(&command, "{files}", paths);
    // Зависшая проверка по истечении срока убивается вместе с запущенными ею процессами.
    let words = crate::platform::low_priority(&shell::command(&command)?);
    let mut command = process::command(&words[0]);
    command.args(&words[1..]).current_dir(root);
    let watch = Watch {
        on_error_output: &|_| {},
        is_needed,
    };
    let result = process::run_watched(command, None, CHECK_TIMEOUT, &watch)?;
    let result = result.ok_or_else(stopped)?;
    // В выводе байты не из UTF-8 заменены, поэтому такие пути узнаются по записи с заменой.
    let altered_paths: HashMap<PathBuf, &Path> = (paths.iter())
        .filter(|path| path.to_str().is_none())
        .map(|path| (PathBuf::from(&*path.to_string_lossy()), *path))
        .collect();
    let remarks: Vec<(PathBuf, usize, String)> =
        (result.output.lines().chain(result.error_output.lines()))
            .filter_map(|line| parse(root, line))
            .map(|(path, line, message)| match altered_paths.get(&path) {
                Some(&path) => (path.to_owned(), line, message),
                None => (path, line, message),
            })
            .take(crate::diag::PROBLEMS)
            .collect();

    match failure(&result, &remarks) {
        Some(reason) => Err(reason),
        None => Ok(remarks),
    }
}

/// Почему проверка с итогом `result` не выполнена; `None` - выполнена. Проверка вправе вернуть
/// ненулевой код и из-за самих замечаний, поэтому такой код означает сбой, только если вывод есть,
/// а замечаний к файлам в нём нет.
fn failure(result: &ProcessOutput, remarks: &[(PathBuf, usize, String)]) -> Option<Failure> {
    let first_line = [&result.error_output, &result.output]
        .into_iter()
        .flat_map(|text| text.lines())
        .map(str::trim)
        .find(|line| !line.is_empty());
    let is_failed = match result.code {
        Some(0) => false,
        None => true,
        Some(code) if shell::is_failure(code) => true,
        Some(_) => first_line.is_some() && !remarks.iter().any(|(path, ..)| path.is_file()),
    };

    is_failed.then(|| {
        let text: Wording = match result.code {
            Some(code) => Phrase::ExitCode(code).into(),
            None => UiText::ProcessKilled.into(),
        };

        Failure::new(text, first_line.unwrap_or_default())
    })
}

/// Разбирает строку замечания `файл:строка: сообщение` или `файл:строка:столбец: сообщение`.
/// Относительный путь отсчитывается от корня проекта. Двоеточие бывает и в пути: он кончается на
/// первом, за которым стоят номер строки и ещё двоеточие.
fn parse(root: &Path, line: &str) -> Option<(PathBuf, usize, String)> {
    let line = line.trim();
    let (file, line_number, rest) = line.match_indices(':').find_map(|(index, _)| {
        let (line_number, rest) = line[index + 1..].split_once(':')?;
        let line_number = line_number.trim().parse::<usize>().ok()?;

        Some((&line[..index], line_number, rest))
    })?;
    // Нулевую строку проверка называет, когда замечание - ко всему файлу.
    let line_number = line_number.saturating_sub(1);
    // Столбец не нужен: замечание относится ко всей строке. Число после пробела - уже сообщение.
    let rest = match rest.split_once(':') {
        Some((column, message)) if column.parse::<usize>().is_ok() => message,
        _ => rest,
    };
    let path = Path::new(file);
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(path)
    };

    Some((path, line_number, rest.trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::t;
    use crate::text::{UiLanguage, text_in};
    use crate::vcs::{
        commands,
        test_repository::{self, ODD_NAMES, OddRepository},
        user_command::call,
    };

    #[test]
    fn queued_jobs_merge_by_kind_and_path() {
        let job = |covers_all, generation, paths: &[&str]| CheckJob {
            root: PathBuf::from("/p"),
            checks: Vec::new(),
            targets: (paths.iter())
                .map(|path| CheckTarget {
                    path: PathBuf::from(path),
                    text: None,
                })
                .collect(),
            covers_all,
            lines_only: false,
            generation,
        };
        let jobs = [
            job(false, 1, &["/p/a", "/p/b"]),
            job(true, 2, &["/p/a"]),
            job(false, 3, &["/p/b", "/p/c"]),
            job(true, 4, &["/p/c"]),
        ];
        let (scope_job, files_job) = coalesce(jobs.into_iter());
        let (scope_job, files_job) = (scope_job.unwrap(), files_job.unwrap());
        let paths = |job: &CheckJob| {
            let mut paths: Vec<_> = job
                .targets
                .iter()
                .map(|target| target.path.clone())
                .collect();
            paths.sort();
            paths
        };
        assert_eq!((scope_job.generation, files_job.generation), (4, 3));
        assert_eq!(paths(&scope_job), [PathBuf::from("/p/c")]);
        assert_eq!(paths(&files_job).len(), 3);
        assert_eq!(
            coalesce(std::iter::empty()).0.map(|job| job.generation),
            None
        );
    }

    #[test]
    fn newer_text_of_a_repeated_path_is_checked() {
        let (_old_root, old_target) = edited_file("merge-old", "старый");
        let (_new_root, new_target) = edited_file("merge-new", "новый");
        let job = |generation, text: &CheckTarget| CheckJob {
            root: PathBuf::from("/p"),
            checks: Vec::new(),
            targets: vec![CheckTarget {
                path: "/p/a.php".into(),
                text: text.text.clone(),
            }],
            covers_all: false,
            lines_only: false,
            generation,
        };
        let jobs = [job(1, &old_target), job(2, &new_target)];
        let targets = coalesce(jobs.into_iter()).1.unwrap().targets;
        let texts: Vec<_> = (targets.iter())
            .map(|target| target.text.as_ref().unwrap().text())
            .collect();
        assert_eq!(texts, ["новый"]);
    }

    #[test]
    fn panic_of_a_check_leaves_no_copies() {
        let root = crate::infra::util::TempDir::new("check-copies");
        let copy = root.join("копия");
        fs::write(&copy, "").unwrap();
        let result = crate::infra::panics::catch(|| {
            let _copies = Copies([(copy.clone(), root.join("a"))].into());
            panic!("разбор упал");
        });
        assert_eq!(result, None::<()>);
        assert!(!copy.exists());
    }

    #[test]
    fn remark_lines_are_parsed_with_and_without_a_column() {
        let root = Path::new("/p");
        assert_eq!(
            parse(root, "  /p/a.php:12: нет trailing comma"),
            Some((PathBuf::from("/p/a.php"), 11, "нет trailing comma".into()))
        );
        assert_eq!(
            parse(root, "src/b.php:3:7: SELECT без LIMIT"),
            Some((PathBuf::from("/p/src/b.php"), 2, "SELECT без LIMIT".into()))
        );
        assert_eq!(
            parse(root, "src/b.php:0:1: файл не читается"),
            Some((PathBuf::from("/p/src/b.php"), 0, "файл не читается".into()))
        );
        assert_eq!(
            parse(root, "a:b/c:d.php:3:7: SELECT без LIMIT"),
            Some((
                PathBuf::from("/p/a:b/c:d.php"),
                2,
                "SELECT без LIMIT".into()
            ))
        );
        assert_eq!(parse(root, "PHP-стиль (правила):"), None);
        assert_eq!(
            parse(root, "src/b.php:3: 2024: год в сообщении"),
            Some((
                PathBuf::from("/p/src/b.php"),
                2,
                "2024: год в сообщении".into()
            ))
        );
    }

    /// Проверка `.php` командой `command`.
    fn php_check(command: &str) -> Check {
        Check {
            name: "тест".into(),
            command: command.into(),
            extensions: vec!["php".into()],
            enabled: true,
        }
    }

    /// Файл `a.php` в новом каталоге и он же, открытый в редакторе.
    fn edited_file(name: &str, text: &str) -> (crate::infra::util::TempDir, CheckTarget) {
        let root = crate::infra::util::TempDir::new(name);
        let path = root.join("a.php");
        fs::write(&path, text).unwrap();
        let mut editor = pepe_core::Editor::new(pepe_core::Buffer::open(&path).unwrap());
        let text = Some(editor.take_snapshot());

        (root, CheckTarget { path, text })
    }

    #[test]
    fn copy_has_the_mode_of_the_file() {
        for mode in [0o600, 0o640] {
            let (root, target) = edited_file("check-mode", "<?php\n");
            crate::platform::set_mode(&target.path, mode).unwrap();
            let command = "for f in {files}; do echo \"$f:1: $(stat -c %a \"$f\")\"; done";
            let results = inspect(
                &root,
                &[php_check(command)],
                vec![target],
                (false, 1),
                &|| true,
            );
            assert_eq!(
                results.problems_by_file[0].1[0].problem.message,
                format!("тест: {mode:o}")
            );
        }
    }

    /// Проверка видит текст в той же кодировке, что и сам файл.
    #[test]
    fn copy_has_the_encoding_of_the_file() {
        let (root, mut target) = edited_file("check-encoding", "<?php\n");
        let encoding = FileEncoding::named("windows-1251").unwrap();
        let buffer = pepe_core::Buffer::decoded(&target.path, b"\xef\xf0\xe8\xe2\xe5\xf2\n", None);
        let mut editor = pepe_core::Editor::new(buffer);
        editor.apply(pepe_core::Command::RelabelEncoding(encoding));
        target.text = Some(editor.take_snapshot());
        let command = "for f in {files}; do echo \"$f:1: $(wc -c < \"$f\")\"; done";
        let results = inspect(
            &root,
            &[php_check(command)],
            vec![target],
            (false, 1),
            &|| true,
        );
        assert_eq!(results.problems_by_file[0].1[0].problem.message, "тест: 7");
    }

    /// Ненужная проверка останавливается, а начатая до этого копия убирается.
    #[test]
    fn unneeded_check_is_stopped() {
        let (root, target) = edited_file("check-stopped", "<?php\n");
        let started_at = std::time::Instant::now();
        let is_started = root.join("идёт");
        let checks = [php_check("touch идёт; sleep 60; :")];
        let is_needed = || !is_started.exists();
        inspect(&root, &checks, vec![target], (false, 1), &is_needed);
        assert!(started_at.elapsed() < Duration::from_secs(30));
        let names = fs::read_dir(&root).unwrap().flatten();
        let mut names: Vec<_> = names.map(|entry| entry.file_name()).collect();
        names.sort();
        assert_eq!(names, ["a.php", "идёт"]);
    }

    /// Копии процессов, которых уже нет, удаляются, а живых - остаются.
    #[test]
    fn abandoned_copies_are_removed() {
        let (root, target) = edited_file("check-abandoned", "<?php\n");
        let abandoned = root.join(format!("{COPY_PREFIX}{}-1-0-a.php", i32::MAX));
        fs::write(&abandoned, "").unwrap();
        inspect(
            &root,
            &[php_check("true")],
            vec![target],
            (false, 1),
            &|| true,
        );
        assert!(!abandoned.exists());
    }

    /// Проверка не трогает копию другого окна с тем же номером задания.
    #[test]
    fn copies_of_another_window_are_left_alone() {
        let (root, target) = edited_file("check-windows", "<?php\n");
        let foreign_copy = root.join(format!("{COPY_PREFIX}1-1-0-a.php"));
        fs::write(&foreign_copy, "чужая").unwrap();
        let checks = [php_check("grep -n x")];
        let CheckResults { checked_files, .. } =
            inspect(&root, &checks, vec![target], (false, 1), &|| true);
        assert_eq!(checked_files.len(), 1);
        assert_eq!(fs::read_to_string(&foreign_copy).unwrap(), "чужая");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    }

    /// Предел размера файла изображает полный диск: файлу журнала места хватает, а копии - нет.
    /// С приставкой имя вышло бы за предел: у копии остаётся его конец.
    #[test]
    fn file_with_the_longest_name_is_checked() {
        let (root, mut target) = edited_file("check-long-name", "<?php\n");
        let name = format!("{}.php", "ж".repeat((MAX_NAME_LEN - 4) / 2));
        target.path = root.join(name);
        fs::write(&target.path, "<?php\n").unwrap();
        let path = target.path.clone();
        let checks = [php_check("grep -Hn php \"{files}\"")];
        let results = inspect(&root, &checks, vec![target], (false, 1), &|| true);
        assert_eq!(results.runs[0].failure, None);
        assert_eq!(results.problems_by_file[0].0, path);
    }

    #[test]
    fn copy_that_does_not_fit_is_logged_and_removed() {
        let name = "diag::checks::tests::copy_that_does_not_fit_is_logged_and_removed";
        if !crate::infra::util::is_rerun("trap '' XFSZ; ulimit -f 16; exec", name) {
            return;
        }
        let (root, mut target) = edited_file("check-full", "<?php\n");
        let mut editor = pepe_core::Editor::new(pepe_core::Buffer::open(&target.path).unwrap());
        editor.apply(pepe_core::Command::Type("x".repeat(1 << 20)));
        target.text = Some(editor.take_snapshot());
        let state_dir = crate::infra::util::TempDir::new("check-full-log");
        crate::infra::log::start(Some(state_dir.to_owned()));
        let checks = [php_check("grep -n x")];
        let CheckResults { checked_files, .. } =
            inspect(&root, &checks, vec![target], (false, 1), &|| true);
        crate::infra::log::flush();
        assert!(checked_files.is_empty());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        let log = fs::read_to_string(state_dir.join("pepe.log")).unwrap();
        assert!(log.contains(COPY_PREFIX), "{log}");
    }

    /// Делает каталог `root` репозиторием, где закоммичены все его файлы.
    fn commit_all(root: &Path) {
        let run = |arguments: &[&str]| test_repository::git(root, arguments);
        run(&["init", "-q"]);
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "a"]);
    }

    /// Байты текста `text` в кодировке `encoding`.
    fn encoded(text: &str, encoding: FileEncoding) -> Vec<u8> {
        let mut bytes = Vec::new();
        encoding.write([text].into_iter(), &mut bytes).unwrap();

        bytes
    }

    #[test]
    fn committed_text_is_compared_in_the_encoding_of_the_file() {
        let root = crate::infra::util::TempDir::new("check-cp1251");
        let file = root.join("a.php");
        let cp1251 = FileEncoding::named("windows-1251").unwrap();
        let text = "<?php\n// Съешь ещё этих булок\n$x = 1;\n// да выпей же чаю\n";
        fs::write(&file, encoded(text, cp1251)).unwrap();
        commit_all(&root);
        let edited_text = text.replace("чаю", "кофе");
        for encoding in [Some(cp1251), None] {
            let changed = |text| changed_lines(&root, &file, (text, encoding), "cp1251");
            assert_eq!(changed(text), Some(HashSet::new()));
            assert_eq!(changed(&edited_text), Some(HashSet::from([3])));
        }
    }

    /// Кодировка короткого текста по байтам не угадывается, но у открытого файла она известна.
    #[test]
    fn remarks_to_an_open_file_are_filtered_in_its_encoding() {
        let root = crate::infra::util::TempDir::new("check-koi8");
        let file = root.join("a.php");
        let encoding = FileEncoding::named("KOI8-R").unwrap();
        let bytes = encoded("// Ж\n// ё\n", encoding);
        assert_ne!(pepe_core::decode(&bytes, None).unwrap().1, encoding);
        fs::write(&file, &bytes).unwrap();
        commit_all(&root);
        let buffer = pepe_core::Buffer::open_in(&file, Some(encoding)).unwrap();
        let mut editor = pepe_core::Editor::new(buffer);
        editor.apply(pepe_core::Command::Type("x".into()));
        let target = CheckTarget {
            path: file,
            text: Some(editor.take_snapshot()),
        };
        let checks = [php_check("grep -aHn /")];
        let results = inspect(&root, &checks, vec![target], (true, 1), &|| true);
        let lines: Vec<usize> = (results.problems_by_file[0].1.iter())
            .map(|file_problems| file_problems.problem.start.line)
            .collect();
        assert_eq!(lines, [0]);
    }

    /// Каталог для сравнения с `HEAD` заранее создан другим пользователем, и внутри лежат ссылки.
    #[test]
    fn prepared_directory_does_not_redirect_the_compared_text() {
        let (root, target) = edited_file("check-planted", "<?php\n");
        commit_all(&root);
        let changed = |tag| changed_lines(&root, &target.path, ("<?php\n1\n", None), tag);
        assert_eq!(changed("free"), Some(HashSet::from([1])));
        let planted_name = format!("pepe-diff-{}-planted", std::process::id());
        let planted_dir = crate::infra::util::TempDir::at(std::env::temp_dir().join(planted_name));
        let foreign_file = root.join("victim");
        fs::write(&foreign_file, "цело").unwrap();
        crate::platform::symlink(&foreign_file, planted_dir.join("after")).unwrap();
        assert_eq!(changed("planted"), None, "сравнивать негде");
        assert_eq!(fs::read_to_string(&foreign_file).unwrap(), "цело");
    }

    #[test]
    fn command_output_becomes_problems_of_the_real_file() {
        let root = crate::infra::util::TempDir::new("check-test");
        let file = root.join("a.php");
        fs::write(&file, "<?php\n    $x = 1;\n").unwrap();
        let check = php_check("for f in {files}; do echo \"$f:2: плохо\" >&2; done");
        // Текст с правками проверяется по копии, а замечание относится к настоящему файлу.
        let mut editor = pepe_core::Editor::new(pepe_core::Buffer::open(&file).unwrap());
        let text = Some(editor.take_snapshot());
        // Файл с другим расширением не проверяется и не читается.
        let other_file = root.join("notes.txt");
        let targets = vec![
            CheckTarget {
                path: file.clone(),
                text,
            },
            CheckTarget {
                path: other_file.clone(),
                text: None,
            },
        ];
        let CheckResults {
            problems_by_file,
            checked_files,
            ..
        } = inspect(&root, &[check], targets, (false, 1), &|| true);
        assert_eq!(problems_by_file.len(), 1);
        assert_eq!(problems_by_file[0].0, file);
        let problem = Problem::from_check("тест", 1, 4, "плохо");
        assert_eq!(
            problems_by_file[0].1,
            vec![CheckProblem {
                check: "тест".into(),
                problem
            }]
        );
        assert_eq!(checked_files, HashSet::from([file]));
    }

    fn on_disk(path: &Path) -> CheckTarget {
        CheckTarget {
            path: path.to_owned(),
            text: None,
        }
    }

    #[test]
    fn check_takes_files_by_the_whole_extension() {
        let check = |extensions: &[&str]| Check {
            extensions: extensions.iter().map(|&it| it.to_owned()).collect(),
            ..php_check("true")
        };
        for (extensions, name, is_taken) in [
            (&["php"][..], "/p/a.php", true),
            (&["php"], "/p/a.blade.php", true),
            (&["blade.php"], "/p/a.blade.php", true),
            (&["blade.php"], "/p/a.php", false),
            (&["php"], "/p/a.xphp", false),
            (&["php"], "/p/.php", false),
            (&["php", "sh"], "/p/a.sh", true),
            (&[], "/p/a", true),
        ] {
            let is_applied = applies_to(&check(extensions), Path::new(name));
            assert_eq!(is_applied, is_taken, "{extensions:?} {name}");
        }
    }

    #[test]
    fn broken_check_names_the_reason_and_its_files() {
        let root = crate::infra::util::TempDir::new("check-broken");
        let file = root.join("a.php");
        fs::write(&file, "<?php\n").unwrap();
        let run = |command: &str| {
            let targets = vec![on_disk(&file)];
            let mut results = inspect(&root, &[php_check(command)], targets, (false, 1), &|| true);

            (results.runs.remove(0), results.problems_by_file)
        };
        for (command, reason) in [
            ("pepe-no-such-linter", "pepe-no-such-linter"),
            ("echo 'нет памяти' >&2; exit 255; :", "нет памяти"),
            ("kill -SEGV $$; :", t(UiText::ProcessKilled)),
            (
                "echo {files}:1: x; sh -c 'kill -SEGV $$'; exit $?; :",
                "139",
            ),
            ("exit 139; :", "139"),
        ] {
            let (check_run, problems) = run(command);
            let failure = check_run.failure.unwrap_or_else(|| panic!("{command}"));
            assert!(
                failure.full_text().contains(reason),
                "{command}: {failure:?}"
            );
            assert_eq!(check_run.unchecked, HashSet::from([file.clone()]));
            assert!(problems.is_empty(), "{command}");
        }
        // Замечания дают ненулевой код, а `grep` без находок - код 1 без вывода.
        for (command, count) in [
            ("grep -Hn php", 1),
            ("grep -Hn x", 0),
            ("grep -Hn php {files}; exit 2; :", 1),
        ] {
            let (check_run, problems) = run(command);
            assert_eq!(
                (check_run.failure, problems.len()),
                (None, count),
                "{command}"
            );
        }
    }

    /// Образец своей проверки считает символы, а не байты, и верно называет файл с `\\` и `=` в
    /// пути.
    #[test]
    fn template_finds_only_long_lines() {
        let root = crate::infra::util::TempDir::new("check-template");
        let script = root.join("check.sh");
        for language in [UiLanguage::Russian, UiLanguage::English] {
            fs::write(&script, text_in(language, UiText::CheckTemplate)).unwrap();
            for name in ["a.txt", "a\\tb.txt", "a=b.txt"] {
                let file = root.join(name);
                let text = [120, 121].map(|length| "я".repeat(length)).join("\n");
                fs::write(&file, text).unwrap();
                let check = Check {
                    name: "long".into(),
                    command: format!("sh '{}'", script.display()),
                    extensions: Vec::new(),
                    enabled: true,
                };
                let remarks = run_check(&root, &check, &[&file], &|| true).unwrap();
                let lines: Vec<_> = remarks.iter().map(|it| (&it.0, it.1)).collect();
                assert_eq!(lines, [(&file, 1)]);
            }
        }
    }

    #[test]
    fn staged_files_of_a_repository_without_commits_are_checked() {
        let root = crate::infra::util::TempDir::new("check-no-head");
        let run = |arguments: &[&str]| test_repository::git(&root, arguments);
        run(&["init", "-q"]);
        for name in ["staged.php", "new.php"] {
            fs::write(root.join(name), "<?php\n").unwrap();
        }
        run(&["add", "staged.php"]);
        let mut files = files_to_check(&root, false).unwrap();
        files.sort();
        assert_eq!(files, [root.join("new.php"), root.join("staged.php")]);
    }

    /// Во время конфликта у файла в индексе три версии.
    #[test]
    fn file_with_a_conflict_is_checked_once() {
        let root = crate::infra::util::TempDir::new("check-conflict");
        let run = |arguments: &[&str]| test_repository::git(&root, arguments);
        let commit = |text: &str| {
            fs::write(root.join("a.php"), text).unwrap();
            run(&["add", "-A"]);
            run(&["commit", "-qm", text]);
        };
        run(&["init", "-q", "-b", "main"]);
        commit("0");
        run(&["checkout", "-qb", "side"]);
        commit("1");
        run(&["checkout", "-q", "main"]);
        commit("2");
        let merge = commands::merge("side", None).with_settings(&["user.name=t", "user.email=t@t"]);
        assert!(call(&root, &merge, LOCAL_TIMEOUT).is_err(), "конфликт");
        for whole_project in [true, false] {
            let files = files_to_check(&root, whole_project).unwrap();
            assert_eq!(files, [root.join("a.php")]);
        }
    }

    #[test]
    fn path_outside_utf8_is_checked() {
        let root = crate::infra::util::TempDir::new("check-bytes");
        let file = root.join(crate::platform::os_str(b"\xff it's.php").unwrap());
        fs::write(&file, "<?php\n").unwrap();
        let results = inspect(
            &root,
            &[php_check("grep -Hn php")],
            vec![on_disk(&file)],
            (false, 1),
            &|| true,
        );
        assert_eq!(results.problems_by_file.len(), 1);
        assert_eq!(results.problems_by_file[0].0, file);
    }

    /// Файл с необычным именем есть в области проверки, и у него видны изменённые строки.
    #[test]
    fn every_name_is_compared_with_its_own_commit() {
        let repository = OddRepository::new("check-odd");
        repository.edit_all("правка");
        let mut expected: Vec<_> = ODD_NAMES.iter().map(|name| repository.file(name)).collect();
        let mut files = files_to_check(&repository.root, false).unwrap();
        expected.sort();
        files.sort();
        assert_eq!(files, expected);
        for name in ["a\nb.txt", "f\r", "-n", "*.rs"] {
            let file = repository.root.join(name);
            let text = fs::read_to_string(&file).unwrap();
            let lines = changed_lines(&repository.root, &file, (&text, None), "odd").unwrap();
            let last_line = text.lines().count() - 1;
            assert!(
                lines.contains(&last_line) && !lines.contains(&0),
                "{name:?}: {lines:?}"
            );
        }
    }

    /// Каталога файла больше нет, и копию текста рядом с ним не создать.
    #[test]
    fn text_whose_copy_is_not_written_is_unchecked() {
        let root = crate::infra::util::TempDir::new("check-no-copy");
        let file = root.join("a.php");
        fs::write(&file, "<?php\n").unwrap();
        let path = root.join("нет/a.php");
        let mut editor = pepe_core::Editor::new(pepe_core::Buffer::open(&file).unwrap());
        editor.apply(pepe_core::Command::SetPath(path.clone()));
        let target = CheckTarget {
            path: path.clone(),
            text: Some(editor.take_snapshot()),
        };
        let checks = [php_check("grep -Hn php")];
        let results = inspect(&root, &checks, vec![target], (false, 1), &|| true);
        assert!(results.checked_files.is_empty());
        assert_eq!(results.runs[0].unchecked, HashSet::from([path]));
        let failure = results.runs[0].failure.as_ref().unwrap();
        assert!(failure.to_string().contains("a.php"), "{failure}");
    }

    /// Задание проверить всю область каталога `root`.
    fn scope_job(root: &Path) -> CheckJob {
        CheckJob {
            root: root.to_owned(),
            checks: Vec::new(),
            targets: Vec::new(),
            covers_all: true,
            lines_only: true,
            generation: 1,
        }
    }

    #[test]
    fn scope_is_unknown_when_git_fails() {
        let root = crate::infra::util::TempDir::new("checks-scope");
        assert!(
            inspect_job(scope_job(&root), &|| true).is_full_scope,
            "без git область пуста"
        );
        // Репозиторий, который git не читает.
        fs::create_dir(root.join(".git")).unwrap();
        assert!(!inspect_job(scope_job(&root), &|| true).is_full_scope);
        fs::remove_dir(root.join(".git")).unwrap();
        test_repository::git(&root, &["init", "-q"]);
        assert!(inspect_job(scope_job(&root), &|| true).is_full_scope);
    }
}
