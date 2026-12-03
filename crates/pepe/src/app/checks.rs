//! Свои проверки кода из настроек: команды, которые выводят замечания строками
//! `файл:строка: сообщение`. Показанный файл проверяется по ходу набора (копия несохранённого
//! текста), остальные - изменённые в git или весь проект - в фоне.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use pepe_core::Snapshot;

use super::{App, Event, problems::Problem};
use crate::settings::Check;

/// Начало имени копии правленого текста рядом с файлом: слежка за диском её пропускает.
pub const COPY: &str = ".pepe-check-";
/// Пауза после правки, после которой показанный файл проверяется.
const SETTLE: Duration = Duration::from_millis(800);
/// Срок одной команды проверки.
const LIMIT: Duration = Duration::from_secs(120);
/// Сколько файлов уходит одной команде проверки.
const BATCH: usize = 100;
static RUNS: AtomicU64 = AtomicU64::new(0);

/// Что проверить: файл и, если в редакторе он правлен, его текст.
pub struct Target {
    pub path: PathBuf,
    pub text: Option<Snapshot>,
}

/// Задание рабочему потоку проверок.
pub(super) struct Job {
    root: PathBuf,
    checks: Vec<Check>,
    targets: Vec<Target>,
    /// Проверка всей области: её итог снимает замечания с выпавших файлов.
    whole: bool,
    lines_only: bool,
    generation: u64,
}

/// Итог проверки: замечания файлов, у которых они есть, множество всех проверенных файлов,
/// проверка ли это всей области и номер поколения.
pub struct Checked {
    pub found: Vec<(PathBuf, Vec<Problem>)>,
    pub checked: HashSet<PathBuf>,
    pub whole: bool,
    pub generation: u64,
}

impl App {
    /// Текст вкладки `index` изменился или она открыта: проверка пойдёт, когда набор затихнет.
    pub(super) fn check_soon(&mut self, index: usize) {
        let Some(editor) = self.tabs.get(index) else {
            return;
        };
        let path = editor.buffer().path();
        if !self.settings.checks.iter().any(|check| fits(check, path)) {
            return;
        }
        // Срок отодвигается с каждой правкой; наступит - его заберёт цикл событий.
        self.checks.check_at = Some((std::time::Instant::now() + SETTLE, path.to_owned()));
    }

    /// Набор затих: файл проверяется, правленый - по копии текста из редактора.
    pub(super) fn check_due(&mut self, path: PathBuf) {
        let Some(index) = self.tab_of(&path) else {
            return;
        };
        let editor = &self.tabs[index];
        let text = editor.is_dirty().then(|| editor.buffer().snapshot());
        self.run_checks(vec![Target { path, text }], false);
    }

    /// Проверяет файлы области из настроек: изменённые в git (без git - правленые вкладки) или
    /// весь проект; правленые вкладки - по тексту из редактора. Файлы, которые выпали из
    /// области, теряют замечания.
    pub(super) fn check_scope(&mut self) {
        if self.settings.checks.is_empty() || !self.has_project() {
            return;
        }
        let dirty: Vec<Target> = (self.tabs.iter())
            .filter(|editor| editor.is_dirty())
            .map(|editor| Target {
                path: editor.buffer().path().to_owned(),
                text: Some(editor.buffer().snapshot()),
            })
            .collect();
        self.run_checks(dirty, true);
    }

    /// Ставит проверку файлов `targets` (при `whole` - ещё и всей области) в очередь рабочего
    /// потока; итог приходит событием `Checked`.
    pub(super) fn run_checks(&mut self, targets: Vec<Target>, whole: bool) {
        self.checks.check_generation += 1;
        let job = Job {
            root: self.tree.root().to_owned(),
            checks: self.settings.checks.clone(),
            targets,
            whole,
            lines_only: !self.settings.whole_project,
            generation: self.checks.check_generation,
        };
        let proxy = self.proxy.clone();
        let queue = self.checks.check_queue.get_or_insert_with(|| worker(proxy));
        let _ = queue.send(job);
    }

    /// Замечания проверок пришли: у каждого проверенного файла они заменяют прежние, если
    /// этот итог не старше уже показанного для файла. Итог проверки всей области снимает
    /// замечания с файлов, которые из неё выпали, кроме открытых во вкладках.
    pub(super) fn checked(&mut self, checked: Checked) {
        let Checked {
            found,
            checked,
            whole,
            generation,
        } = checked;
        let mut found: HashMap<PathBuf, Vec<Problem>> = found.into_iter().collect();
        let fresh = |known: &HashMap<PathBuf, u64>, path: &PathBuf| {
            known.get(path).is_none_or(|&seen| seen <= generation)
        };
        let mut touched = Vec::new();
        if whole {
            let gone: Vec<PathBuf> = (self.checks.checked.keys())
                .filter(|path| !checked.contains(*path) && self.tab_of(path).is_none())
                .filter(|path| fresh(&self.checks.check_seen, path))
                .cloned()
                .collect();
            for path in gone {
                self.checks.checked.remove(&path);
                touched.push(path);
            }
        }
        for path in checked {
            if !fresh(&self.checks.check_seen, &path) {
                continue;
            }
            self.checks.check_seen.insert(path.clone(), generation);
            let problems = found.remove(&path).unwrap_or_default();
            if self
                .checks
                .checked
                .get(&path)
                .map_or(&[][..], Vec::as_slice)
                == problems.as_slice()
            {
                continue;
            }
            match problems.is_empty() {
                true => self.checks.checked.remove(&path),
                false => self.checks.checked.insert(path.clone(), problems),
            };
            touched.push(path);
        }
        for path in touched {
            self.remerge(&path);
        }
    }
}

/// Рабочий поток проверок: задания, накопившиеся за прогон прошлого, сливаются - последняя
/// проверка области заменяет прежние, проверки файлов объединяются по пути (свежий текст).
fn worker(proxy: winit::event_loop::EventLoopProxy<Event>) -> Sender<Job> {
    let (jobs, queue) = mpsc::channel::<Job>();
    thread::spawn(move || {
        while let Ok(first) = queue.recv() {
            let mut scope: Option<Job> = None;
            let mut files: Option<Job> = None;
            for job in std::iter::once(first).chain(queue.try_iter()) {
                let slot = if job.whole { &mut scope } else { &mut files };
                match slot {
                    Some(known) => {
                        let mut merged: HashMap<PathBuf, Target> = (known.targets.drain(..))
                            .map(|target| (target.path.clone(), target))
                            .collect();
                        let Job {
                            root,
                            checks,
                            targets,
                            whole,
                            lines_only,
                            generation,
                        } = job;
                        merged.extend(
                            targets
                                .into_iter()
                                .map(|target| (target.path.clone(), target)),
                        );
                        *known = Job {
                            root,
                            checks,
                            targets: merged.into_values().collect(),
                            whole,
                            lines_only,
                            generation,
                        };
                    }
                    None => *slot = Some(job),
                }
            }
            for job in scope.into_iter().chain(files) {
                let checked = inspect_job(job);
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy.send_event(Event::Checked(checked)).is_err() {
                    return;
                }
            }
        }
    });

    jobs
}

/// Прогоняет задание: файлы области (у проверки всей области) и файлы задания.
fn inspect_job(job: Job) -> Checked {
    let Job {
        root,
        checks,
        mut targets,
        whole,
        lines_only,
        generation,
    } = job;
    if whole {
        let given: HashSet<PathBuf> = targets.iter().map(|target| target.path.clone()).collect();
        let listed = scope(&root, !lines_only)
            .into_iter()
            .filter(|path| !given.contains(path));
        targets.extend(listed.map(|path| Target { path, text: None }));
    }
    let (found, checked) = inspect(&root, &checks, targets, lines_only);

    Checked {
        found,
        checked,
        whole,
        generation,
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

/// Прогоняет проверки по файлам `targets`, подходящим хотя бы одной: правленые - по копии
/// текста рядом с файлом. Возвращает замечания файлов, у которых они есть, и все проверенные
/// файлы. Текст файла читается, только когда к нему есть замечание. `lines_only` - замечания
/// остаются только к строкам, изменённым от `HEAD` (новый файл - весь).
fn inspect(
    root: &Path,
    checks: &[Check],
    targets: Vec<Target>,
    lines_only: bool,
) -> (Vec<(PathBuf, Vec<Problem>)>, HashSet<PathBuf>) {
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    let wanted = |path: &Path| checks.iter().any(|check| fits(check, path));
    let mut copies: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut texts: HashMap<PathBuf, String> = HashMap::new();
    let mut files = Vec::new();
    for (index, target) in targets.into_iter().enumerate() {
        // Файл, удалённый с диска после события, не проверяется.
        if !wanted(&target.path) || target.text.is_none() && !target.path.is_file() {
            continue;
        }
        let checked = match &target.text {
            // Копия - рядом с файлом и кончается его именем: проверки ищут окружение файла
            // (`vendor`, git) вверх по каталогам и смотрят на имя.
            Some(snapshot) => {
                let mut bytes = Vec::new();
                // Запись в память не отказывает.
                let _ = snapshot.write_to(&mut bytes);
                let text = String::from_utf8_lossy(&bytes).into_owned();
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
    for check in checks.iter().filter(|check| check.enabled) {
        let mine: Vec<&(PathBuf, PathBuf)> =
            files.iter().filter(|(_, real)| fits(check, real)).collect();
        for batch in mine.chunks(BATCH) {
            let paths: Vec<&Path> = batch.iter().map(|(checked, _)| checked.as_path()).collect();
            for (file, line, message) in run_check(root, check, &paths) {
                let file = copies.get(&file).cloned().unwrap_or(file);
                if !checked.contains(&file) {
                    continue;
                }
                let text = texts
                    .entry(file.clone())
                    .or_insert_with(|| fs::read_to_string(&file).unwrap_or_default());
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
                let problem = Problem::noted(&check.name, line, from, &message);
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

/// Строки (от нуля) текста `text` файла `file`, изменённые или добавленные от его версии в
/// `HEAD`; `None` - файла нет в `HEAD` или git нет: тогда весь файл новый. Файл из
/// `.gitignore` не свой: изменённых строк у него нет.
fn changed_lines(root: &Path, file: &Path, text: &str) -> Option<HashSet<usize>> {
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

        return ignored.then(HashSet::new);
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
fn added(diff: &str) -> HashSet<usize> {
    let mut lines = HashSet::new();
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
    // Зависшая проверка убивается по сроку вместе с тем, что запустила.
    let arguments = ["-n", "10", "sh", "-c", &command];
    let Ok(ran) = crate::process::run("nice", &arguments, Some(root), None, LIMIT) else {
        return Vec::new();
    };

    (ran.said.lines().chain(ran.failed.lines()))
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

/// Замечания: от серверов и своих проверок, сведённые, подчёркнутые, и очередь проверок.
#[derive(Default)]
pub(super) struct Checks {
    /// Ошибки и предупреждения по файлам для показа: от языковых серверов (`served`) и своих
    /// проверок (`checked`) вместе.
    pub(super) problems: HashMap<PathBuf, Vec<super::problems::Problem>>,
    pub(super) served: HashMap<PathBuf, Vec<super::problems::Problem>>,
    pub(super) checked: HashMap<PathBuf, Vec<super::problems::Problem>>,
    /// Очередь рабочего потока своих проверок, номер последнего задания и номер задания,
    /// чей итог показан для файла: старый итог не затирает свежий.
    pub(super) check_queue: Option<std::sync::mpsc::Sender<Job>>,
    /// Подчёркивания ошибок по файлам и файлы с ошибками: считаются, когда ошибки меняются,
    /// а не на каждом кадре.
    pub(super) underlined: HashMap<PathBuf, super::problems::Underlines>,
    /// Последние фразы дополнения: файл, ревизия, строка и набранное - и найденное.
    pub(super) phrased: Option<super::complete::Phrased>,
    pub(super) broken: Arc<Vec<PathBuf>>,
    pub(super) check_generation: u64,
    pub(super) check_seen: HashMap<PathBuf, u64>,
    /// Номер ожидания проверки показанного файла после правки.
    /// Срок проверки показанного файла после затихшего набора.
    pub(super) check_at: Option<(Instant, PathBuf)>,
    pub(super) tip: Option<Tip>,
}

/// Текст замечаний под указателем.
pub(super) struct Tip {
    /// Точка окна, у которой он всплывает.
    pub(super) at: (f64, f64),
    pub(super) text: String,
    /// Среди замечаний есть ошибка: текст красный.
    pub(super) error: bool,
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
        // Файл не своего расширения не проверяется и не читается.
        let other = root.join("notes.txt");
        let targets = vec![
            Target {
                path: file.clone(),
                text,
            },
            Target {
                path: other.clone(),
                text: None,
            },
        ];
        let (found, checked) = inspect(&root, &[check], targets, false);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, file);
        assert_eq!(found[0].1, vec![Problem::noted("тест", 1, 4, "плохо")]);
        assert_eq!(checked, HashSet::from([file]));
    }
}
