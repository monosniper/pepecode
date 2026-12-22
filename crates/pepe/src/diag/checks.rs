//! Запускает проверки кода из настроек: правленые файлы - после паузы набора, а изменённые в git
//! или весь проект - при открытии и изменениях на диске. Несохранённый текст проверяется по копии.
//! Задания идут по одному; накопившиеся за это время объединяются.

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

const CHECKS: RequestSlot = RequestSlot::new("checks");

/// Очередь проверок, сроки проверки правленых файлов и номера уже показанных итогов.
#[derive(Default)]
pub(super) struct CheckQueue {
    pending_jobs: Vec<CheckJob>,
    is_running: bool,
    /// Номер последнего задания.
    generation: u64,
    /// Для каждого файла - номер задания, чей итог показан: более старый его не заменит.
    shown_generations: HashMap<PathBuf, u64>,
    /// Номер последнего задания до смены проекта или настроек проверок; итоги заданий с этим
    /// номером и меньшими отбрасываются.
    stale_generation: u64,
    /// Когда проверить каждый правленый файл.
    check_deadlines: HashMap<PathBuf, Instant>,
}

impl CheckQueue {
    /// Назначает проверку файла `path` после паузы набора, если к нему относится хоть одна
    /// проверка.
    pub(super) fn schedule(&mut self, cx: &Cx<Diag>, path: &Path) {
        let checks = cx.read::<CheckSettings>(&());
        if checks.is_some_and(|checks| checks.list.iter().any(|check| applies_to(check, path))) {
            self.check_deadlines
                .insert(path.to_owned(), cx.now + EDIT_PAUSE);
        }
    }

    pub(super) fn earliest_deadline(&self) -> Option<Instant> {
        self.check_deadlines.values().min().copied()
    }
}

impl Diag {
    /// Проект или настройки проверок сменились: забывает замечания проверок и очередь, итоги
    /// прежних заданий будут отброшены.
    pub(super) fn forget_checks(&mut self, cx: &mut Cx<Self>) {
        let queue = &mut self.queue;
        queue.shown_generations.clear();
        queue.pending_jobs.clear();
        (queue.is_running, queue.stale_generation) = (false, queue.generation);
        let paths: Vec<PathBuf> = self
            .check_problems
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        for path in paths {
            self.check_problems.remove(&path, cx);
        }
    }

    /// Ставит в очередь проверку файлов, набор в которых прекратился; несохранённые проверяются по
    /// копии.
    pub(super) fn check_edited_files(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        let due_paths: Vec<PathBuf> = (self.queue.check_deadlines.iter())
            .filter(|&(_, &deadline)| deadline <= now)
            .map(|(path, _)| path.clone())
            .collect();
        let targets: Vec<CheckTarget> = (due_paths.into_iter())
            .filter_map(|path| {
                self.queue.check_deadlines.remove(&path);
                let text = cx.read::<Text>(&path)?;
                let text = text.dirty.then(|| text.snapshot.clone());

                Some(CheckTarget { path, text })
            })
            .collect();
        if !targets.is_empty() {
            self.queue_check((targets, false), cx);
        }
    }

    /// Ставит в очередь проверку файлов `targets`, а при `covers_all` - ещё и всей области из
    /// настроек.
    fn queue_check(&mut self, (targets, covers_all): (Vec<CheckTarget>, bool), cx: &mut Cx<Self>) {
        let (Some(root), Some(checks)) = (self.root.clone(), cx.read::<CheckSettings>(&())) else {
            return;
        };
        self.queue.generation += 1;
        self.queue.pending_jobs.push(CheckJob {
            root,
            checks: checks.list.to_vec(),
            targets,
            covers_all,
            lines_only: !checks.whole_project,
            generation: self.queue.generation,
        });
        self.start_next_job(cx);
    }

    /// Запускает следующее задание, если другое не выполняется. Накопившиеся объединяются, проверка
    /// всей области идёт первой. Задание не отменяется при сбросе `Diag`: его итог всё равно
    /// придёт.
    fn start_next_job(&mut self, cx: &mut Cx<Self>) {
        if self.queue.is_running {
            return;
        }
        let (scope_job, files_job) = coalesce(self.queue.pending_jobs.drain(..));
        let (job, remaining_job) = match scope_job {
            Some(scope_job) => (scope_job, files_job),
            None => match files_job {
                Some(files_job) => (files_job, None),
                None => return,
            },
        };
        self.queue.pending_jobs.extend(remaining_job);
        self.queue.is_running = true;
        let generation = job.generation;
        let query = Query::new(WorkQueue::Programs, move |system| system.run_checks(job));
        cx.query(query.in_slot(CHECKS).must_finish(), move |answer| {
            DiagMsg::ChecksFinished { generation, answer }
        });
    }

    /// Проверяет всю область из настроек: файлы, изменённые в git (без git - несохранённые тексты),
    /// или весь проект. Несохранённые тексты проверяются по копии.
    pub(super) fn check_scope(&mut self, cx: &mut Cx<Self>) {
        let has_no_checks = cx
            .read::<CheckSettings>(&())
            .is_none_or(|checks| checks.list.is_empty());
        if has_no_checks || self.root.is_none() {
            return;
        }
        let dirty_targets = (cx.ids::<Text>())
            .filter_map(|path| cx.read::<Text>(path).filter(|text| text.dirty))
            .map(|text| CheckTarget {
                path: text.snapshot.path().to_owned(),
                text: Some(text.snapshot.clone()),
            })
            .collect();
        self.queue_check((dirty_targets, true), cx);
    }

    /// Файлы `paths` изменились на диске: проверяет те, что не открыты. Если могли измениться сами
    /// границы области (`is_scope_changed`: файл появился или пропал либо события потеряны), а
    /// проверяются изменённые в git файлы, проверяет всю область.
    pub(super) fn disk_changed(
        &mut self,
        paths: &[PathBuf],
        is_scope_changed: bool,
        cx: &mut Cx<Self>,
    ) {
        let Some(checks) = cx
            .read::<CheckSettings>(&())
            .filter(|checks| !checks.list.is_empty())
        else {
            return;
        };
        if is_scope_changed && !checks.whole_project {
            return self.check_scope(cx);
        }
        // Удалённые файлы пропустит само задание: обработчик к диску не обращается.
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

    /// Принимает итог задания `generation` и запускает следующее. Итог задания, которое
    /// запаниковало, считается пустым.
    pub(super) fn checks_finished(
        &mut self,
        generation: u64,
        answer: Answer<CheckResults>,
        cx: &mut Cx<Self>,
    ) {
        if generation <= self.queue.stale_generation {
            return;
        }
        self.queue.is_running = false;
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

    /// Заменяет замечания каждого проверенного файла, если для него ещё не показан более новый
    /// итог. Итог проверки всей области убирает замечания с файлов, которые в неё больше не входят,
    /// кроме открытых.
    fn apply_results(&mut self, results: CheckResults, cx: &mut Cx<Self>) {
        let CheckResults {
            found: problems_by_file,
            checked: checked_files,
            whole: covers_scope,
            generation,
        } = results;
        let mut problems_by_file: HashMap<PathBuf, Vec<Problem>> =
            problems_by_file.into_iter().collect();
        let can_replace = |shown_generations: &HashMap<PathBuf, u64>, path: &PathBuf| {
            shown_generations
                .get(path)
                .is_none_or(|&shown_generation| shown_generation <= generation)
        };
        let open_paths: HashSet<PathBuf> = cx.ids::<Text>().cloned().collect();
        let is_open = |path: &PathBuf| open_paths.contains(path);
        if covers_scope {
            let dropped_paths: Vec<PathBuf> = (self.check_problems.iter())
                .map(|(path, _)| path)
                .filter(|path| !checked_files.contains(*path) && !is_open(path))
                .filter(|path| can_replace(&self.queue.shown_generations, path))
                .cloned()
                .collect();
            for path in dropped_paths {
                self.check_problems.remove(&path, cx);
            }
            // Номера файлов вне области забываются, кроме открытых и проверенных позже.
            (self.queue.shown_generations).retain(|path, &mut shown_generation| {
                shown_generation > generation || checked_files.contains(path) || is_open(path)
            });
        }
        for path in checked_files {
            if !can_replace(&self.queue.shown_generations, &path) {
                continue;
            }
            self.queue
                .shown_generations
                .insert(path.clone(), generation);
            let problems = problems_by_file.remove(&path).unwrap_or_default();
            let old_problems = self
                .check_problems
                .get(&path)
                .map_or(&[][..], |state| state.problems.as_slice());
            if old_problems == problems.as_slice() {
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
