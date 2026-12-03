//! Свои проверки кода из настроек: команды, которые выводят замечания строками
//! `файл:строка: сообщение`. Показанный файл проверяется по ходу набора (копия несохранённого
//! текста), остальные - изменённые в git или весь проект - в фоне.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};

use pepe_core::Snapshot;

use super::{App, Event, problems::Problem};
use crate::settings::Check;

/// Начало имени копии правленого текста рядом с файлом: слежка за диском её пропускает.
pub const COPY: &str = ".pepe-check-";
/// Пауза после правки, после которой показанный файл проверяется.
const SETTLE: Duration = Duration::from_millis(800);
/// Сколько файлов уходит одной команде проверки.
const BATCH: usize = 100;
static RUNS: AtomicU64 = AtomicU64::new(0);

/// Что проверить: файл и, если в редакторе он правлен, его текст.
pub struct Target {
    pub path: PathBuf,
    pub text: Option<Snapshot>,
}

impl App {
    /// Текст вкладки `index` изменился или она открыта: проверка пойдёт, когда набор затихнет.
    pub(super) fn check_soon(&mut self, index: usize) {
        let Some(editor) = self.tabs.get(index) else {
            return;
        };
        let path = editor.buffer().path().to_owned();
        if !self.settings.checks.iter().any(|check| fits(check, &path)) {
            return;
        }
        self.check_due += 1;
        let (id, proxy) = (self.check_due, self.proxy.clone());
        thread::spawn(move || {
            thread::sleep(SETTLE);
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::CheckDue(id, path));
        });
    }

    /// Набор затих: файл проверяется, правленый - по копии текста из редактора.
    pub(super) fn check_due(&mut self, id: u64, path: PathBuf) {
        if id != self.check_due {
            return;
        }
        let Some(index) = self.tab_of(&path) else {
            return;
        };
        let editor = &self.tabs[index];
        let text = editor.is_dirty().then(|| editor.buffer().snapshot());
        self.run_checks(vec![Target { path, text }], false);
    }

    /// Проверяет файлы области из настроек: изменённые в git (без git - правленые вкладки) или
    /// весь проект. Файлы, которые выпали из области, теряют замечания.
    pub(super) fn check_scope(&mut self) {
        if self.settings.checks.is_empty() || !self.has_project() {
            return;
        }
        let (root, whole) = (self.tree.root().to_owned(), self.settings.whole_project);
        let dirty: Vec<PathBuf> = (self.tabs.iter())
            .filter(|editor| editor.is_dirty())
            .map(|editor| editor.buffer().path().to_owned())
            .collect();
        let (checks, proxy) = (self.settings.checks.clone(), self.proxy.clone());
        thread::spawn(move || {
            let mut files = scope(&root, whole);
            files.extend(dirty);
            files.sort();
            files.dedup();
            let targets = files.into_iter().map(|path| Target { path, text: None });
            let results = inspect(&root, &checks, targets.collect(), !whole);
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Checked(results, true));
        });
    }

    /// Проверяет файлы `targets` в фоне; итог приходит событием `Checked`.
    pub(super) fn run_checks(&mut self, targets: Vec<Target>, whole: bool) {
        let (root, checks, proxy) = (
            self.tree.root().to_owned(),
            self.settings.checks.clone(),
            self.proxy.clone(),
        );
        let lines_only = !self.settings.whole_project;
        thread::spawn(move || {
            let results = inspect(&root, &checks, targets, lines_only);
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Checked(results, whole));
        });
    }

    /// Замечания проверок пришли: у каждого проверенного файла они заменяют прежние. Итог
    /// проверки всей области (`whole`) снимает замечания с файлов, которые из неё выпали,
    /// кроме открытых во вкладках.
    pub(super) fn checked(&mut self, results: Vec<(PathBuf, Vec<Problem>)>, whole: bool) {
        if whole {
            let kept: Vec<&PathBuf> = results.iter().map(|(path, _)| path).collect();
            let gone: Vec<PathBuf> = (self.checked.keys())
                .filter(|path| !kept.contains(path) && self.tab_of(path).is_none())
                .cloned()
                .collect();
            for path in gone {
                self.checked.remove(&path);
                self.remerge(&path);
            }
        }
        for (path, problems) in results {
            match problems.is_empty() {
                true => self.checked.remove(&path),
                false => self.checked.insert(path.clone(), problems),
            };
            self.remerge(&path);
        }
    }
}

/// Подходит ли файл `path` проверке `check`: она включена, а расширение - из её списка.
fn fits(check: &Check, path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());

    check.enabled
        && (check.extensions.is_empty()
            || extension
                .is_some_and(|extension| check.extensions.iter().any(|known| known == extension)))
}

/// Файлы области проверки: изменённые и новые в git либо все отслеживаемые и новые (`whole`).
/// Без git - пусто: тогда проверяются только правленые вкладки.
fn scope(root: &Path, whole: bool) -> Vec<PathBuf> {
    let output = |arguments: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(arguments)
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| output.stdout)
            .unwrap_or_default()
    };
    let listed = match whole {
        true => output(&["ls-files", "-co", "--exclude-standard", "-z"]),
        false => {
            let mut changed = output(&["diff", "--name-only", "-z", "HEAD"]);
            changed.extend(output(&["ls-files", "-o", "--exclude-standard", "-z"]));
            changed
        }
    };

    listed
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| root.join(String::from_utf8_lossy(path).as_ref()))
        .filter(|path| path.is_file())
        // Копия правленого текста, попавшая в список во время проверки, - не файл проекта.
        .filter(|path| {
            !(path.file_name()).is_some_and(|name| name.to_string_lossy().starts_with(COPY))
        })
        .collect()
}

/// Прогоняет проверки по файлам `targets`: правленые - по копии текста во временном каталоге.
/// Каждому проверенному файлу - его замечания (пустой список - замечаний нет).
/// `lines_only` - замечания остаются только к строкам, изменённым от `HEAD` (новый файл - весь).
fn inspect(
    root: &Path,
    checks: &[Check],
    targets: Vec<Target>,
    lines_only: bool,
) -> Vec<(PathBuf, Vec<Problem>)> {
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    // Копия правленого текста лежит под тем же именем, что файл: проверки смотрят на имя.
    let mut copies: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut texts: HashMap<PathBuf, String> = HashMap::new();
    let mut files = Vec::new();
    for (index, target) in targets.into_iter().enumerate() {
        let text = match &target.text {
            Some(snapshot) => {
                let mut bytes = Vec::new();
                // Запись в память не отказывает.
                let _ = snapshot.write_to(&mut bytes);
                String::from_utf8_lossy(&bytes).into_owned()
            }
            None => fs::read_to_string(&target.path).unwrap_or_default(),
        };
        let checked = match target.text.is_some() {
            // Копия - рядом с файлом: проверки ищут окружение файла (`vendor`, git) вверх
            // по каталогам от него.
            true => {
                let name = target
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                let copy = target
                    .path
                    .with_file_name(format!("{COPY}{run}-{index}-{name}"));
                if fs::write(&copy, &text).is_err() {
                    continue;
                }
                copies.insert(copy.clone(), target.path.clone());
                copy
            }
            false => target.path.clone(),
        };
        texts.insert(target.path.clone(), text);
        files.push((checked, target.path));
    }
    let mut found: HashMap<PathBuf, Vec<Problem>> = files
        .iter()
        .map(|(_, real)| (real.clone(), Vec::new()))
        .collect();
    let mut changed: HashMap<PathBuf, Option<std::collections::HashSet<usize>>> = HashMap::new();
    for check in checks.iter().filter(|check| check.enabled) {
        let mine: Vec<&(PathBuf, PathBuf)> =
            files.iter().filter(|(_, real)| fits(check, real)).collect();
        for batch in mine.chunks(BATCH) {
            let paths: Vec<&Path> = batch.iter().map(|(checked, _)| checked.as_path()).collect();
            for (file, line, message) in run_check(root, check, &paths) {
                let file = copies.get(&file).cloned().unwrap_or(file);
                let Some(list) = found.get_mut(&file) else {
                    continue;
                };
                let text = texts.get(&file).map(String::as_str).unwrap_or_default();
                if lines_only {
                    let lines = changed
                        .entry(file.clone())
                        .or_insert_with(|| changed_lines(root, &file, text));
                    if lines.as_ref().is_some_and(|lines| !lines.contains(&line)) {
                        continue;
                    }
                }
                let from = text.lines().nth(line).map_or(0, |source| {
                    source
                        .chars()
                        .take_while(|sign| sign.is_whitespace())
                        .count()
                });
                list.push(Problem::noted(&check.name, line, from, &message));
            }
        }
    }
    // Копии больше не нужны.
    for copy in copies.keys() {
        let _ = fs::remove_file(copy);
    }

    found.into_iter().collect()
}

/// Строки (от нуля) текста `text` файла `file`, изменённые или добавленные от его версии в
/// `HEAD`; `None` - файла нет в `HEAD` или git нет: тогда весь файл новый. Файл из
/// `.gitignore` не свой: изменённых строк у него нет.
fn changed_lines(root: &Path, file: &Path, text: &str) -> Option<std::collections::HashSet<usize>> {
    let relative = file.strip_prefix(root).ok()?;
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .stderr(Stdio::null())
            .output()
            .ok()
    };
    let relative = relative.to_string_lossy();
    // `./` - путь от каталога проекта, а не от корня репозитория.
    let head =
        git(&["show", &format!("HEAD:./{relative}")]).filter(|output| output.status.success());
    let Some(head) = head else {
        let ignored = git(&["check-ignore", "-q", "--", &relative])
            .is_some_and(|output| output.status.success());

        return ignored.then(std::collections::HashSet::new);
    };
    let place = std::env::temp_dir().join(format!(
        "pepe-diff-{}-{}",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&place).ok()?;
    let (before, after) = (place.join("before"), place.join("after"));
    fs::write(&before, &head.stdout).ok()?;
    fs::write(&after, text).ok()?;
    let diff = Command::new("git")
        .args(["diff", "--no-index", "-U0", "--no-color"])
        .arg(&before)
        .arg(&after)
        .stderr(Stdio::null())
        .output()
        .ok();
    let _ = fs::remove_dir_all(&place);
    let diff = String::from_utf8_lossy(&diff?.stdout).into_owned();

    Some(added(&diff))
}

/// Строки (от нуля), добавленные или изменённые по заголовкам кусков `@@ -a,b +c,d @@`.
fn added(diff: &str) -> std::collections::HashSet<usize> {
    let mut lines = std::collections::HashSet::new();
    for header in diff.lines().filter(|line| line.starts_with("@@")) {
        let Some(new) = header.split_whitespace().find(|part| part.starts_with('+')) else {
            continue;
        };
        let (start, count) = match new[1..].split_once(',') {
            Some((start, count)) => (start.parse().unwrap_or(0), count.parse().unwrap_or(0)),
            None => (new[1..].parse().unwrap_or(0), 1),
        };
        lines.extend((start..start + count).map(|line: usize| line - 1));
    }

    lines
}

/// Запускает проверку `check` по файлам `paths` и читает её замечания: файл, строка (от нуля)
/// и сообщение. Команда идёт через `sh -c` с пониженным приоритетом в каталоге проекта.
fn run_check(root: &Path, check: &Check, paths: &[&Path]) -> Vec<(PathBuf, usize, String)> {
    let quoted: Vec<String> = paths
        .iter()
        .map(|path| format!("'{}'", path.display().to_string().replace('\'', "'\\''")))
        .collect();
    let files = quoted.join(" ");
    let home = std::env::var("HOME").unwrap_or_default();
    let command = check.command.replace("~/", &format!("{home}/"));
    let command = match command.contains("{files}") {
        true => command.replace("{files}", &files),
        false => format!("{command} {files}"),
    };
    let output = Command::new("nice")
        .args(["-n", "10", "sh", "-c", &command])
        .current_dir(root)
        .stdin(Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = [output.stdout, output.stderr].concat();

    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| parse(root, line))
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
    fn ignored_file_has_no_changed_lines_and_new_file_is_whole() {
        let root = std::env::temp_dir().join(format!("pepe-ignored-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| {
            let done = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "{args:?}");
        };
        git(&["init", "-q"]);
        fs::write(root.join(".gitignore"), "ignored.php\n").unwrap();
        fs::write(root.join("ignored.php"), "a\n").unwrap();
        fs::write(root.join("new.php"), "a\n").unwrap();
        assert_eq!(
            changed_lines(&root, &root.join("ignored.php"), "a\n"),
            Some(Default::default())
        );
        assert_eq!(changed_lines(&root, &root.join("new.php"), "a\n"), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn added_lines_come_from_hunk_headers() {
        let diff = "@@ -3,0 +4,2 @@\n+a\n+b\n@@ -10 +12 @@\n-x\n+y\n@@ -20,3 +23,0 @@\n";
        let mut lines: Vec<usize> = added(diff).into_iter().collect();
        lines.sort();
        assert_eq!(lines, [3, 4, 11]);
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

    #[test]
    fn command_output_becomes_problems_of_the_real_file() {
        let root = std::env::temp_dir().join(format!("pepe-check-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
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
        let text = Some(editor.snapshot());
        let found = inspect(
            &root,
            &[check],
            vec![Target {
                path: file.clone(),
                text,
            }],
            false,
        );
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, file);
        assert_eq!(found[0].1, vec![Problem::noted("тест", 1, 4, "плохо")]);
    }
}
