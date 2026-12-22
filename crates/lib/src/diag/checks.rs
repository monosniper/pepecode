//! Свои проверки кода из настроек: команды, которые выводят замечания строками
//! `файл:строка: сообщение`. Запуск по файлам задания (правленый текст - по копии рядом) и разбор
//! вывода.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use pepe_core::Snapshot;

use super::{COPY_PREFIX, CheckResults, Problem};
use crate::{
    config::settings::Check,
    infra::{
        process::{self, LOCAL_TIMEOUT},
        util::create_private,
    },
    vcs::git,
};

/// Срок одной команды проверки.
const CHECK_TIMEOUT: Duration = Duration::from_secs(120);

/// Пауза после правки, после которой правленый файл проверяется.
pub const EDIT_PAUSE: Duration = Duration::from_millis(800);

/// Сколько файлов уходит одной команде проверки.
const BATCH: usize = 100;

/// Что проверить: файл и, если в редакторе он правлен, его текст.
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
    /// Проверка всей области: её итог снимает замечания с выпавших файлов.
    pub covers_all: bool,
    pub lines_only: bool,
    /// Номер задания: по нему итог не затирает свежий, им же названы копии и временные файлы.
    pub generation: u64,
}

/// Прогоняет задание: файлы области (у проверки всей области) и файлы задания.
pub fn inspect_job(job: CheckJob) -> CheckResults {
    let CheckJob {
        root,
        checks,
        mut targets,
        covers_all: whole,
        lines_only,
        generation,
    } = job;
    if whole {
        let given: HashSet<PathBuf> = targets.iter().map(|target| target.path.clone()).collect();
        let listed = files_to_check(&root, !lines_only)
            .into_iter()
            .filter(|path| !given.contains(path));
        targets.extend(listed.map(|path| CheckTarget { path, text: None }));
    }
    let (found, checked) = inspect(&root, &checks, targets, (lines_only, generation));

    CheckResults {
        found,
        checked,
        whole,
        generation,
    }
}

/// Сливает задания по порядку прихода, отдельно проверки области и проверки файлов: цели
/// объединяются по пути (текст - из свежего задания), прочее берётся из последнего задания.
/// Итог - проверка области и проверка файлов.
pub fn coalesce(jobs: impl Iterator<Item = CheckJob>) -> (Option<CheckJob>, Option<CheckJob>) {
    let (mut scope, mut files): (Option<CheckJob>, Option<CheckJob>) = (None, None);
    for job in jobs {
        let slot = if job.covers_all {
            &mut scope
        } else {
            &mut files
        };
        let Some(known) = slot.take() else {
            *slot = Some(job);
            continue;
        };
        let mut merged: HashMap<PathBuf, CheckTarget> = (known.targets.into_iter())
            .map(|target| (target.path.clone(), target))
            .collect();
        let CheckJob {
            root,
            checks,
            targets,
            covers_all: whole,
            lines_only,
            generation,
        } = job;
        merged.extend((targets.into_iter()).map(|target| (target.path.clone(), target)));
        *slot = Some(CheckJob {
            root,
            checks,
            targets: merged.into_values().collect(),
            covers_all: whole,
            lines_only,
            generation,
        });
    }

    (scope, files)
}

/// Подходит ли файл `path` проверке `check`: она включена, а расширение - из её списка.
pub fn applies_to(check: &Check, path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());

    check.enabled
        && (check.extensions.is_empty()
            || extension
                .is_some_and(|extension| check.extensions.iter().any(|known| known == extension)))
}

/// Файлы области проверки: изменённые и новые в git либо все отслеживаемые и новые (`whole`).
/// Без git - пусто: тогда проверяются только правленые вкладки.
fn files_to_check(root: &Path, whole: bool) -> Vec<PathBuf> {
    let output =
        |arguments: &[&str]| git::output(root, arguments, LOCAL_TIMEOUT).unwrap_or_default();
    let listed = match whole {
        true => output(&["ls-files", "-co", "--exclude-standard", "-z"]),
        false => {
            let mut changed = output(&["diff", "--relative", "--name-only", "-z", "HEAD"]);
            changed.extend(output(&["ls-files", "-o", "--exclude-standard", "-z"]));
            changed
        }
    };

    listed
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| root.join(crate::platform::os_str(path)))
        .filter(|path| path.is_file())
        // Копия правленого текста, попавшая в список во время проверки, - не файл проекта.
        .filter(|path| {
            !(path.file_name()).is_some_and(|name| name.to_string_lossy().starts_with(COPY_PREFIX))
        })
        .collect()
}

/// Прогоняет проверки по файлам `targets`, подходящим хотя бы одной: правленые - по копии
/// текста рядом с файлом. Возвращает замечания файлов, у которых они есть, и все проверенные
/// файлы. Текст файла читается, только когда к нему есть замечание. `lines_only` - замечания
/// остаются только к строкам, изменённым от `HEAD` (новый файл - весь); `run` - номер задания
/// в именах копий и временных файлов.
fn inspect(
    root: &Path,
    checks: &[Check],
    targets: Vec<CheckTarget>,
    (lines_only, run): (bool, u64),
) -> (Vec<(PathBuf, Vec<Problem>)>, HashSet<PathBuf>) {
    let wanted = |path: &Path| checks.iter().any(|check| applies_to(check, path));
    let mut copies: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut texts: HashMap<PathBuf, String> = HashMap::new();
    let mut files = Vec::new();
    // Второе окно проверяет тот же проект под такими же номерами заданий.
    let process = std::process::id();
    for (index, target) in targets.into_iter().enumerate() {
        // Файл, удалённый с диска после события, не проверяется.
        if !wanted(&target.path) || target.text.is_none() && !target.path.is_file() {
            continue;
        }
        let checked = match &target.text {
            // Копия - рядом с файлом и кончается его именем: проверки ищут окружение файла
            // (`vendor`, git) вверх по каталогам и смотрят на имя.
            Some(snapshot) => {
                let text = snapshot.text();
                let name = target
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                let copy = target
                    .path
                    .with_file_name(format!("{COPY_PREFIX}{process}-{run}-{index}-{name}"));
                if let Err(error) = write_copy(&copy, &target.path, &text) {
                    crate::log!("копия {} для проверки: {error}", copy.display());
                    continue;
                }
                copies.insert(copy.clone(), target.path.clone());
                texts.insert(target.path.clone(), text);
                copy
            }
            None => target.path.clone(),
        };
        files.push((checked, target.path));
    }
    let checked: HashSet<PathBuf> = files.iter().map(|(_, real)| real.clone()).collect();
    let mut found: HashMap<PathBuf, Vec<Problem>> = HashMap::new();
    let mut changed: HashMap<PathBuf, Option<HashSet<usize>>> = HashMap::new();
    // Отступ каждой строки файла в символах: считается раз на файл, а не на замечание.
    let mut indents: HashMap<PathBuf, Vec<usize>> = HashMap::new();
    for check in checks.iter().filter(|check| check.enabled) {
        let mine: Vec<&(PathBuf, PathBuf)> = files
            .iter()
            .filter(|(_, real)| applies_to(check, real))
            .collect();
        for batch in mine.chunks(BATCH) {
            let paths: Vec<&Path> = batch.iter().map(|(checked, _)| checked.as_path()).collect();
            for (file, line, message) in run_check(root, check, &paths) {
                let file = copies.get(&file).cloned().unwrap_or(file);
                if !checked.contains(&file) {
                    continue;
                }
                let text = texts
                    .entry(file.clone())
                    .or_insert_with(|| crate::infra::util::read_text(&file).unwrap_or_default());
                if lines_only {
                    let tag = format!("{run}-{}", changed.len());
                    let lines = changed
                        .entry(file.clone())
                        .or_insert_with(|| changed_lines(root, &file, text, &tag));
                    if lines.as_ref().is_some_and(|lines| !lines.contains(&line)) {
                        continue;
                    }
                }
                let indents = indents.entry(file.clone()).or_insert_with(|| {
                    let indent = |source: &str| {
                        (source.chars())
                            .take_while(|sign| sign.is_whitespace())
                            .count()
                    };
                    (crate::lang::syntax::lines(text.as_bytes()))
                        .map(|range| indent(&text[range]))
                        .collect()
                });
                let from = indents.get(line).copied().unwrap_or(0);
                let problem = Problem::from_check(&check.name, line, from, &message);
                found.entry(file).or_default().push(problem);
            }
        }
    }
    // Копии больше не нужны.
    for copy in copies.keys() {
        let _ = fs::remove_file(copy);
    }

    (found.into_iter().collect(), checked)
}

/// Пишет `text` в новый файл `copy` с правами файла `original`; при отказе копии не остаётся.
fn write_copy(copy: &Path, original: &Path, text: &str) -> io::Result<()> {
    let mut file = create_private(copy)?;
    let written = fs::metadata(original)
        .map_or(Ok(()), |original| {
            file.set_permissions(original.permissions())
        })
        .and_then(|()| file.write_all(text.as_bytes()));
    if written.is_err() {
        let _ = fs::remove_file(copy);
    }

    written
}

/// Строки (от нуля) текста `text` файла `file`, изменённые или добавленные от его версии в
/// `HEAD`; `None` - файла нет в `HEAD` или git нет: тогда весь файл новый. Файл из
/// `.gitignore` не свой: изменённых строк у него нет. `tag` - своё имя временных файлов.
fn changed_lines(root: &Path, file: &Path, text: &str, tag: &str) -> Option<HashSet<usize>> {
    let relative = file.strip_prefix(root).ok()?;
    let relative = relative.to_string_lossy();
    // `./` - путь от каталога проекта, а не от корня репозитория.
    let show = ["show", &format!("HEAD:./{relative}")];
    let Ok(head) = git::output(root, &show, LOCAL_TIMEOUT) else {
        let ignore = ["check-ignore", "-q", "--", &relative];
        let ignored = git::launch(root, &ignore, LOCAL_TIMEOUT).is_ok_and(|ran| ran.success);

        return ignored.then(HashSet::new);
    };
    let place = std::env::temp_dir().join(format!("pepe-diff-{}-{tag}", std::process::id()));
    // Временный каталог общий: чужой каталог с таким именем не берётся, свой другим не виден.
    crate::platform::create_private_dir(&place).ok()?;
    let diff = [
        "diff",
        "--no-index",
        "-U0",
        "--no-color",
        "--",
        "before",
        "after",
    ];
    // Различия - код выхода 1, вывод тот же.
    let diff = fs::write(place.join("before"), &head)
        .and_then(|()| fs::write(place.join("after"), text))
        .map_err(|error| error.to_string())
        .and_then(|()| git::launch(&place, &diff, LOCAL_TIMEOUT));
    let _ = fs::remove_dir_all(&place);
    let diff = diff.ok()?.output;

    let count = crate::lang::syntax::lines(text.as_bytes()).count();

    Some(git::changed_lines(&diff, count).into_iter().collect())
}

/// Запускает проверку `check` по файлам `paths` и читает её замечания: файл, строка (от нуля)
/// и сообщение. Команда идёт через `sh -c` с пониженным приоритетом в каталоге проекта.
fn run_check(root: &Path, check: &Check, paths: &[&Path]) -> Vec<(PathBuf, usize, String)> {
    let quoted: Vec<String> = paths
        .iter()
        .map(|path| process::quoted(&path.display().to_string()))
        .collect();
    let files = quoted.join(" ");
    let home = crate::platform::home().unwrap_or_default();
    let command = crate::infra::dirs::expand_home(&check.command, &home);
    let command = match command.contains("{files}") {
        true => command.replace("{files}", &files),
        false => format!("{command} {files}"),
    };
    // Зависшая проверка убивается по сроку вместе с тем, что запустила.
    let command = crate::platform::low_priority(&["sh", "-c", &command]);
    let Ok(ran) = process::run(&command[0], &command[1..], Some(root), None, CHECK_TIMEOUT) else {
        return Vec::new();
    };

    (ran.output.lines().chain(ran.error_output.lines()))
        .filter_map(|line| parse(root, line))
        .take(crate::diag::PROBLEMS)
        .collect()
}

/// Строка замечания `файл:строка: сообщение` или `файл:строка:столбец: сообщение`; путь
/// без каталога проекта - от его корня.
fn parse(root: &Path, line: &str) -> Option<(PathBuf, usize, String)> {
    let line = line.trim();
    let (file, rest) = line.split_once(':')?;
    let (number, rest) = rest.split_once(':')?;
    let number = number.trim().parse::<usize>().ok()?.checked_sub(1)?;
    // Столбец после строки, если он есть, не нужен: замечание - к строке.
    let rest = match rest.split_once(':') {
        Some((column, message)) if column.trim().parse::<usize>().is_ok() => message,
        _ => rest,
    };
    let path = Path::new(file);
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(path)
    };

    Some((path, number, rest.trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_jobs_merge_by_kind_and_path() {
        let job = |whole, generation, paths: &[&str]| CheckJob {
            root: PathBuf::from("/p"),
            checks: Vec::new(),
            targets: (paths.iter())
                .map(|path| CheckTarget {
                    path: PathBuf::from(path),
                    text: None,
                })
                .collect(),
            covers_all: whole,
            lines_only: false,
            generation,
        };
        let jobs = [
            job(false, 1, &["/p/a", "/p/b"]),
            job(true, 2, &["/p/a"]),
            job(false, 3, &["/p/b", "/p/c"]),
            job(true, 4, &["/p/c"]),
        ];
        let (scope, files) = coalesce(jobs.into_iter());
        let (scope, files) = (scope.unwrap(), files.unwrap());
        let paths = |job: &CheckJob| {
            let mut paths: Vec<_> = job
                .targets
                .iter()
                .map(|target| target.path.clone())
                .collect();
            paths.sort();
            paths
        };
        assert_eq!((scope.generation, files.generation), (4, 3));
        assert_eq!(
            paths(&scope),
            [PathBuf::from("/p/a"), PathBuf::from("/p/c")]
        );
        assert_eq!(paths(&files).len(), 3);
        assert_eq!(
            coalesce(std::iter::empty()).0.map(|job| job.generation),
            None
        );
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
        assert_eq!(parse(root, "PHP-стиль (правила):"), None);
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

    /// Файл `a.php` в новом каталоге и он же правленый в редакторе.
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
            let (found, _) = inspect(&root, &[php_check(command)], vec![target], (false, 1));
            assert_eq!(found[0].1[0].message, format!("тест: {mode:o}"));
        }
    }

    /// Копию другого окна с тем же номером задания проверка не трогает.
    #[test]
    fn copies_of_another_window_are_left_alone() {
        let (root, target) = edited_file("check-windows", "<?php\n");
        let foreign = root.join(format!("{COPY_PREFIX}1-0-a.php"));
        fs::write(&foreign, "чужая").unwrap();
        let checks = [php_check("grep -n x")];
        let (_, checked) = inspect(&root, &checks, vec![target], (false, 1));
        assert_eq!(checked.len(), 1);
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "чужая");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    }

    /// Места хватает файлу лога, но не копии: предел размера файла вместо полного диска.
    #[test]
    fn copy_that_does_not_fit_is_logged_and_removed() {
        let name = "diag::checks::tests::copy_that_does_not_fit_is_logged_and_removed";
        if !crate::infra::util::rerun_after("trap '' XFSZ; ulimit -f 16; exec", name) {
            return;
        }
        let (root, mut target) = edited_file("check-full", "<?php\n");
        let mut editor = pepe_core::Editor::new(pepe_core::Buffer::open(&target.path).unwrap());
        editor.apply(pepe_core::Command::Type("x".repeat(1 << 20)));
        target.text = Some(editor.take_snapshot());
        let state = crate::infra::util::TempDir::new("check-full-log");
        crate::infra::log::start(Some(state.to_owned()));
        let checks = [php_check("grep -n x")];
        let (_, checked) = inspect(&root, &checks, vec![target], (false, 1));
        crate::infra::log::flush();
        assert!(checked.is_empty());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        let log = fs::read_to_string(state.join("pepe.log")).unwrap();
        assert!(log.contains(COPY_PREFIX), "{log}");
    }

    /// Каталог для сравнения с `HEAD`, заранее занятый другим пользователем со ссылками внутри.
    #[test]
    fn prepared_directory_does_not_redirect_the_compared_text() {
        let (root, target) = edited_file("check-planted", "<?php\n");
        let run = |arguments: &[&str]| git::run(&root, arguments, LOCAL_TIMEOUT).unwrap();
        run(&["init", "-q"]);
        run(&["add", "-A"]);
        let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
        run(&[&who[..], &["commit", "-q", "-m", "a"]].concat());
        let changed = |tag| changed_lines(&root, &target.path, "<?php\n1\n", tag);
        assert_eq!(changed("free"), Some(HashSet::from([1])));
        let planted = format!("pepe-diff-{}-planted", std::process::id());
        let planted = crate::infra::util::TempDir::at(std::env::temp_dir().join(planted));
        let victim = root.join("victim");
        fs::write(&victim, "цело").unwrap();
        crate::platform::symlink(&victim, planted.join("after")).unwrap();
        changed("planted");
        assert_eq!(fs::read_to_string(&victim).unwrap(), "цело");
    }

    #[test]
    fn command_output_becomes_problems_of_the_real_file() {
        let root = crate::infra::util::TempDir::new("check-test");
        let file = root.join("a.php");
        fs::write(&file, "<?php\n    $x = 1;\n").unwrap();
        let check = Check {
            name: "тест".into(),
            command: "for f in {files}; do echo \"$f:2: плохо\" >&2; done".into(),
            extensions: vec!["php".into()],
            enabled: true,
        };
        // Правленый текст проверяется по копии, а замечание приходит к настоящему файлу.
        let mut editor = pepe_core::Editor::new(pepe_core::Buffer::open(&file).unwrap());
        let text = Some(editor.take_snapshot());
        // Файл не своего расширения не проверяется и не читается.
        let other = root.join("notes.txt");
        let targets = vec![
            CheckTarget {
                path: file.clone(),
                text,
            },
            CheckTarget {
                path: other.clone(),
                text: None,
            },
        ];
        let (found, checked) = inspect(&root, &[check], targets, (false, 1));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, file);
        assert_eq!(found[0].1, vec![Problem::from_check("тест", 1, 4, "плохо")]);
        assert_eq!(checked, HashSet::from([file]));
    }
}
