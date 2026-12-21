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
    checks::{EDIT_PAUSE, coalesce, fits},
};

use super::{Diag, Found, msg::DiagMsg};
use crate::{
    config::view::CheckSettings,
    exec::{
        Cx,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    system::{CheckTarget, Job},
    texts::view::Text,
};

/// Место задания проверок.
const CHECKS: RequestSlot = RequestSlot::new("checks");

/// Очередь своих проверок, сроки проверки правленых файлов и что из итогов уже показано.
#[derive(Default)]
pub(super) struct Queue {
    /// Задания, ждущие своего прогона, и идёт ли задание.
    waiting: Vec<Job>,
    running: bool,
    /// Номер последнего задания и номер задания, чей итог показан для файла: старый итог не
    /// затирает свежий.
    generation: u64,
    seen: HashMap<PathBuf, u64>,
    /// Последнее задание до смены проекта или проверок: итоги его и прежних отбрасываются.
    since: u64,
    /// Сроки проверки правленых файлов после затихшего набора.
    due: HashMap<PathBuf, Instant>,
}

impl Queue {
    /// Текст файла `path` правят: его проверка - после затихшего набора, если её берёт хоть
    /// одна проверка.
    pub(super) fn soon(&mut self, cx: &Cx<Diag>, path: &Path) {
        let checks = cx.read::<CheckSettings>(&());
        if checks.is_some_and(|checks| checks.list.iter().any(|check| fits(check, path))) {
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
        queue.seen.clear();
        queue.waiting.clear();
        (queue.running, queue.since) = (false, queue.generation);
        let all: Vec<PathBuf> = self.found.iter().map(|(path, _)| path.clone()).collect();
        for path in all {
            self.found.remove(&path, cx);
        }
    }

    /// Затихший набор: затихшие открытые файлы - в очередь, правленые - по копии.
    pub(super) fn ripe(&mut self, cx: &mut Cx<Self>) {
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
            self.run((targets, false), cx);
        }
    }

    /// Ставит проверку файлов `targets` (при `whole` - ещё и всей области) проекта проверками
    /// из настроек в очередь.
    fn run(&mut self, (targets, whole): (Vec<CheckTarget>, bool), cx: &mut Cx<Self>) {
        let (Some(root), Some(checks)) = (self.root.clone(), cx.read::<CheckSettings>(&())) else {
            return;
        };
        self.queue.generation += 1;
        self.queue.waiting.push(Job {
            root,
            checks: checks.list.to_vec(),
            targets,
            whole,
            lines_only: !checks.whole,
            generation: self.queue.generation,
        });
        self.next(cx);
    }

    /// Прогона нет - ему задание: накопившиеся сливаются, проверка области - первой. Задание
    /// переживает сброс `Diag`: его итог придёт.
    fn next(&mut self, cx: &mut Cx<Self>) {
        if self.queue.running {
            return;
        }
        let (scope, files) = coalesce(self.queue.waiting.drain(..));
        let (job, rest) = match scope {
            Some(scope) => (scope, files),
            None => match files {
                Some(files) => (files, None),
                None => return,
            },
        };
        self.queue.waiting.extend(rest);
        self.queue.running = true;
        let generation = job.generation;
        let query = Query::new(WorkQueue::Programs, move |world| world.run_checks(job));
        cx.query(query.in_slot(CHECKS).must_finish(), move |answer| {
            DiagMsg::Checked { generation, answer }
        });
    }

    /// Проверяет файлы области из настроек: изменённые в git (без git - правленые тексты) или
    /// весь проект; правленые тексты - по копии. Проверок нет или проекта нет - ничего.
    pub(super) fn scope(&mut self, cx: &mut Cx<Self>) {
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
        self.run((dirty, true), cx);
    }

    /// Чужие перемены файлов `paths` на диске: изменившиеся файлы без текста, а при смене
    /// области (`scope`: появился или пропал файл, потеря событий) в области изменённых
    /// файлов - вся область.
    pub(super) fn disk_changed(&mut self, paths: &[PathBuf], scope: bool, cx: &mut Cx<Self>) {
        let Some(checks) = cx
            .read::<CheckSettings>(&())
            .filter(|checks| !checks.list.is_empty())
        else {
            return;
        };
        if scope && !checks.whole {
            return self.scope(cx);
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
            self.run((targets, false), cx);
        }
    }

    /// Итог задания `generation`; упавший прогон - пустой итог. Задание до смены проекта или
    /// проверок отброшено. Прогон свободен - следующее задание.
    pub(super) fn checked(
        &mut self,
        generation: u64,
        answer: Answer<CheckResults>,
        cx: &mut Cx<Self>,
    ) {
        if generation <= self.queue.since {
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
        self.results(results, cx);
        self.next(cx);
    }

    /// Замечания проверок: у каждого проверенного файла они заменяют прежние, если этот итог не
    /// старше уже показанного для файла. Итог проверки всей области снимает замечания с файлов,
    /// которые из неё выпали, кроме открытых.
    fn results(&mut self, results: CheckResults, cx: &mut Cx<Self>) {
        let CheckResults {
            found,
            checked,
            whole,
            generation,
        } = results;
        let mut found: HashMap<PathBuf, Vec<Problem>> = found.into_iter().collect();
        let fresh = |known: &HashMap<PathBuf, u64>, path: &PathBuf| {
            known.get(path).is_none_or(|&seen| seen <= generation)
        };
        let open: HashSet<PathBuf> = cx.ids::<Text>().cloned().collect();
        let open = |path: &PathBuf| open.contains(path);
        if whole {
            let gone: Vec<PathBuf> = (self.found.iter())
                .map(|(path, _)| path)
                .filter(|path| !checked.contains(*path) && !open(path))
                .filter(|path| fresh(&self.queue.seen, path))
                .cloned()
                .collect();
            for path in gone {
                self.found.remove(&path, cx);
            }
            // Выпавшие из области файлы забываются, кроме открытых и проверенных позже.
            (self.queue.seen).retain(|path, &mut seen| {
                seen > generation || checked.contains(path) || open(path)
            });
        }
        for path in checked {
            if !fresh(&self.queue.seen, &path) {
                continue;
            }
            self.queue.seen.insert(path.clone(), generation);
            let problems = found.remove(&path).unwrap_or_default();
            let known = self
                .found
                .get(&path)
                .map_or(&[][..], |it| it.problems.as_slice());
            if known == problems.as_slice() {
                continue;
            }
            if problems.is_empty() {
                self.found.remove(&path, cx);
                continue;
            }
            let revision = cx.read::<Text>(&path).map(|text| text.revision());
            self.found.insert(path, Found { revision, problems }, cx);
        }
    }
}
