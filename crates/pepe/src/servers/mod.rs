//! Серверы языка: команды и процессы, тексты, которые они знают, вопросы к ним, их ответы.
//! Говорит с серверами только этот компонент.

mod ask;
mod follow;
pub mod msg;
mod questions;
mod start;
mod text_info;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::merge_changes;
use pepe_lib::{
    hints::breadcrumbs,
    infra::panics::NOTICE,
    lsp::{
        self, Program, Progress,
        registry::{self, Install, ServerOverride},
        server_progress::{ProgressUpdate, ServerProgress},
        sync::range_change,
    },
};
use pepe_ui::{
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use crate::{
    config::view::{Language, Languages, ToolCommands},
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, QuestionId, RedrawNeed, Reply,
        Responder, Service, TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        view::{Activity, ActivityView, Project, WorkIndicator, WorkIndicators},
        views_from_state,
        work::{
            Answer, Invalidation, Query, RequestSlot, Subscription, SubscriptionSender,
            SubscriptionSource, WorkQueue,
        },
    },
    requirements::{
        Requirements,
        msg::{RequirementAnswer, RequirementQuestion},
    },
    status::msg::StatusMsg,
    system::{
        DocumentNotice, KnownServerFeatures, ServerAnswer, ServerEvent, ServerReply, ServerStart,
        System,
    },
    texts::view::{Decorations, Journal, Text, TextView},
};
use msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse, ServersMsg, TextAnswer};
use text_info::{FileProblems, OutlineState, Tokens};
use view::{
    LanguageServer, LanguageServerView, Outline, OutlineView, Problems, ServerActivity,
    ServerActivityView, ServerState,
};

/// Пауза набора, после которой правка уходит серверу.
const TYPING_DELAY: Duration = Duration::from_millis(300);

/// Сервер, проживший меньше, падает при запуске: сам он не поднимается.
const SHORT_LIFE: Duration = Duration::from_secs(60);

const TYPING_DEADLINE: &str = "пауза набора";

/// Что делается, чтобы у модуля языка был сервер.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ServerStage {
    Idle,
    /// `Requirements` спрошен, можно ли ставить.
    AwaitingPermission,
    /// Команда находится или ставится.
    Providing,
    /// Сервер не поставился, не начал работу или упал сразу: его поднимают просьба о местах,
    /// другая команда в настройках и смена проекта.
    Deferred,
}

struct LanguageModule {
    /// Запись настроек, по которой готовится команда.
    config: ServerOverride,
    /// Готовая команда; пустая - сервера нет.
    command: Option<Program>,
    stage: ServerStage,
}

/// Процесс сервера и тексты, которые он знает.
struct RunningServer {
    sub: Subscription,
    started: Instant,
    /// `None` - на приветствие не ответил.
    known_features: Option<Box<KnownServerFeatures>>,
    indexing: ServerProgress,
    /// С какого времени он без перерыва занят.
    busy: Option<Instant>,
    percent: Option<u64>,
    sent_texts: BTreeMap<PathBuf, SentText>,
}

/// Текст, отправленный серверу.
struct SentText {
    revision: u64,
    /// С открытия у сервера не правился и на диске не менялся: закрытие его ответов не трогает.
    unchanged: bool,
}

/// Вопрос, который ждёт сервера или текста у него.
struct WaitingQuestion {
    question: ServerQuestion,
    responder: Responder<Servers>,
    since: Instant,
    /// Модуль языка.
    module: usize,
}

#[derive(Default)]
struct WaitingQuestions(Vec<WaitingQuestion>);

pub struct Servers {
    modules: TrackedMap<LanguageModule>,
    processes: TrackedMap<RunningServer>,
    waiting: TrackedMap<WaitingQuestions>,
    /// Правленые тексты и конец паузы набора.
    due: BTreeMap<PathBuf, Instant>,
    /// Открытия текстов, ради которых серверы уже готовились.
    prepared_for: BTreeMap<PathBuf, u64>,
    problems: TrackedMap<FileProblems>,
    outlines: TrackedMap<OutlineState>,
    tokens: TrackedMap<Tokens>,
    /// Корень проекта запущенных серверов.
    root: Option<PathBuf>,
    /// Открыт чужой код.
    review: bool,
}

views_from_state! { Servers {
    modules: LanguageModule[module: usize] => { LanguageServer(module) }
    processes: RunningServer[command: Program] => { ServerActivity(command) }
    waiting: WaitingQuestions[id: ()] => { Activity(ComponentId::Servers) }
    problems: FileProblems[path: PathBuf] => { Problems(path) }
    outlines: OutlineState[path: PathBuf] => { Outline(path) }
    tokens: Tokens[path: PathBuf] => { Decorations((ComponentId::Servers, path)) }
} }

impl ComputeView<LanguageServer> for LanguageModule {
    fn compute_view(&self, _: &usize, views: &mut TrackingReader) -> LanguageServerView {
        let command = self.command.as_ref();
        let running = command.and_then(|command| views.read::<ServerActivity>(command));
        let state = match (self.stage, command) {
            (ServerStage::Providing, _) => ServerState::Preparing,
            (_, Some(command)) if command.is_empty() => ServerState::Absent,
            _ if running.is_some() => ServerState::Running,
            _ => ServerState::Waits,
        };
        let ready = running.filter(|it| it.ready);

        LanguageServerView {
            state,
            name: ready.and_then(|_| lsp::server_name(command?)),
            symbols: ready.is_some_and(|it| it.symbols),
            project_indexed: ready.is_some_and(|it| it.busy.is_none_or(|(_, first)| !first)),
        }
    }
}

impl ComputeView<ServerActivity> for RunningServer {
    fn compute_view(&self, _: &Program, _: &mut TrackingReader) -> ServerActivityView {
        ServerActivityView {
            ready: self.known_features.is_some(),
            symbols: self
                .known_features
                .as_ref()
                .is_some_and(|it| it.features.symbols),
            busy: self.busy.map(|since| (since, self.is_indexing())),
            percent: self.percent,
        }
    }
}

impl ComputeView<Activity> for WaitingQuestions {
    /// Чтение проекта важнее вопроса о местах, а тот - дальнейшей индексации; значок работы
    /// вопроса, который ушёл серверу, показан сам.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<ActivityView> {
        let all: Vec<_> = views.ids::<ServerActivity>().collect();
        let all = all
            .into_iter()
            .filter_map(|id| views.read::<ServerActivity>(id));
        let busy: Vec<_> = all.filter_map(|it| Some((it.busy?, it.percent))).collect();
        let work = |indicator, first| {
            let mine = busy.iter().filter(|((_, scan), _)| *scan == first);
            let found = mine.min_by_key(|((since, _), _)| *since)?;
            let &((since, _), percent) = found;

            Some(ActivityView {
                indicator,
                since,
                percent,
            })
        };
        let mut started = |wait: &&WaitingQuestion| {
            let served = views.read::<LanguageServer>(&wait.module);

            matches!(wait.question.kind, QuestionKind::Locations(..))
                && served.is_some_and(|it| it.state == ServerState::Running)
        };
        let wanted = self.0.iter().find(&mut started).map(|wait| ActivityView {
            indicator: WorkIndicator::QueryingServer,
            since: wait.since,
            percent: None,
        });
        if let Some(hovered) = work(WorkIndicator::ScanningProject, true).or(wanted) {
            return Some(hovered);
        }
        let works = views.read::<WorkIndicators>(&()).into_iter().flatten();
        let asked = works
            .into_iter()
            .any(|(indicator, _)| *indicator == WorkIndicator::QueryingServer);

        work(WorkIndicator::IndexingUsages, false).filter(|_| !asked)
    }
}

impl Default for Servers {
    fn default() -> Self {
        Servers {
            modules: TrackedMap::default(),
            processes: TrackedMap::default(),
            waiting: TrackedMap::with_initial([((), WaitingQuestions::default())]),
            due: BTreeMap::new(),
            prepared_for: BTreeMap::new(),
            problems: TrackedMap::default(),
            outlines: TrackedMap::default(),
            tokens: TrackedMap::default(),
            root: None,
            review: false,
        }
    }
}

struct ServerSubscription(ServerStart);

impl SubscriptionSource for ServerSubscription {
    type Item = ServerEvent;

    fn open(self, system: &dyn System, feed: SubscriptionSender<ServerEvent>) {
        system.start_server(self.0, feed);
    }
}

impl RunningServer {
    /// Вопросы обо всём проекте придержаны: первое чтение проекта не кончилось.
    fn is_indexing(&self) -> bool {
        self.indexing.busy() && !self.indexing.project_indexed
    }

    fn note(&self, invalidation: Invalidation, note: DocumentNotice, cx: &mut Cx<Servers>) {
        let server = self.sub.id();
        cx.notify(&self.sub, invalidation, move |system| {
            system.notify_server(server, note)
        });
    }

    /// Нынешний текст отправлен; `false` - сервер его уже знал.
    fn send(
        &mut self,
        path: &PathBuf,
        (text, language): (&TextView, Language),
        cx: &mut Cx<Servers>,
    ) {
        let Some(known_features) = &self.known_features else {
            return;
        };
        let (revision, snapshot) = (text.revision(), text.snapshot.clone());
        let known = self.sent_texts.get(path).map(|sent| sent.revision);
        if known == Some(revision) {
            return;
        }
        let (note, invalidation, same) = match known {
            Some(known) => {
                let journal = cx.read::<Journal>(path);
                let part = range_change(
                    known_features.features.sync,
                    known,
                    &snapshot,
                    |known, most| merge_changes(&journal?.changes_since(known)?, most),
                );
                let note = DocumentNotice::Change {
                    text: snapshot,
                    part,
                };

                (note, Invalidation::File(path.clone()), false)
            }
            None => {
                let note = DocumentNotice::Open {
                    text: snapshot,
                    language: language.id(),
                };

                (note, Invalidation::Nothing, !text.dirty)
            }
        };
        self.note(invalidation, note, cx);
        self.sent_texts.insert(
            path.clone(),
            SentText {
                revision,
                unchanged: same,
            },
        );
    }

    fn knows(&self, path: &Path, revision: u64) -> bool {
        self.sent_texts
            .get(path)
            .is_some_and(|it| it.revision == revision)
    }
}

impl Service for Servers {
    type Question = ServerQuestion;
    type Reply = ServerResponse;

    fn question_msg(question: ServerQuestion, responder: Responder<Servers>) -> ServersMsg {
        ServersMsg::Ask(question, responder)
    }

    fn withdrawn_msg(id: QuestionId) -> ServersMsg {
        ServersMsg::Withdrawn(id)
    }
}

/// Место запроса работ и вопроса `Requirements` о сервере модуля.
fn slot(module: usize) -> RequestSlot {
    RequestSlot::for_file("server", Path::new(Language::MODULES[module]))
}

fn refuse(responder: Responder<Servers>, why: NoAnswerReason, cx: &mut Cx<Servers>) {
    cx.answer(responder, Reply::Answered(ServerResponse::Refused(why)));
}

/// Отказ сервера и каким сочетанием его поднять.
fn restart_hint(failure: &str, cx: &Cx<Servers>) -> String {
    let key = &cx.style().keys.get(KeyAction::CodeDefinition);

    Phrase::ServerRestartsBy {
        failure: &failure,
        key,
    }
    .to_string()
}

/// Открытые тексты, которые разбирают, и их языки.
fn texts<'a>(
    cx: &Cx<'a, Servers>,
) -> impl Iterator<Item = (&'a PathBuf, &'a TextView, Language)> + use<'a> {
    let views = cx.views();

    views.ids::<Text>().filter_map(move |path| {
        let text = views.read::<Text>(path)?;

        Some((path, text, server_language(text)?))
    })
}

/// Язык, сервер которого знает текст: нетекст и слишком большой текст ему не показывают.
fn server_language(text: &TextView) -> Option<Language> {
    text.parsed_as().filter(|_| text.supported)
}

impl Component for Servers {
    const ID: ComponentId = ComponentId::Servers;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::Languages,
        ViewTypeId::ToolCommands,
        ViewTypeId::Text,
    ];
    type Msg = ServersMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ServersMsg, cx: &mut Cx<Self>) {
        match msg {
            ServersMsg::Ask(question, responder) => self.asked(question, responder, cx),
            ServersMsg::Withdrawn(id) => {
                if let Some(waiting) = self.waiting.get_mut(&(), cx) {
                    waiting.0.retain(|wait| wait.responder.id() != id);
                }
            }
            ServersMsg::Review => self.review = true,
            ServersMsg::RequirementAnswered(module, said) => self.allowed(module, said, cx),
            ServersMsg::ProgramFound(module, command) => self.provided(module, command, cx),
            ServersMsg::ProcessEvent(command, signal) => self.handle_signal(command, signal, cx),
            ServersMsg::TextInfoReceived {
                path,
                revision,
                answer,
            } => self.text_info_received(path, revision, answer, cx),
        }
    }

    /// Изменение снаружи на диске: серверам ничего не уходит, их ответы о ней устарели.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        let Event::Disk(DiskEvent::Changed { paths, all, .. }) = event else {
            return;
        };
        for command in self.processes.ids() {
            let Some(process) = self.processes.get_mut(&command, cx) else {
                continue;
            };
            for (path, sent) in &mut process.sent_texts {
                sent.unchanged &= !all && !paths.contains(path);
            }
            if *all {
                cx.invalidate_answers(process.sub.queue(), Invalidation::All);
            }
            for path in paths {
                cx.invalidate_answers(process.sub.queue(), Invalidation::File(path.clone()));
            }
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => self.changed_text(path, cx),
            ViewId::Project(()) => {
                let root = cx.read::<Project>(&());
                if self.root.as_ref() == root {
                    return;
                }
                self.root = root.cloned();
                for command in self.processes.ids() {
                    self.remove_process(&command, cx);
                }
                for module in self.modules.ids() {
                    if self
                        .modules
                        .get(&module)
                        .is_some_and(|it| it.stage == ServerStage::Deferred)
                    {
                        self.stage(module, ServerStage::Idle, cx);
                    }
                }
                self.prepare_all(cx);
            }
            _ => self.settings_changed(cx),
        }
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: *self.due.values().min()?,
            redraw: RedrawNeed::Nothing,
            name: TYPING_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        let ripe = self.due.iter().filter(|(_, at)| **at <= now);
        for path in ripe.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            self.sync_text(&path, cx);
        }
        self.retry(cx);
    }

    /// Процессы останавливаются вместе с состоянием; готовые команды и серверы, которые ждут
    /// просьбы, остаются.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Servers {
            modules: std::mem::take(&mut self.modules),
            root: self.root.take(),
            review: self.review,
            ..Servers::default()
        };
        for module in self.modules.ids() {
            let asks = |it: &LanguageModule| {
                matches!(
                    it.stage,
                    ServerStage::AwaitingPermission | ServerStage::Providing
                )
            };
            if self.modules.get(&module).is_some_and(asks) {
                self.stage(module, ServerStage::Idle, cx);
            }
        }
    }
}
