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
    files::view::{FileDecorations, NamePaintView},
    servers::view::{Problems, ProblemsView},
    system::DiskStamp,
    texts::{
        msg::{Aim, Cause, Over, TextsEvent, TextsMsg},
        view::{Decorations, Journal, Text},
    },
};
use checks::Queue;
use msg::{Asked, DiagMsg};
use problems::{merged, problems_at};
use view::{CheckProblems, FaultView, HoveredProblem};

/// Открытый текст: подчёркивания и отметки его замечаний.
struct Marks;

/// Замечания своих проверок к файлу.
struct Found {
    /// К какому тексту места; `None` - к файлу на диске.
    revision: Option<u64>,
    problems: Vec<Problem>,
}

/// Волна под именами файлов с замечаниями.
struct Names;

struct Tip(FaultView);

pub struct Diag {
    /// Корень открытого проекта, чьи файлы проверяются.
    root: Option<PathBuf>,
    /// Версия проверок из настроек, по которым идут задания.
    checks: Option<u64>,
    marks: TrackedMap<Marks>,
    /// Ревизия и отметка диска открытого текста, после которых его проверка уже назначена: вне
    /// отметок, чтобы правка не сводила их лишний раз.
    seen: BTreeMap<PathBuf, (u64, Option<DiskStamp>)>,
    found: TrackedMap<Found>,
    names: TrackedMap<Names>,
    tip: TrackedMap<Tip>,
    queue: Queue,
    /// Последний вопрос об исправлениях: ответы на прежние не нужны.
    asked: Option<Asked>,
    /// Исправления в списке выбора.
    offered: Vec<Fix>,
}

views_from_state! { Diag {
    marks: Marks[path: PathBuf] => { Decorations((ComponentId::Diag, path)) }
    found: Found[path: PathBuf] => { CheckProblems(path) }
    names: Names[id: ComponentId] => { FileDecorations(id) }
    tip: Tip[id: ()] => { HoveredProblem(id) }
} }

impl ComputeView<Decorations> for Marks {
    fn compute_view(&self, path: &PathBuf, seen: &mut TrackingReader) -> TextDecorations {
        let (served, own) = (
            seen.read::<Problems>(path),
            seen.read::<CheckProblems>(path),
        );
        if served.is_none() && own.is_none() {
            return TextDecorations::default();
        }
        // Места сервера - к тексту, который он сдвинул: правка сводит отметки раз, после сдвига.
        let snapshot = match served.and_then(ProblemsView::text) {
            Some(snapshot) => snapshot,
            None => match seen.read::<Text>(path) {
                Some(text) => &text.snapshot,
                None => return TextDecorations::default(),
            },
        };
        let all = merged(served, own.map(|own| &**own), snapshot);
        let last = snapshot.line_count().saturating_sub(1);
        let (problems, starts) = problems::marks(&all, last);

        TextDecorations {
            problems,
            starts,
            ..TextDecorations::default()
        }
    }
}

impl ComputeView<CheckProblems> for Found {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> Arc<[Problem]> {
        self.problems.as_slice().into()
    }
}

impl ComputeView<FileDecorations> for Names {
    /// Файлы с замечаниями серверов и своих проверок, открытые и нет.
    fn compute_view(&self, _: &ComponentId, seen: &mut TrackingReader) -> NamePaintView {
        let served: Vec<PathBuf> = seen.ids::<Problems>().cloned().collect();
        let own: Vec<PathBuf> = seen.ids::<CheckProblems>().cloned().collect();
        let mut flagged: Vec<(PathBuf, bool)> = Vec::new();
        for path in served.into_iter().chain(own) {
            let served = seen
                .read::<Problems>(&path)
                .into_iter()
                .flat_map(|it| it.iter());
            let mut error = served
                .map(|(_, _, problem)| problem.error)
                .collect::<Vec<_>>();
            let own = seen
                .read::<CheckProblems>(&path)
                .into_iter()
                .flat_map(|it| it.iter());
            error.extend(own.map(|problem| problem.error));
            if !error.is_empty() {
                flagged.push((path, error.contains(&true)));
            }
        }
        flagged.sort_unstable();
        flagged.dedup();

        NamePaintView::Problems(flagged.into())
    }
}

impl ComputeView<HoveredProblem> for Tip {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> FaultView {
        self.0.clone()
    }
}

impl Default for Diag {
    fn default() -> Self {
        Diag {
            root: None,
            checks: None,
            marks: TrackedMap::default(),
            seen: BTreeMap::new(),
            found: TrackedMap::default(),
            names: TrackedMap::with_initial([(ComponentId::Diag, Names)]),
            tip: TrackedMap::default(),
            queue: Queue::default(),
            asked: None,
            offered: Vec::new(),
        }
    }
}

impl Diag {
    /// Текст `path` открыт, правлен, записан или закрыт: свои замечания едут за правками;
    /// правленый - проверяется, когда набор затихнет.
    fn text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            self.marks.remove(path, cx);
            self.seen.remove(path);
            if let Some(found) = self.found.get_mut(path, cx) {
                found.revision = None;
            }
            if self.tip.get(&()).is_some_and(|tip| tip.0.path == *path) {
                self.tip.remove(&(), cx);
            }
            return;
        };
        let revision = text.revision();
        let seen = (revision, text.disk);
        let fresh = self.seen.insert(path.clone(), seen) != Some(seen);
        if self.marks.get(path).is_none() {
            self.marks.insert(path.clone(), Marks, cx);
        }
        if self
            .found
            .get(path)
            .is_some_and(|it| it.revision != Some(revision))
        {
            let journal = cx.read::<Journal>(path);
            if let Some(found) = self.found.get_mut(path, cx) {
                found.follow(revision, journal.and_then(|it| it.since(found.revision?)));
            }
        }
        if fresh && text.supported {
            self.queue.soon(cx, path);
        }
    }

    /// Указатель над текстом: над свободной зоной - замечания под символом, если он не за
    /// концом строки; над отметкой строки - её замечания. Тот же текст подсказку не двигает.
    fn over(&mut self, over: Option<&Over>, cx: &mut Cx<Self>) {
        let tip = over.and_then(|over| {
            let text = match (over.mark, over.spot) {
                (Some(line), _) => problems::mark_text(&over.path, line, &cx.views()),
                (None, Some(spot)) => problems_at(&over.path, spot, &cx.views()),
                (None, None) => None,
            };
            let (text, error) = text?;
            let at = crate::exec::view::Point {
                y: over.at.y + 4.0,
                ..over.at
            };
            let path = over.path.clone();

            Some(FaultView {
                path,
                at,
                text,
                error,
            })
        });
        let same = |tip: &FaultView| self.tip.get(&()).is_some_and(|it| it.0.text == tip.text);
        match tip {
            Some(tip) if same(&tip) => {}
            Some(tip) => _ = self.tip.insert((), Tip(tip), cx),
            None => _ = self.tip.remove(&(), cx),
        }
    }

    /// Нажата отметка замечаний строки `line`: курсор - к первой ошибке (иначе предупреждению)
    /// этой строки, строка - в середину экрана.
    fn mark(path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let Some(at) = problems::first(path, line, &cx.views()) else {
            return;
        };
        let at = Aim {
            at,
            end: None,
            center: true,
            utf16: false,
        };
        let (path, cause) = (path.clone(), Cause::Jump);
        cx.send(TextsMsg::Go { path, at, cause });
    }

    /// Файл или папка `old` переехали: свои замечания о файлах под ней забыты.
    fn moved(&mut self, old: &Path, cx: &mut Cx<Self>) {
        let gone: Vec<PathBuf> = (self.found.iter())
            .map(|(path, _)| path)
            .filter(|path| path.starts_with(old))
            .cloned()
            .collect();
        for path in gone {
            self.found.remove(&path, cx);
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
        self.scope(cx);
    }
}

impl Found {
    /// Места - к тексту `revision` по правкам `moves`; замечание, чьё начало заменено, снято.
    /// Журнал правок прежнего текста не помнит - места остаются.
    fn follow(&mut self, revision: u64, moves: Option<Vec<pepe_core::TextChange>>) {
        self.revision = Some(revision);
        let Some(moves) = moves else {
            return;
        };
        self.problems.retain_mut(|problem| {
            let span = (problem.start, problem.end);
            let span = pepe_lib::lang::syntax::follow::moved_span(span, &moves, |spot| spot.chars);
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
            DiagMsg::Fixes { path } => self.offer(&path, cx),
            DiagMsg::Mark { path, line } => Self::mark(&path, line, cx),
            DiagMsg::Checked { generation, answer } => self.checked(generation, answer, cx),
            DiagMsg::Offered(asked, reply) => self.offered(asked, reply, cx),
            DiagMsg::Chosen(asked, reply) => self.chosen(asked, reply, cx),
            DiagMsg::Resolved(asked, reply) => Self::resolved(&asked, reply, cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::Over(over)) => self.over(over.as_ref(), cx),
            Event::Exec(ExecEvent::UserInput(UserInputKind::Key)) => _ = self.tip.remove(&(), cx),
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
                if std::mem::replace(&mut self.checks, version) != version {
                    self.forget(cx);
                    self.scope(cx);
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
        self.ripe(cx);
    }

    /// Свои замечания, очередь проверок и волна у имён остаются; подсказка и вопросы об
    /// исправлениях забыты.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Diag {
            root: self.root.take(),
            checks: self.checks,
            marks: std::mem::take(&mut self.marks),
            seen: std::mem::take(&mut self.seen),
            found: std::mem::take(&mut self.found),
            names: std::mem::take(&mut self.names),
            queue: std::mem::take(&mut self.queue),
            ..Diag::default()
        };
    }
}
