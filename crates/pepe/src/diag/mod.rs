//! Замечания и проверки: замечания серверов и своих проверок, сведённые у текста и у имён
//! файлов, подсказка замечания под указателем, очередь своих проверок, быстрые исправления.

mod checks;
mod fixes;
pub mod msg;
mod problems;
pub mod view;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_lib::diag::{Problem, fixes::Fix};
use pepe_ui::draw::TextDecorations;

use crate::{
    config::view::CheckSettings,
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackingReader, UserInputKind, ViewId, ViewReader, ViewTypeId, view::Project,
        views_from_state,
    },
    file_ops::msg::FileOpsEvent,
    files::view::{FileDecorations, FileDecorationsView},
    servers::view::{Problems, ProblemsView},
    system::FileStamp,
    texts::{
        msg::{JumpCause, JumpTarget, TextPointer, TextsEvent, TextsMsg},
        view::{Decorations, Journal, Text},
    },
};
use checks::CheckQueue;
use msg::{DiagMsg, FixRequest};
use problems::{merge_problems, problems_at};
use view::{CheckProblems, HoveredProblem, HoveredProblemView};

/// Открытый текст: подчёркивания и отметки его замечаний.
struct ProblemDecorations;

/// Замечания своих проверок к файлу.
struct CheckProblemsState {
    /// К какому тексту места; `None` - к файлу на диске.
    revision: Option<u64>,
    problems: Vec<Problem>,
}

/// Волна под именами файлов с замечаниями.
struct FileNameProblems;

struct HoveredProblemState(HoveredProblemView);

pub struct Diag {
    /// Корень открытого проекта, чьи файлы проверяются.
    root: Option<PathBuf>,
    /// Версия проверок из настроек, по которым идут задания.
    checks_version: Option<u64>,
    decorations: TrackedMap<ProblemDecorations>,
    /// Ревизия и отметка диска открытого текста, после которых его проверка уже назначена: вне
    /// отметок, чтобы правка не сводила их лишний раз.
    scheduled_revisions: BTreeMap<PathBuf, (u64, Option<FileStamp>)>,
    check_problems: TrackedMap<CheckProblemsState>,
    file_name_problems: TrackedMap<FileNameProblems>,
    hovered_problem: TrackedMap<HoveredProblemState>,
    queue: CheckQueue,
    /// Последний вопрос об исправлениях: ответы на прежние не нужны.
    fix_request: Option<FixRequest>,
    /// Исправления в списке выбора.
    shown_fixes: Vec<Fix>,
}

views_from_state! { Diag {
    decorations: ProblemDecorations[path: PathBuf] => { Decorations((ComponentId::Diag, path)) }
    check_problems: CheckProblemsState[path: PathBuf] => { CheckProblems(path) }
    file_name_problems: FileNameProblems[id: ComponentId] => { FileDecorations(id) }
    hovered_problem: HoveredProblemState[id: ()] => { HoveredProblem(id) }
} }

impl ComputeView<Decorations> for ProblemDecorations {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> TextDecorations {
        let (served, own) = (
            views.read::<Problems>(path),
            views.read::<CheckProblems>(path),
        );
        if served.is_none() && own.is_none() {
            return TextDecorations::default();
        }
        // Места сервера - к тексту, который он сдвинул: правка сводит отметки раз, после сдвига.
        let snapshot = match served.and_then(ProblemsView::text) {
            Some(snapshot) => snapshot,
            None => match views.read::<Text>(path) {
                Some(text) => &text.snapshot,
                None => return TextDecorations::default(),
            },
        };
        let all = merge_problems(served, own.map(|own| &**own), snapshot);
        let last = snapshot.line_count().saturating_sub(1);
        let (problems, starts) = problems::marks(&all, last);

        TextDecorations {
            problems,
            problem_lines: starts,
            ..TextDecorations::default()
        }
    }
}

impl ComputeView<CheckProblems> for CheckProblemsState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> Arc<[Problem]> {
        self.problems.as_slice().into()
    }
}

impl ComputeView<FileDecorations> for FileNameProblems {
    /// Файлы с замечаниями серверов и своих проверок, открытые и нет.
    fn compute_view(&self, _: &ComponentId, views: &mut TrackingReader) -> FileDecorationsView {
        let served: Vec<PathBuf> = views.ids::<Problems>().cloned().collect();
        let own: Vec<PathBuf> = views.ids::<CheckProblems>().cloned().collect();
        let mut flagged: Vec<(PathBuf, bool)> = Vec::new();
        for path in served.into_iter().chain(own) {
            let served = views
                .read::<Problems>(&path)
                .into_iter()
                .flat_map(|it| it.iter());
            let mut error = served
                .map(|(_, _, problem)| problem.is_error)
                .collect::<Vec<_>>();
            let own = views
                .read::<CheckProblems>(&path)
                .into_iter()
                .flat_map(|it| it.iter());
            error.extend(own.map(|problem| problem.is_error));
            if !error.is_empty() {
                flagged.push((path, error.contains(&true)));
            }
        }
        flagged.sort_unstable();
        flagged.dedup();

        FileDecorationsView::Problems(flagged.into())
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
            queue: CheckQueue::default(),
            fix_request: None,
            shown_fixes: Vec::new(),
        }
    }
}

impl Diag {
    /// Текст `path` открыт, правлен, записан или закрыт: свои замечания сдвигаются за правками;
    /// правленый - проверяется, когда набор затихнет.
    fn text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            self.decorations.remove(path, cx);
            self.scheduled_revisions.remove(path);
            if let Some(found) = self.check_problems.get_mut(path, cx) {
                found.revision = None;
            }
            if self
                .hovered_problem
                .get(&())
                .is_some_and(|tip| tip.0.path == *path)
            {
                self.hovered_problem.remove(&(), cx);
            }
            return;
        };
        let revision = text.revision();
        let views = (revision, text.disk);
        let fresh = self.scheduled_revisions.insert(path.clone(), views) != Some(views);
        if self.decorations.get(path).is_none() {
            self.decorations
                .insert(path.clone(), ProblemDecorations, cx);
        }
        if self
            .check_problems
            .get(path)
            .is_some_and(|it| it.revision != Some(revision))
        {
            let journal = cx.read::<Journal>(path);
            if let Some(found) = self.check_problems.get_mut(path, cx) {
                found.shift_with_edits(
                    revision,
                    journal.and_then(|it| it.changes_since(found.revision?)),
                );
            }
        }
        if fresh && text.supported {
            self.queue.schedule(cx, path);
        }
    }

    /// Указатель над текстом: над свободной зоной - замечания под символом, если он не за
    /// концом строки; над отметкой строки - её замечания. Тот же текст подсказку не двигает.
    fn pointer_moved(&mut self, over: Option<&TextPointer>, cx: &mut Cx<Self>) {
        let tip = over.and_then(|over| {
            let text = match (over.problem_mark, over.hovered_char) {
                (Some(line), _) => problems::mark_text(&over.path, line, &cx.views()),
                (None, Some(spot)) => problems_at(&over.path, spot, &cx.views()),
                (None, None) => None,
            };
            let (text, is_error) = text?;
            let at = crate::exec::view::Point {
                y: over.at.y + 4.0,
                ..over.at
            };
            let path = over.path.clone();

            Some(HoveredProblemView {
                path,
                at,
                text,
                is_error,
            })
        });
        let same = |tip: &HoveredProblemView| {
            self.hovered_problem
                .get(&())
                .is_some_and(|it| it.0.text == tip.text)
        };
        match tip {
            Some(tip) if same(&tip) => {}
            Some(tip) => {
                _ = self
                    .hovered_problem
                    .insert((), HoveredProblemState(tip), cx)
            }
            None => _ = self.hovered_problem.remove(&(), cx),
        }
    }

    /// Нажата отметка замечаний строки `line`: курсор - к первой ошибке (иначе предупреждению)
    /// этой строки, строка - в середину экрана.
    fn jump_to_problem(path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let Some(at) = problems::first_problem(path, line, &cx.views()) else {
            return;
        };
        let at = JumpTarget {
            at,
            end: None,
            center: true,
            utf16: false,
        };
        let (path, cause) = (path.clone(), JumpCause::Jump);
        cx.send(TextsMsg::MoveCaret { path, at, cause });
    }

    /// Файл или папка `old` переехали: свои замечания о файлах под ней забыты.
    fn moved(&mut self, old: &Path, cx: &mut Cx<Self>) {
        let gone: Vec<PathBuf> = (self.check_problems.iter())
            .map(|(path, _)| path)
            .filter(|path| path.starts_with(old))
            .cloned()
            .collect();
        for path in gone {
            self.check_problems.remove(&path, cx);
        }
    }

    /// Проект сменился: прежние свои замечания и очередь забыты, новый проверяется весь.
    fn project(&mut self, cx: &mut Cx<Self>) {
        let root = cx
            .read::<Project>(&())
            .filter(|root| !root.as_os_str().is_empty());
        if self.root.as_ref() == root {
            return;
        }
        self.root = root.cloned();
        self.forget(cx);
        self.check_scope(cx);
    }
}

impl CheckProblemsState {
    /// Места - к тексту `revision` по правкам `edits`; замечание, чьё начало заменено, убрано.
    /// Журнал правок прежнего текста не помнит - места остаются.
    fn shift_with_edits(&mut self, revision: u64, edits: Option<Vec<pepe_core::TextChange>>) {
        self.revision = Some(revision);
        let Some(edits) = edits else {
            return;
        };
        self.problems.retain_mut(|problem| {
            let span = (problem.start, problem.end);
            let span =
                pepe_lib::lang::syntax::edit_tracking::moved_span(span, &edits, |spot| spot.chars);
            if let Some((start, end)) = span {
                (problem.start, problem.end) = (start, end);
            }

            span.is_some()
        });
    }
}

/// Имя срока в трассе.
const CHECK_DEADLINE: &str = "проверка";

impl Component for Diag {
    const ID: ComponentId = ComponentId::Diag;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::Project,
        ViewTypeId::CheckSettings,
    ];
    type Msg = DiagMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: DiagMsg, cx: &mut Cx<Self>) {
        match msg {
            DiagMsg::Fixes { path } => self.request_fixes(&path, cx),
            DiagMsg::Mark { path, line } => Self::jump_to_problem(&path, line, cx),
            DiagMsg::ChecksFinished { generation, answer } => self.checked(generation, answer, cx),
            DiagMsg::FixesReceived(asked, reply) => self.receive_fixes(asked, reply, cx),
            DiagMsg::FixChosen(asked, reply) => self.chosen(asked, reply, cx),
            DiagMsg::FixResolved(asked, reply) => Self::resolved(&asked, reply, cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::PointerMoved(over)) => self.pointer_moved(over.as_ref(), cx),
            Event::Exec(ExecEvent::UserInput(UserInputKind::Key)) => {
                _ = self.hovered_problem.remove(&(), cx)
            }
            Event::FileOps(FileOpsEvent::Moved { old, .. }) => self.moved(old, cx),
            Event::Disk(DiskEvent::Changed {
                paths, moved, all, ..
            }) => {
                let scope = *all || !moved.is_empty();
                if scope || !paths.is_empty() {
                    self.disk_changed(paths, scope, cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => self.text(path, cx),
            ViewId::Project(()) => self.project(cx),
            ViewId::CheckSettings(()) => {
                let version = cx.views().version::<CheckSettings>(&());
                if std::mem::replace(&mut self.checks_version, version) != version {
                    self.forget(cx);
                    self.check_scope(cx);
                }
            }
            _ => {}
        }
    }

    /// Проверка после затихшего набора.
    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: self.queue.due()?,
            redraw: RedrawNeed::Nothing,
            name: CHECK_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.check_settled(cx);
    }

    /// Свои замечания, очередь проверок и волна у имён остаются; подсказка и вопросы об
    /// исправлениях забыты.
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
