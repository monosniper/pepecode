//! Свои проверки кода из настроек: показанный и правленые файлы - после затихшего набора (по
//! копии несохранённого текста), остальные - изменённые в git или весь проект; одно задание за
//! раз, накопившиеся за прогон прошлого сливаются.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::diag::{
    CheckResults, Problem,
    checks::{EDIT_PAUSE, applies_to, coalesce},
};

use super::{CheckProblemsState, Diag, msg::DiagMsg};
use crate::{
    config::view::CheckSettings,
    exec::{
        Cx,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    system::{CheckJob, CheckTarget},
    texts::view::Text,
};

/// Место задания проверок.
const CHECKS: RequestSlot = RequestSlot::new("checks");

/// Очередь своих проверок, сроки проверки правленых файлов и что из итогов уже показано.
#[derive(Default)]
pub(super) struct CheckQueue {
    /// Задания, ждущие своего прогона, и идёт ли задание.
    pending_jobs: Vec<CheckJob>,
    running: bool,
    /// Номер последнего задания и номер задания, чей итог показан для файла: старый итог не
    /// затирает свежий.
    generation: u64,
    shown_generations: HashMap<PathBuf, u64>,
    /// Последнее задание до смены проекта или проверок: итоги его и прежних отбрасываются.
    stale_generation: u64,
    /// Сроки проверки правленых файлов после затихшего набора.
    due: HashMap<PathBuf, Instant>,
}

impl CheckQueue {
    /// Текст файла `path` правят: его проверка - после затихшего набора, если её берёт хоть
    /// одна проверка.
    pub(super) fn schedule(&mut self, cx: &Cx<Diag>, path: &Path) {
        let checks = cx.read::<CheckSettings>(&());
        if checks.is_some_and(|checks| checks.list.iter().any(|check| applies_to(check, path))) {
            self.due.insert(path.to_owned(), cx.now + EDIT_PAUSE);
        }
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.due.values().min().copied()
    }
}

impl Diag {
    /// Проект или проверки сменились: замечания своих проверок, отметки проверенного и очередь
    /// забываются, итоги прежних заданий отбрасываются.
    pub(super) fn forget(&mut self, cx: &mut Cx<Self>) {
        let queue = &mut self.queue;
        queue.shown_generations.clear();
        queue.pending_jobs.clear();
        (queue.running, queue.stale_generation) = (false, queue.generation);
        let all: Vec<PathBuf> = self
            .check_problems
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        for path in all {
            self.check_problems.remove(&path, cx);
        }
    }

    /// Затихший набор: затихшие открытые файлы - в очередь, правленые - по копии.
    pub(super) fn check_settled(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        let ripe: Vec<PathBuf> = (self.queue.due.iter())
            .filter(|&(_, &at)| at <= now)
            .map(|(path, _)| path.clone())
            .collect();
        let targets: Vec<CheckTarget> = (ripe.into_iter())
            .filter_map(|path| {
                self.queue.due.remove(&path);
                let text = cx.read::<Text>(&path)?;
                let text = text.dirty.then(|| text.snapshot.clone());

                Some(CheckTarget { path, text })
            })
            .collect();
        if !targets.is_empty() {
            self.queue_check((targets, false), cx);
        }
    }

    /// Ставит проверку файлов `targets` (при `whole` - ещё и всей области) проекта проверками
    /// из настроек в очередь.
    fn queue_check(&mut self, (targets, whole): (Vec<CheckTarget>, bool), cx: &mut Cx<Self>) {
        let (Some(root), Some(checks)) = (self.root.clone(), cx.read::<CheckSettings>(&())) else {
            return;
        };
        self.queue.generation += 1;
        self.queue.pending_jobs.push(CheckJob {
            root,
            checks: checks.list.to_vec(),
            targets,
            covers_all: whole,
            lines_only: !checks.whole_project,
            generation: self.queue.generation,
        });
        self.start_next_job(cx);
    }

    /// Прогона нет - ему задание: накопившиеся сливаются, проверка области - первой. Задание
    /// переживает сброс `Diag`: его итог придёт.
    fn start_next_job(&mut self, cx: &mut Cx<Self>) {
        if self.queue.running {
            return;
        }
        let (scope, files) = coalesce(self.queue.pending_jobs.drain(..));
        let (job, rest) = match scope {
            Some(scope) => (scope, files),
            None => match files {
                Some(files) => (files, None),
                None => return,
            },
        };
        self.queue.pending_jobs.extend(rest);
        self.queue.running = true;
        let generation = job.generation;
        let query = Query::new(WorkQueue::Programs, move |system| system.run_checks(job));
        cx.query(query.in_slot(CHECKS).must_finish(), move |answer| {
            DiagMsg::ChecksFinished { generation, answer }
        });
    }

    /// Проверяет файлы области из настроек: изменённые в git (без git - правленые тексты) или
    /// весь проект; правленые тексты - по копии. Проверок нет или проекта нет - ничего.
    pub(super) fn check_scope(&mut self, cx: &mut Cx<Self>) {
        let none = cx
            .read::<CheckSettings>(&())
            .is_none_or(|checks| checks.list.is_empty());
        if none || self.root.is_none() {
            return;
        }
        let dirty = (cx.ids::<Text>())
            .filter_map(|path| cx.read::<Text>(path).filter(|text| text.dirty))
            .map(|text| CheckTarget {
                path: text.snapshot.path().to_owned(),
                text: Some(text.snapshot.clone()),
            })
            .collect();
        self.queue_check((dirty, true), cx);
    }

    /// Изменения снаружи в файлах `paths`: изменившиеся файлы без текста, а при смене области
    /// (`scope`: появился или пропал файл, потеря событий) в области изменённых файлов - вся
    /// область.
    pub(super) fn disk_changed(&mut self, paths: &[PathBuf], scope: bool, cx: &mut Cx<Self>) {
        let Some(checks) = cx
            .read::<CheckSettings>(&())
            .filter(|checks| !checks.list.is_empty())
        else {
            return;
        };
        if scope && !checks.whole_project {
            return self.check_scope(cx);
        }
        // Удалённые файлы отсеет прогон проверок: диск - не в обработчике.
        let targets: Vec<CheckTarget> = (paths.iter())
            .filter(|path| cx.read::<Text>(*path).is_none())
            .map(|path| CheckTarget {
                path: path.clone(),
                text: None,
            })
            .collect();
        if !targets.is_empty() {
            self.queue_check((targets, false), cx);
        }
    }

    /// Итог задания `generation`; прогон, который запаниковал, - пустой итог. Задание до смены
    /// проекта или проверок отброшено. Прогон свободен - следующее задание.
    pub(super) fn checked(
        &mut self,
        generation: u64,
        answer: Answer<CheckResults>,
        cx: &mut Cx<Self>,
    ) {
        if generation <= self.queue.stale_generation {
            return;
        }
        self.queue.running = false;
        let results = match answer {
            Answer::Cached(results) | Answer::Fresh(results) => results,
            Answer::Failed => CheckResults {
                generation,
                ..CheckResults::default()
            },
        };
        self.apply_results(results, cx);
        self.start_next_job(cx);
    }

    /// Замечания проверок: у каждого проверенного файла они заменяют прежние, если этот итог не
    /// старше уже показанного для файла. Итог проверки всей области убирает замечания с файлов,
    /// которые из неё выпали, кроме открытых.
    fn apply_results(&mut self, results: CheckResults, cx: &mut Cx<Self>) {
        let CheckResults {
            found,
            checked,
            whole,
            generation,
        } = results;
        let mut found: HashMap<PathBuf, Vec<Problem>> = found.into_iter().collect();
        let fresh = |known: &HashMap<PathBuf, u64>, path: &PathBuf| {
            known.get(path).is_none_or(|&views| views <= generation)
        };
        let open: HashSet<PathBuf> = cx.ids::<Text>().cloned().collect();
        let open = |path: &PathBuf| open.contains(path);
        if whole {
            let gone: Vec<PathBuf> = (self.check_problems.iter())
                .map(|(path, _)| path)
                .filter(|path| !checked.contains(*path) && !open(path))
                .filter(|path| fresh(&self.queue.shown_generations, path))
                .cloned()
                .collect();
            for path in gone {
                self.check_problems.remove(&path, cx);
            }
            // Выпавшие из области файлы забываются, кроме открытых и проверенных позже.
            (self.queue.shown_generations).retain(|path, &mut views| {
                views > generation || checked.contains(path) || open(path)
            });
        }
        for path in checked {
            if !fresh(&self.queue.shown_generations, &path) {
                continue;
            }
            self.queue
                .shown_generations
                .insert(path.clone(), generation);
            let problems = found.remove(&path).unwrap_or_default();
            let known = self
                .check_problems
                .get(&path)
                .map_or(&[][..], |it| it.problems.as_slice());
            if known == problems.as_slice() {
                continue;
            }
            if problems.is_empty() {
                self.check_problems.remove(&path, cx);
                continue;
            }
            let revision = cx.read::<Text>(&path).map(|text| text.revision());
            self.check_problems
                .insert(path, CheckProblemsState { revision, problems }, cx);
        }
    }
}
