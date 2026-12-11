//! Свои проверки кода из настроек: команды, которые выводят замечания строками
//! `файл:строка: сообщение`. Показанный файл проверяется по ходу набора (копия несохранённого
//! текста), остальные - изменённые в git или весь проект - в фоне: очередь заданий, одно
//! задание за раз; накопившиеся за прогон прошлого сливаются.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::Snapshot;

use crate::app::{Cx, Fx};
use crate::lang::diag::{
    Diag,
    msg::{COPY, CheckResults, DiagMsg, Problem},
};
use crate::{
    config::settings::Check,
    infra::process::{self, LOCAL},
};

/// Пауза после правки, после которой показанный файл проверяется.
const EDIT_PAUSE: Duration = Duration::from_millis(800);
/// Срок одной команды проверки.
const LIMIT: Duration = Duration::from_secs(120);
/// Сколько файлов уходит одной команде проверки.
const BATCH: usize = 100;
/// Поток проверок в трассе.
const CHECKS_THREAD: &str = "проверки";

/// Что проверить: файл и, если в редакторе он правлен, его текст.
#[derive(Debug)]
pub(super) struct Target {
    pub(super) path: PathBuf,
    pub(super) text: Option<Snapshot>,
}

/// Задание потоку проверок.
#[derive(Debug)]
pub(super) struct Job {
    root: PathBuf,
    checks: Vec<Check>,
    targets: Vec<Target>,
    /// Проверка всей области: её итог снимает замечания с выпавших файлов.
    whole: bool,
    lines_only: bool,
    /// Номер задания: по нему итог не затирает свежий, им же названы копии и временные файлы.
    generation: u64,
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

/// Прогоняет задание: файлы области (у проверки всей области) и файлы задания.
fn inspect_job(job: Job) -> CheckResults {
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
    let (found, checked) = inspect(&root, &checks, targets, (lines_only, generation));

    CheckResults {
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
        |arguments: &[&str]| crate::vcs::git::output(root, arguments, LOCAL).unwrap_or_default();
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
            !(path.file_name()).is_some_and(|name| name.to_string_lossy().starts_with(COPY))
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
    targets: Vec<Target>,
    (lines_only, run): (bool, u64),
) -> (Vec<(PathBuf, Vec<Problem>)>, HashSet<PathBuf>) {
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
                let text = snapshot.text();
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
/// `.gitignore` не свой: изменённых строк у него нет. `tag` - своё имя временных файлов.
fn changed_lines(root: &Path, file: &Path, text: &str, tag: &str) -> Option<HashSet<usize>> {
    let relative = file.strip_prefix(root).ok()?;
    let relative = relative.to_string_lossy();
    // `./` - путь от каталога проекта, а не от корня репозитория.
    let show = ["show", &format!("HEAD:./{relative}")];
    let Ok(head) = crate::vcs::git::output(root, &show, LOCAL) else {
        let ignore = ["check-ignore", "-q", "--", &relative];
        let ignored =
            process::run("git", &ignore, Some(root), None, LOCAL).is_ok_and(|ran| ran.success);

        return ignored.then(HashSet::new);
    };
    let place = std::env::temp_dir().join(format!("pepe-diff-{}-{tag}", std::process::id()));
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
    let diff = diff.ok()?.output;

    let count = crate::lang::syntax::lines(text.as_bytes()).count();

    Some(crate::vcs::git::touched(&diff, count).into_iter().collect())
}

/// Запускает проверку `check` по файлам `paths` и читает её замечания: файл, строка (от нуля)
/// и сообщение. Команда идёт через `sh -c` с пониженным приоритетом в каталоге проекта.
fn run_check(root: &Path, check: &Check, paths: &[&Path]) -> Vec<(PathBuf, usize, String)> {
    let quoted: Vec<String> = paths
        .iter()
        .map(|path| format!("'{}'", path.display().to_string().replace('\'', "'\\''")))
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
    let Ok(ran) = process::run(&command[0], &command[1..], Some(root), None, LIMIT) else {
        return Vec::new();
    };

    (ran.output.lines().chain(ran.failed.lines()))
        .filter_map(|line| parse(root, line))
        .take(crate::lang::diag::msg::PROBLEMS)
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

/// Свои проверки: очередь, итоги по файлам и сроки проверки правленых файлов.
#[derive(Debug, Default)]
pub(crate) struct Checks {
    pub(crate) checked: HashMap<PathBuf, Vec<Problem>>,
    /// Задания, ждущие потока проверок, и идёт ли задание.
    queue: Vec<Job>,
    running: bool,
    /// Номер последнего задания и номер задания, чей итог показан для файла: старый итог не
    /// затирает свежий.
    generation: u64,
    seen: HashMap<PathBuf, u64>,
    /// Последнее задание до смены проекта или проверок: итоги его и прежних отбрасываются.
    since: u64,
    /// Сроки проверки правленых файлов после затихшего набора.
    pub(super) due: HashMap<PathBuf, Instant>,
}

impl Diag {
    /// Текст файла `path` правят: его проверка - после затихшего набора, если её берёт хоть
    /// одна проверка `checks`.
    pub(super) fn check_soon(&mut self, checks: &[Check], path: &Path, now: Instant) {
        self.checks.soon(checks, path, now);
    }

    /// Проект или проверки сменились: замечания своих проверок, отметки проверенного и очередь
    /// забываются, итоги прежних заданий отбрасываются.
    pub(super) fn forget_checks(&mut self) {
        let checks = &mut self.checks;
        checks.checked.clear();
        checks.seen.clear();
        checks.queue.clear();
        (checks.running, checks.since) = (false, checks.generation);
    }

    /// Ставит проверку файлов `targets` (при `whole` - ещё и всей области) проекта `Cx.root`
    /// проверками из настроек в очередь потока; итог приходит сообщением `Checked`.
    pub(super) fn run_checks(
        &mut self,
        (targets, whole): (Vec<Target>, bool),
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let Some(root) = cx.root.as_deref() else {
            return;
        };
        self.checks.generation += 1;
        self.checks.queue.push(Job {
            root: root.to_owned(),
            checks: cx.settings.checks.clone(),
            targets,
            whole,
            lines_only: !cx.settings.whole_project,
            generation: self.checks.generation,
        });
        self.next_check(fx);
    }

    /// Поток свободен - ему задание: накопившиеся сливаются, проверка области - первой.
    pub(super) fn next_check(&mut self, fx: &mut Fx<Self>) {
        if self.checks.running {
            return;
        }
        let (scope, files) = coalesce(self.checks.queue.drain(..));
        let (job, rest) = match scope {
            Some(scope) => (scope, files),
            None => match files {
                Some(files) => (files, None),
                None => return,
            },
        };
        self.checks.queue.extend(rest);
        self.checks.running = true;
        let generation = job.generation;
        let job = move || DiagMsg::Checked(inspect_job(job));
        let lost = CheckResults {
            generation,
            ..CheckResults::default()
        };
        fx.background(CHECKS_THREAD, job, DiagMsg::Checked(lost));
    }

    /// Проверяет файлы области из настроек: изменённые в git (без git - правленые тексты) или
    /// весь проект; правленые тексты - по копии. Файлы, которые выпали из области, теряют
    /// замечания. Проверок нет или проекта нет - ничего.
    pub(super) fn check_scope(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        if cx.settings.checks.is_empty() || cx.root.is_none() {
            return;
        }
        let dirty = (self.docs.values())
            .filter(|held| held.doc.dirty)
            .map(|held| Target {
                path: held.doc.path.clone(),
                text: Some(held.doc.snapshot.clone()),
            })
            .collect();
        self.run_checks((dirty, true), cx, fx);
    }

    /// Чужие перемены файлов `foreign` на диске: изменившиеся файлы без копии, а при смене
    /// области (`scope`: появился или пропал файл, индекс git, потеря событий) в области
    /// изменённых файлов - вся область.
    pub(super) fn disk_changed(
        &mut self,
        foreign: &[PathBuf],
        scope: bool,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        if cx.settings.checks.is_empty() {
            return;
        }
        if scope && !cx.settings.whole_project {
            return self.check_scope(cx, fx);
        }
        // Удалённые файлы отсеет поток проверок: диск - не в обработчике.
        let targets: Vec<Target> = (foreign.iter())
            .filter(|path| !self.docs.contains_key(*path))
            .map(|path| Target {
                path: path.clone(),
                text: None,
            })
            .collect();
        if !targets.is_empty() {
            self.run_checks((targets, false), cx, fx);
        }
    }

    /// Замечания проверок пришли: у каждого проверенного файла они заменяют прежние, если
    /// этот итог не старше уже показанного для файла. Итог проверки всей области снимает
    /// замечания с файлов, которые из неё выпали, кроме открытых. Поток свободен. Итог задания
    /// до смены проекта или проверок отброшен. Возвращает файлы, чьи замечания сменились.
    pub(super) fn checked(&mut self, checked: CheckResults) -> Vec<PathBuf> {
        if checked.generation <= self.checks.since {
            return Vec::new();
        }
        self.checks.running = false;
        let CheckResults {
            found,
            checked,
            whole,
            generation,
        } = checked;
        let mut found: HashMap<PathBuf, Vec<Problem>> = found.into_iter().collect();
        let fresh = |known: &HashMap<PathBuf, u64>, path: &PathBuf| {
            known.get(path).is_none_or(|&seen| seen <= generation)
        };
        let (own, open) = (&mut self.checks, &self.docs);
        let mut touched = Vec::new();
        if whole {
            let gone: Vec<PathBuf> = (own.checked.keys())
                .filter(|path| !checked.contains(*path) && !open.contains_key(*path))
                .filter(|path| fresh(&own.seen, path))
                .cloned()
                .collect();
            for path in gone {
                own.checked.remove(&path);
                touched.push(path);
            }
            // Выпавшие из области файлы забываются, кроме открытых и проверенных позже.
            (own.seen).retain(|path, &mut seen| {
                seen > generation || checked.contains(path) || open.contains_key(path)
            });
        }
        for path in checked {
            if !fresh(&own.seen, &path) {
                continue;
            }
            own.seen.insert(path.clone(), generation);
            let problems = found.remove(&path).unwrap_or_default();
            if own.checked.get(&path).map_or(&[][..], Vec::as_slice) == problems.as_slice() {
                continue;
            }
            match problems.is_empty() {
                true => own.checked.remove(&path),
                false => own.checked.insert(path.clone(), problems),
            };
            touched.push(path);
        }

        touched
    }
}

impl Checks {
    /// Отодвигает срок проверки файла `path` с каждой правкой, если его берёт хоть одна
    /// проверка; наступивший срок заберёт `take_due`.
    fn soon(&mut self, checks: &[Check], path: &Path, now: Instant) {
        if checks.iter().any(|check| fits(check, path)) {
            self.due.insert(path.to_owned(), now + EDIT_PAUSE);
        }
    }

    /// Забирает файлы с наступившим сроком; возвращает их и ближайший оставшийся срок.
    pub(super) fn take_due(&mut self, now: Instant) -> (Vec<PathBuf>, Option<Instant>) {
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

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn whole_check_forgets_files_out_of_scope() {
        let mut diag = Diag::default();
        let (kept, gone, later) = (
            PathBuf::from("/p/kept.php"),
            PathBuf::from("/p/gone.php"),
            PathBuf::from("/p/later.php"),
        );
        (diag.checks.seen).extend([(gone.clone(), 1), (later.clone(), 5)]);
        diag.checked(CheckResults {
            found: Vec::new(),
            checked: HashSet::from([kept.clone()]),
            whole: true,
            generation: 3,
        });
        assert_eq!(diag.checks.seen, HashMap::from([(kept, 3), (later, 5)]));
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
        checks.soon(&[check], Path::new("/p/b.yml"), start + EDIT_PAUSE / 2);
        checks.soon(&[], Path::new("/p/c.yml"), start);
        assert_eq!(checks.due.len(), 2);
        let (ripe, next) = checks.take_due(start + EDIT_PAUSE);
        assert_eq!(ripe, [PathBuf::from("/p/a.yml")]);
        assert_eq!(next, Some(start + EDIT_PAUSE + EDIT_PAUSE / 2));
        let (ripe, next) = checks.take_due(start + EDIT_PAUSE * 2);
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
        let root = crate::infra::util::TempDir::new("ignored");
        root.git(&["init", "-q"]);
        fs::write(root.join(".gitignore"), "ignored.php\n").unwrap();
        fs::write(root.join("ignored.php"), "a\n").unwrap();
        fs::write(root.join("new.php"), "a\n").unwrap();
        assert_eq!(
            changed_lines(&root, &root.join("ignored.php"), "a\n", "a"),
            Some(Default::default())
        );
        assert_eq!(
            changed_lines(&root, &root.join("new.php"), "a\n", "b"),
            None
        );
    }

    #[test]
    fn changed_scope_of_a_subfolder_project_is_its_own_files() {
        let repo = crate::infra::util::TempDir::new("scope");
        let (project, other) = (repo.join("sub"), repo.join("other"));
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&other).unwrap();
        repo.git(&["init", "-q"]);
        fs::write(project.join("a.php"), "a\n").unwrap();
        fs::write(other.join("a.php"), "a\n").unwrap();
        repo.git(&["add", "."]);
        repo.git(&["commit", "-qm", "a"]);
        fs::write(project.join("a.php"), "b\n").unwrap();
        fs::write(other.join("a.php"), "b\n").unwrap();
        assert_eq!(scope(&project, false), [project.join("a.php")]);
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
        let (found, checked) = inspect(&root, &[check], targets, (false, 1));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, file);
        assert_eq!(found[0].1, vec![Problem::noted("тест", 1, 4, "плохо")]);
        assert_eq!(checked, HashSet::from([file]));
    }
}
