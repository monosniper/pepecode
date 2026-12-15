//! Свои проверки кода из настроек (`pepe_lib::lang::diag::checks`). Показанный файл проверяется по ходу набора (копия несохранённого
//! текста), остальные - изменённые в git или весь проект - в фоне: очередь заданий, одно
//! задание за раз; накопившиеся за прогон прошлого сливаются.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::app::{Cx, Fx};
use crate::lang::diag::{Diag, msg::DiagMsg};
use pepe_lib::config::settings::Check;
use pepe_lib::lang::diag::{
    CheckResults, Problem,
    checks::{Job, Target, fits, inspect_job},
};

/// Пауза после правки, после которой показанный файл проверяется.
const EDIT_PAUSE: Duration = Duration::from_millis(800);
/// Поток проверок в трассе.
const CHECKS_THREAD: &str = "проверки";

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
    use std::collections::HashSet;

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
}
