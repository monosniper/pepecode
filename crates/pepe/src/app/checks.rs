//! Свои проверки кода из настроек: команды, которые выводят замечания строками
//! `файл:строка: сообщение`. Показанный файл проверяется по ходу набора (копия несохранённого
//! текста), остальные - изменённые в git или весь проект - в фоне.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use pepe_core::Snapshot;

use super::{App, Event, Proxy, problems::Problem};
use crate::{
    process::{self, LOCAL},
    settings::Check,
};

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
        self.checks
            .soon(&self.settings.checks, path, Instant::now());
    }

    /// Набор в файлах `paths` затих: они проверяются одним заданием, правленые - по копии
    /// текста из редактора.
    pub(super) fn check_due(&mut self, paths: Vec<PathBuf>) {
        let targets: Vec<Target> = (paths.into_iter())
            .filter_map(|path| {
                let editor = &self.tabs[self.tab_of(&path)?];
                let text = editor.is_dirty().then(|| editor.buffer().snapshot());
                Some(Target { path, text })
            })
            .collect();
        if !targets.is_empty() {
            self.run_checks(targets, false);
        }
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
        self.checks.generation += 1;
        let job = Job {
            root: self.tree.root().to_owned(),
            checks: self.settings.checks.clone(),
            targets,
            whole,
            lines_only: !self.settings.whole_project,
            generation: self.checks.generation,
        };
        let proxy = self.proxy.clone();
        let queue = self.checks.queue.get_or_insert_with(|| worker(proxy));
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
                .filter(|path| fresh(&self.checks.seen, path))
                .cloned()
                .collect();
            for path in gone {
                self.checks.checked.remove(&path);
                touched.push(path);
            }
            // Выпавшие из области файлы забываются, кроме открытых и проверенных позже.
            let open: HashSet<&Path> = (self.tabs.iter())
                .map(|editor| editor.buffer().path())
                .collect();
            (self.checks.seen).retain(|path, &mut seen| {
                seen > generation || checked.contains(path) || open.contains(path.as_path())
            });
        }
        for path in checked {
            if !fresh(&self.checks.seen, &path) {
                continue;
            }
            self.checks.seen.insert(path.clone(), generation);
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
        self.remerge_many(touched.iter().map(PathBuf::as_path));
    }
}

/// Сливает задания по порядку прихода, отдельно проверки области и проверки файлов: цели
/// объединяются по пути (текст - из свежего задания), прочее берётся из последнего задания.
/// Итог - проверка области и проверка файлов.
fn coalesce(jobs: impl Iterator<Item = Job>) -> (Option<Job>, Option<Job>) {
    let (mut scope, mut files): (Option<Job>, Option<Job>) = (None, None);
    for job in jobs {
        let slot = if job.whole { &mut scope } else { &mut files };
        let Some(known) = slot.take() else {
            *slot = Some(job);
            continue;
        };
        let mut merged: HashMap<PathBuf, Target> = (known.targets.into_iter())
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
        merged.extend((targets.into_iter()).map(|target| (target.path.clone(), target)));
        *slot = Some(Job {
            root,
            checks,
            targets: merged.into_values().collect(),
            whole,
            lines_only,
            generation,
        });
    }

    (scope, files)
}

/// Рабочий поток проверок: задания, накопившиеся за прогон прошлого, сливаются (`coalesce`).
fn worker(proxy: Proxy) -> Sender<Job> {
    let (jobs, queue) = mpsc::channel::<Job>();
    thread::spawn(move || {
        while let Ok(first) = queue.recv() {
            let (scope, files) = coalesce(std::iter::once(first).chain(queue.try_iter()));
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
    let output =
        |arguments: &[&str]| crate::git::output(root, arguments, LOCAL).unwrap_or_default();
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
        .map(|path| root.join(OsStr::from_bytes(path)))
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
    // Отступ каждой строки файла в символах: считается раз на файл, а не на замечание.
    let mut indents: HashMap<PathBuf, Vec<usize>> = HashMap::new();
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
                let indents = indents.entry(file.clone()).or_insert_with(|| {
                    let indent = |source: &str| {
                        (source.chars())
                            .take_while(|sign| sign.is_whitespace())
                            .count()
                    };
                    (crate::syntax::lines(text.as_bytes()))
                        .map(|range| indent(&text[range]))
                        .collect()
                });
                let from = indents.get(line).copied().unwrap_or(0);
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
    let relative = relative.to_string_lossy();
    // `./` - путь от каталога проекта, а не от корня репозитория.
    let show = ["show", &format!("HEAD:./{relative}")];
    let Ok(head) = crate::git::output(root, &show, LOCAL) else {
        let ignore = ["check-ignore", "-q", "--", &relative];
        let ignored =
            process::run("git", &ignore, Some(root), None, LOCAL).is_ok_and(|ran| ran.success);

        return ignored.then(HashSet::new);
    };
    let place = std::env::temp_dir().join(format!(
        "pepe-diff-{}-{}",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&place).ok()?;
    let (before, after) = (place.join("before"), place.join("after"));
    fs::write(&before, &head).ok()?;
    fs::write(&after, text).ok()?;
    let diff = ["diff", "--no-index", "-U0", "--no-color", "--"];
    let diff: Vec<&OsStr> = diff
        .iter()
        .map(OsStr::new)
        .chain([before.as_os_str(), after.as_os_str()])
        .collect();
    // Различия - код выхода 1, вывод тот же.
    let diff = process::run("git", &diff, None, None, LOCAL);
    let _ = fs::remove_dir_all(&place);
    let diff = diff.ok()?.said;

    Some(crate::git::changed(&diff).into_iter().collect())
}

/// Запускает проверку `check` по файлам `paths` и читает её замечания: файл, строка (от нуля)
/// и сообщение. Команда идёт через `sh -c` с пониженным приоритетом в каталоге проекта.
fn run_check(root: &Path, check: &Check, paths: &[&Path]) -> Vec<(PathBuf, usize, String)> {
    let quoted: Vec<String> = paths
        .iter()
        .map(|path| format!("'{}'", path.display().to_string().replace('\'', "'\\''")))
        .collect();
    let files = quoted.join(" ");
    let home = crate::dirs::home().unwrap_or_default();
    let command = crate::settings::expand_home(&check.command, &home);
    let command = match command.contains("{files}") {
        true => command.replace("{files}", &files),
        false => format!("{command} {files}"),
    };
    // Зависшая проверка убивается по сроку вместе с тем, что запустила.
    let arguments = ["-n", "10", "sh", "-c", &command];
    let Ok(ran) = process::run("nice", &arguments, Some(root), None, LIMIT) else {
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
    pub(super) problems: HashMap<PathBuf, Vec<Problem>>,
    /// Ошибки от языковых серверов по номеру запуска сервера.
    pub(super) served: HashMap<u64, HashMap<PathBuf, Vec<Problem>>>,
    pub(super) checked: HashMap<PathBuf, Vec<Problem>>,
    /// Очередь рабочего потока своих проверок.
    pub(super) queue: Option<Sender<Job>>,
    /// Подчёркивания ошибок открытых вкладок: считаются, когда ошибки меняются, а не на
    /// каждом кадре.
    pub(super) underlined: HashMap<PathBuf, (super::problems::Underlines, super::problems::Starts)>,
    /// Файлы с ошибками (не только предупреждениями) по порядку путей: для отметок у вкладок
    /// и в дереве.
    pub(super) broken: Arc<Vec<PathBuf>>,
    /// Номер последнего задания и номер задания, чей итог показан для файла: старый итог не
    /// затирает свежий.
    pub(super) generation: u64,
    pub(super) seen: HashMap<PathBuf, u64>,
    /// Сроки проверки правленых файлов после затихшего набора.
    pub(super) due: HashMap<PathBuf, Instant>,
    pub(super) tip: Option<Tip>,
}

impl Checks {
    /// Отодвигает срок проверки файла `path` с каждой правкой, если его берёт хоть одна
    /// проверка; наступивший срок заберёт `ripe`.
    pub(super) fn soon(&mut self, checks: &[Check], path: &Path, now: Instant) {
        if checks.iter().any(|check| fits(check, path)) {
            self.due.insert(path.to_owned(), now + SETTLE);
        }
    }

    /// Забирает файлы с наступившим сроком; возвращает их и ближайший оставшийся срок.
    pub(super) fn ripe(&mut self, now: Instant) -> (Vec<PathBuf>, Option<Instant>) {
        let ripe: Vec<PathBuf> = (self.due.iter())
            .filter(|&(_, &at)| at <= now)
            .map(|(path, _)| path.clone())
            .collect();
        ripe.iter().for_each(|path| {
            self.due.remove(path);
        });

        (ripe, self.due.values().min().copied())
    }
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
    use std::process::Command;

    use super::*;

    #[test]
    fn whole_check_forgets_files_out_of_scope() {
        let (mut app, _events) = crate::app::tests::headless();
        let (kept, gone, later) = (
            PathBuf::from("/p/kept.php"),
            PathBuf::from("/p/gone.php"),
            PathBuf::from("/p/later.php"),
        );
        app.checks
            .seen
            .extend([(gone.clone(), 1), (later.clone(), 5)]);
        app.checked(Checked {
            found: Vec::new(),
            checked: HashSet::from([kept.clone()]),
            whole: true,
            generation: 3,
        });
        assert_eq!(app.checks.seen, HashMap::from([(kept, 3), (later, 5)]));
    }

    #[test]
    fn each_edited_file_keeps_its_own_due_time() {
        let check = Check {
            name: "yaml".into(),
            command: String::new(),
            extensions: vec!["yml".into()],
            enabled: true,
        };
        let mut checks = Checks::default();
        let start = Instant::now();
        checks.soon(std::slice::from_ref(&check), Path::new("/p/a.yml"), start);
        checks.soon(&[check], Path::new("/p/b.yml"), start + SETTLE / 2);
        checks.soon(&[], Path::new("/p/c.yml"), start);
        assert_eq!(checks.due.len(), 2);
        let (ripe, next) = checks.ripe(start + SETTLE);
        assert_eq!(ripe, [PathBuf::from("/p/a.yml")]);
        assert_eq!(next, Some(start + SETTLE + SETTLE / 2));
        let (ripe, next) = checks.ripe(start + SETTLE * 2);
        assert_eq!((ripe.len(), next), (1, None));
    }

    #[test]
    fn queued_jobs_merge_by_kind_and_path() {
        let job = |whole, generation, paths: &[&str]| Job {
            root: PathBuf::from("/p"),
            checks: Vec::new(),
            targets: (paths.iter())
                .map(|path| Target {
                    path: PathBuf::from(path),
                    text: None,
                })
                .collect(),
            whole,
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
        let paths = |job: &Job| {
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
    fn changed_scope_of_a_subfolder_project_is_its_own_files() {
        let repo = std::env::temp_dir().join(format!("pepe-scope-{}", std::process::id()));
        let (project, other) = (repo.join("sub"), repo.join("other"));
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&other).unwrap();
        let git = |args: &[&str]| {
            let done = Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c"])
                .arg("commit.gpgsign=false")
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "{args:?}");
        };
        git(&["init", "-q"]);
        fs::write(project.join("a.php"), "a\n").unwrap();
        fs::write(other.join("a.php"), "a\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "a"]);
        fs::write(project.join("a.php"), "b\n").unwrap();
        fs::write(other.join("a.php"), "b\n").unwrap();
        assert_eq!(scope(&project, false), [project.join("a.php")]);
        let _ = fs::remove_dir_all(&repo);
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
