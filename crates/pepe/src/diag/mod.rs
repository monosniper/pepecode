//! Замечания: собирает замечания серверов и своих проверок и подчёркивает их в тексте и у имён
//! файлов, запускает проверки, показывает замечание под указателем и быстрые исправления.

mod checks;
mod fixes;
pub mod msg;
mod problems;
pub mod view;

use pepe_ui::{
    draw::{
        TextDecorations,
        parts::{StatusPart, StatusSlot},
    },
    text::Phrase,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_lib::diag::{CheckProblem, Problem, fixes::Fix};

use crate::{
    config::view::CheckSettings,
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId, view::Project,
        views_from_state,
    },
    file_ops::msg::FileOpsEvent,
    files::view::{FileDecorations, FileDecorationsView},
    hints::view::{is_modifier_over_card, is_over_hover_card},
    servers::view::{Problems, ProblemsView},
    status::view::{StatusParts, StatusSubject},
    system::FileStamp,
    texts::{
        msg::{JumpCause, JumpTarget, TextPointer, TextsEvent, TextsMsg},
        view::{Decorations, Journal, JournalView, Text},
    },
};
use checks::CheckQueue;
use msg::{DiagMsg, FixRequest};
use problems::{merge_problems, problems_at};
use view::{CheckProblems, HoveredProblem, HoveredProblemView};

/// Подчёркивания и отметки замечаний открытого текста.
struct ProblemDecorations;

/// Замечания своих проверок к файлу.
struct CheckProblemsState {
    /// Ревизия текста, к которой относятся места; `None` - файл на диске.
    revision: Option<u64>,
    problems: Vec<CheckProblem>,
}

/// Волнистая черта под именами файлов с замечаниями.
struct FileNameProblems;

struct HoveredProblemState(HoveredProblemView);

pub struct Diag {
    /// Корень открытого проекта, чьи файлы проверяются.
    root: Option<PathBuf>,
    /// Версия настроек проверок, с которой запущены нынешние задания.
    checks_version: Option<u64>,
    decorations: TrackedMap<ProblemDecorations>,
    /// Ревизия и состояние на диске каждого открытого текста, для которых проверка уже назначена.
    /// Хранятся отдельно от `decorations`, чтобы их смена не пересчитывала отметки.
    scheduled_revisions: BTreeMap<PathBuf, (u64, Option<FileStamp>)>,
    check_problems: TrackedMap<CheckProblemsState>,
    file_name_problems: TrackedMap<FileNameProblems>,
    hovered_problem: TrackedMap<HoveredProblemState>,
    /// Указатель перешёл с замечания на само окошко подсказки: оно остаётся, пока он там.
    is_problem_held: bool,
    queue: CheckQueue,
    /// Последний вопрос об исправлениях; ответы на прежние отбрасываются.
    fix_request: Option<FixRequest>,
    /// Исправления в показанном списке.
    shown_fixes: Vec<Fix>,
}

views_from_state! { Diag {
    decorations: ProblemDecorations[path: PathBuf] => {
        Decorations((ComponentId::Diag, path)),
        StatusParts((ComponentId::Diag, StatusSubject::File(path))),
    }
    check_problems: CheckProblemsState[path: PathBuf] => { CheckProblems(path) }
    file_name_problems: FileNameProblems[id: ComponentId] => { FileDecorations(id) }
    hovered_problem: HoveredProblemState[id: ()] => { HoveredProblem(id) }
} }

impl ComputeView<Decorations> for ProblemDecorations {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> TextDecorations {
        let (server_problems, check_problems) = (
            views.read::<Problems>(path),
            views.read::<CheckProblems>(path),
        );
        if server_problems.is_none() && check_problems.is_none() {
            return TextDecorations::default();
        }
        // Берём текст, к которому `Servers` уже сдвинул места: тогда правка пересчитывает отметки
        // один раз, после сдвига.
        let snapshot = match server_problems.and_then(ProblemsView::text) {
            Some(snapshot) => snapshot,
            None => match views.read::<Text>(path) {
                Some(text) => &text.snapshot,
                None => return TextDecorations::default(),
            },
        };
        let merged_problems = merge_problems(
            server_problems,
            check_problems.map(|check_problems| &**check_problems),
            snapshot,
        );
        let last_line = snapshot.line_count().saturating_sub(1);
        let (problems, problem_lines) = problems::marks(&merged_problems, last_line);
        let error_count = merged_problems.iter().filter(|it| it.is_error).count();

        TextDecorations {
            problems,
            problem_counts: (error_count, merged_problems.len() - error_count),
            problem_lines,
            ..TextDecorations::default()
        }
    }
}

impl ComputeView<StatusParts> for ProblemDecorations {
    /// Сколько в файле ошибок и предупреждений.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> Vec<StatusPart> {
        let decorations = views.read::<Decorations>(&(ComponentId::Diag, path.clone()));
        let (errors, warnings) = decorations.map_or((0, 0), |it| it.problem_counts);
        let counts = [
            (StatusSlot::Errors, errors),
            (StatusSlot::Warnings, warnings),
        ];

        (counts.into_iter().filter(|(_, count)| *count > 0))
            .map(|(slot, count)| StatusPart::new(slot, Phrase::Number(count)))
            .collect()
    }
}

impl ComputeView<CheckProblems> for CheckProblemsState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> Arc<[Problem]> {
        self.problems.iter().map(|it| it.problem.clone()).collect()
    }
}

impl ComputeView<FileDecorations> for FileNameProblems {
    /// Все файлы с замечаниями, в том числе не открытые, и есть ли среди замечаний ошибки.
    fn compute_view(&self, _: &ComponentId, views: &mut TrackingReader) -> FileDecorationsView {
        let server_paths: Vec<PathBuf> = views.ids::<Problems>().cloned().collect();
        let check_paths: Vec<PathBuf> = views.ids::<CheckProblems>().cloned().collect();
        let mut flagged_files: Vec<(PathBuf, bool)> = Vec::new();
        for path in server_paths.into_iter().chain(check_paths) {
            let server_problems = views
                .read::<Problems>(&path)
                .into_iter()
                .flat_map(|problems| problems.iter());
            let mut error_flags = server_problems
                .map(|(_, _, problem)| problem.is_error)
                .collect::<Vec<_>>();
            let check_problems = views
                .read::<CheckProblems>(&path)
                .into_iter()
                .flat_map(|problems| problems.iter());
            error_flags.extend(check_problems.map(|problem| problem.is_error));
            if !error_flags.is_empty() {
                flagged_files.push((path, error_flags.contains(&true)));
            }
        }
        flagged_files.sort_unstable();
        flagged_files.dedup();

        FileDecorationsView::Problems(flagged_files.into())
    }
}

impl ComputeView<HoveredProblem> for HoveredProblemState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> HoveredProblemView {
        self.0.clone()
    }
}

impl Default for Diag {
    fn default() -> Self {
        Diag {
            root: None,
            checks_version: None,
            decorations: TrackedMap::default(),
            scheduled_revisions: BTreeMap::new(),
            check_problems: TrackedMap::default(),
            file_name_problems: TrackedMap::with_initial([(ComponentId::Diag, FileNameProblems)]),
            hovered_problem: TrackedMap::default(),
            is_problem_held: false,
            queue: CheckQueue::default(),
            fix_request: None,
            shown_fixes: Vec::new(),
        }
    }
}

impl Diag {
    /// Текст `path` открыт, правлен, записан или закрыт: сдвигает замечания проверок за правками и
    /// назначает проверку на время, когда набор прекратится.
    fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            self.decorations.remove(path, cx);
            self.scheduled_revisions.remove(path);
            self.queue.forget_revision(path);
            if let Some(state) = self.check_problems.get_mut(path, cx) {
                state.revision = None;
            }
            if self
                .hovered_problem
                .get(&())
                .is_some_and(|hovered| hovered.0.path == *path)
            {
                self.hovered_problem.remove(&(), cx);
            }
            return;
        };
        let revision = text.revision();
        let text_version = (revision, text.disk);
        let is_new_version =
            self.scheduled_revisions.insert(path.clone(), text_version) != Some(text_version);
        if self.decorations.get(path).is_none() {
            self.decorations
                .insert(path.clone(), ProblemDecorations, cx);
        }
        if self
            .check_problems
            .get(path)
            .is_some_and(|state| state.revision != Some(revision))
        {
            let journal = cx.read::<Journal>(path);
            if let Some(state) = self.check_problems.get_mut(path, cx) {
                state.follow_text(revision, journal);
            }
        }
        if is_new_version && text.is_supported {
            self.queue.schedule(cx, path);
        }
    }

    /// Показывает замечания символа или отметки строки под указателем. Пока текст подсказки
    /// прежний или указатель на ней самой, она остаётся на месте.
    fn pointer_moved(&mut self, pointer: Option<&TextPointer>, cx: &mut Cx<Self>) {
        self.is_problem_held = pointer.is_none() && is_over_hover_card(&cx.views());
        if self.is_problem_held {
            return;
        }
        let hovered_problem = pointer.and_then(|pointer| {
            let text = match (pointer.problem_mark, pointer.hovered_char) {
                (Some(line), _) => problems::mark_text(&pointer.path, line, &cx.views()),
                (None, Some(position)) => problems_at(&pointer.path, position, &cx.views()),
                (None, None) => None,
            };
            let (text, is_error) = text?;
            let point = crate::exec::view::Point {
                y: pointer.at.y + 4.0,
                ..pointer.at
            };
            let path = pointer.path.clone();

            Some(HoveredProblemView {
                path,
                at: point,
                text,
                is_error,
            })
        });
        let is_shown = |hovered_problem: &HoveredProblemView| {
            self.hovered_problem
                .get(&())
                .is_some_and(|shown_problem| shown_problem.0.text == hovered_problem.text)
        };
        match hovered_problem {
            Some(hovered_problem) if is_shown(&hovered_problem) => {}
            Some(hovered_problem) => {
                _ = self
                    .hovered_problem
                    .insert((), HoveredProblemState(hovered_problem), cx)
            }
            None => _ = self.hovered_problem.remove(&(), cx),
        }
    }

    /// Ставит курсор на первую ошибку строки `line`, а если ошибок нет - на первое предупреждение,
    /// и прокручивает строку в середину экрана.
    fn jump_to_problem(path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let Some(position) = problems::first_problem(path, line, &cx.views()) else {
            return;
        };
        let target = JumpTarget {
            at: position,
            end: None,
            center: true,
            utf16: false,
        };
        let (path, cause) = (path.clone(), JumpCause::Jump);
        cx.send(TextsMsg::MoveCaret {
            path,
            at: target,
            cause,
        });
    }

    /// Файл или директория `old` переехали: забывает замечания проверок о файлах по старому пути.
    fn files_moved(&mut self, old: &Path, cx: &mut Cx<Self>) {
        let moved_paths: Vec<PathBuf> = (self.check_problems.iter())
            .map(|(path, _)| path)
            .filter(|path| path.starts_with(old))
            .cloned()
            .collect();
        for path in moved_paths {
            self.check_problems.remove(&path, cx);
        }
    }

    /// При смене проекта забывает прежние замечания проверок и очередь и запускает проверку нового.
    fn project_changed(&mut self, cx: &mut Cx<Self>) {
        let root = cx
            .read::<Project>(&())
            .filter(|root| !root.as_os_str().is_empty());
        if self.root.as_ref() == root {
            return;
        }
        self.root = root.cloned();
        self.forget_checks(cx);
        self.check_scope(cx);
    }
}

impl CheckProblemsState {
    /// Сдвигает места по правкам из журнала `journal` к тексту `revision` и убирает замечания, чьё
    /// начало заменено. Если журнал не помнит прежнего текста, места остаются.
    fn follow_text(&mut self, revision: u64, journal: Option<&JournalView>) {
        let old_revision = self.revision.replace(revision);
        let edits = old_revision.and_then(|old_revision| journal?.changes_since(old_revision));
        let Some(edits) = edits else {
            return;
        };
        self.problems.retain_mut(|CheckProblem { problem, .. }| {
            let span = (problem.start, problem.end);
            let span =
                pepe_lib::lang::syntax::edit_tracking::moved_span(span, &edits, |position| {
                    position.chars
                });
            if let Some((start, end)) = span {
                (problem.start, problem.end) = (start, end);
            }

            span.is_some()
        });
    }
}

const CHECK_DEADLINE: &str = "проверка";

impl Component for Diag {
    const ID: ComponentId = ComponentId::Diag;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::Project,
        ViewTypeId::CheckSettings,
        ViewTypeId::PointerTarget,
    ];
    type Msg = DiagMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: DiagMsg, cx: &mut Cx<Self>) {
        match msg {
            DiagMsg::Fixes { path } => self.request_fixes(&path, cx),
            DiagMsg::Mark { path, line } => Self::jump_to_problem(&path, line, cx),
            DiagMsg::HideHoveredProblem => _ = self.hovered_problem.remove(&(), cx),
            DiagMsg::ChecksFinished { generation, answer } => {
                self.checks_finished(generation, answer, cx)
            }
            DiagMsg::FixesReceived(request, reply) => self.fixes_received(request, reply, cx),
            DiagMsg::FixChosen(request, reply) => self.fix_chosen(request, reply, cx),
            DiagMsg::FixResolved(request, reply) => Self::fix_resolved(&request, reply, cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::PointerMoved(pointer)) => {
                self.pointer_moved(pointer.as_ref(), cx)
            }
            Event::Exec(ExecEvent::UserInput(input))
                if input.is_key() && !is_modifier_over_card(input, &cx.views()) =>
            {
                _ = self.hovered_problem.remove(&(), cx)
            }
            Event::FileOps(FileOpsEvent::Moved { old, .. }) => self.files_moved(old, cx),
            Event::Disk(DiskEvent::Changed {
                paths,
                created_or_deleted,
                all,
                ..
            }) => {
                let is_scope_changed = *all || !created_or_deleted.is_empty();
                if is_scope_changed || !paths.is_empty() {
                    self.disk_changed(paths, is_scope_changed, cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => self.text_changed(path, cx),
            ViewId::Project(()) => self.project_changed(cx),
            ViewId::PointerTarget(()) => {
                if self.is_problem_held && !is_over_hover_card(&cx.views()) {
                    self.is_problem_held = false;
                    self.hovered_problem.remove(&(), cx);
                }
            }
            ViewId::CheckSettings(()) => {
                let version = cx.views().version::<CheckSettings>(&());
                if std::mem::replace(&mut self.checks_version, version) != version {
                    self.forget_checks(cx);
                    self.check_scope(cx);
                }
            }
            _ => {}
        }
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: self.queue.earliest_deadline()?,
            redraw: RedrawNeed::Nothing,
            name: CHECK_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.check_edited_files(cx);
    }

    /// Забывает подсказку и вопросы об исправлениях; замечания проверок и их очередь остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Diag {
            root: self.root.take(),
            checks_version: self.checks_version,
            decorations: std::mem::take(&mut self.decorations),
            scheduled_revisions: std::mem::take(&mut self.scheduled_revisions),
            check_problems: std::mem::take(&mut self.check_problems),
            file_name_problems: std::mem::take(&mut self.file_name_problems),
            queue: std::mem::take(&mut self.queue),
            ..Diag::default()
        };
    }
}
