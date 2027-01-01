//! Серверы языка: находит и запускает их, отправляет им тексты и вопросы, публикует их ответы.
//! С серверами общается только этот компонент.

mod ask;
mod follow;
pub mod msg;
mod questions;
mod start;
mod text_info;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use lsp_types::FileChangeType;
use pepe_core::merge_changes;
use pepe_lib::{
    infra::failure::Failure,
    lsp::{
        self, Program, Progress,
        registry::{self, Install, ServerOverride},
        server_progress::{ProgressUpdate, ServerProgress},
        sync::range_change,
    },
    viewers::markdown_page::is_own_page,
};
use pepe_ui::{
    draw::parts::{StatusPart, StatusSlot, WorkLook},
    keys::KeyAction,
    text::{Phrase, UiText, Wording, shown},
};

use crate::{
    config::view::{Language, Languages, ToolCommands},
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, QuestionId, RedrawNeed, Reply,
        Responder, Service, TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        view::{Area, AreaId, AreaKey, Project, WorkId, WorkRank, WorkView, Works},
        views_from_state,
        work::{
            Answer, Invalidation, Query, RequestSlot, Subscription, SubscriptionSender,
            SubscriptionSource, WorkQueue,
        },
    },
    panes::view::current_text,
    requirements::{
        Requirements,
        msg::{RequirementAnswer, RequirementQuestion},
    },
    settings_screen::msg::SettingsScreenMsg,
    status::{
        msg::StatusEvent,
        view::{StatusParts, StatusSubject},
    },
    system::{
        DocumentNotice, KnownServerFeatures, ServerAnswer, ServerEvent, ServerReply, ServerStart,
        System,
    },
    texts::{
        msg::TextsEvent,
        view::{Decorations, Journal, Text, TextView},
    },
};
use msg::{
    NoAnswerReason, ProjectSymbolsQuestion, Question, QuestionKind, ServerQuestion, ServerResponse,
    ServersMsg, TextAnswer,
};
use text_info::{FileProblems, OutlineState, Tokens};
use view::{
    LanguageServer, LanguageServerView, Outline, OutlineView, Problems, ServerActivity,
    ServerActivityView, ServerState, TEXT_READ_TIME, TYPING_DELAY,
};

/// Сервер, проработавший меньше, считается упавшим при запуске: сам он не перезапускается.
const SHORT_LIFE: Duration = Duration::from_secs(60);

const TYPING_DEADLINE: &str = "пауза набора";

/// Сколько просьба, которая ждала запуска сервера, ждёт от готового начала чтения проекта: он сообщает
/// о нём уже после готовности, а до конца чтения ответил бы "ничего нет".
pub(crate) const FIRST_WORK_DELAY: Duration = Duration::from_millis(500);
const FIRST_WORK_DEADLINE: &str = "начало чтения проекта";

/// Через сколько после последней потери событий серверы запускаются заново: теряются они, пока
/// меняются тысячи файлов, и потери идут подряд.
pub(crate) const LOST_EVENTS_DELAY: Duration = Duration::from_secs(3);
const RESTART_DEADLINE: &str = "серверы заново";

/// Этап подготовки сервера модуля языка.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ServerStage {
    Idle,
    /// Ждём ответа `Requirements`, есть ли чем устанавливать.
    AwaitingPrograms,
    /// Команда ищется или устанавливается.
    Providing,
    /// Сервер не установился, не начал работу или сразу упал. Его запустят вопрос о местах, другая
    /// команда в настройках или смена проекта.
    Deferred,
}

struct LanguageModule {
    /// Настройки, по которым готовится команда.
    config: ServerOverride,
    /// Готовая команда; пустая - сервера нет.
    command: Option<Program>,
    stage: ServerStage,
}

/// Процесс сервера и тексты, которые он знает.
struct RunningServer {
    subscription: Subscription,
    started_at: Instant,
    /// `None` - сервер ещё не ответил на `initialize`.
    known_features: Option<Box<KnownServerFeatures>>,
    indexing: ServerProgress,
    /// Когда сервер стал готов, пока он ещё может начать чтение проекта.
    awaiting_work_since: Option<Instant>,
    /// С какого времени сервер занят без перерыва.
    busy: Option<Instant>,
    /// Название и пояснение каждой идущей работы по её метке; пусто, если отладка выключена.
    work_descriptions: BTreeMap<String, (String, String)>,
    sent_texts: BTreeMap<PathBuf, SentText>,
}

/// Текст, отправленный серверу.
struct SentText {
    /// Язык, на котором его открыли у сервера.
    language: Language,
    revision: u64,
    sent_at: Instant,
    /// Текст с открытия у сервера не правился и на диске не менялся: при закрытии сохранённые
    /// ответы о нём остаются верны.
    unchanged: bool,
}

/// Вопрос, который ждёт, пока сервер запустится или узнает текст.
struct WaitingQuestion {
    question: ServerQuestion,
    responder: Responder<Servers>,
    asked_at: Instant,
    /// Модуль языка.
    module: usize,
}

#[derive(Default)]
struct WaitingQuestions(Vec<WaitingQuestion>);

/// Язык открытого текста в строке состояния.
struct LanguageLabel;

pub struct Servers {
    modules: TrackedMap<LanguageModule>,
    processes: TrackedMap<RunningServer>,
    waiting_questions: TrackedMap<WaitingQuestions>,
    /// Для каждого текста с неотправленной правкой - когда кончится пауза набора.
    typing_deadlines: BTreeMap<PathBuf, Instant>,
    /// Номера открытий и языки текстов, для которых сервер уже готовили.
    prepared_for: BTreeMap<PathBuf, (u64, Language)>,
    problems: TrackedMap<FileProblems>,
    outlines: TrackedMap<OutlineState>,
    tokens: TrackedMap<Tokens>,
    /// Открытые тексты: у каждого в строке состояния назван язык.
    language_labels: TrackedMap<LanguageLabel>,
    /// Корень проекта запущенных серверов.
    root: Option<PathBuf>,
    /// Включённые модули языков и команды, по которым серверы уже готовили.
    applied_settings: Option<(BTreeSet<usize>, Arc<[ServerOverride]>)>,
    /// Окно открыто для просмотра чужого кода.
    review: bool,
    /// Когда запустить серверы заново: события о файлах потеряны, и что сменилось, не узнать.
    restart_at: Option<Instant>,
}

views_from_state! { Servers {
    modules: LanguageModule[module: usize] => { LanguageServer(module) }
    processes: RunningServer[command: Program] => { ServerActivity(command) }
    waiting_questions: WaitingQuestions[id: ()] => { Works(ComponentId::Servers) }
    problems: FileProblems[path: PathBuf] => { Problems(path) }
    outlines: OutlineState[path: PathBuf] => { Outline(path) }
    tokens: Tokens[path: PathBuf] => { Decorations((ComponentId::Servers, path)) }
    language_labels: LanguageLabel[path: PathBuf] => {
        StatusParts((ComponentId::Servers, StatusSubject::File(path))),
    }
} }

impl ComputeView<StatusParts> for LanguageLabel {
    /// Язык текста и имя сервера, который о нём отвечает.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> Vec<StatusPart> {
        let Some(text) = views.read::<Text>(path).filter(|text| text.is_supported) else {
            return Vec::new();
        };
        let language = text.language();
        // Язык страницы самого редактора не выбирают.
        if language.is_none() && is_own_page(path) {
            return Vec::new();
        }
        let module = language.map(Language::module);
        let server = module.and_then(|module| views.read::<LanguageServer>(&module));
        let server = server.and_then(|server| server.name.as_ref());
        let label: Wording = match language {
            Some(language) => Phrase::LanguageIs {
                language: language.title().into(),
                server: server.map(shown),
            }
            .into(),
            None => UiText::PlainText.into(),
        };
        let list = AreaKey {
            component: ComponentId::SettingsScreen,
            area: AreaId::FileLanguages,
        };

        vec![StatusPart {
            has_dot: server.is_some(),
            is_open: views.read::<Area>(&list).is_some(),
            ..StatusPart::new(StatusSlot::Language, label).clickable()
        }]
    }
}

impl ComputeView<LanguageServer> for LanguageModule {
    fn compute_view(&self, _: &usize, views: &mut TrackingReader) -> LanguageServerView {
        let command = self.command.as_ref();
        let activity = command.and_then(|command| views.read::<ServerActivity>(command));
        let state = match (self.stage, command) {
            (ServerStage::Providing, _) => ServerState::Preparing,
            (_, Some(command)) if command.is_empty() => ServerState::Absent,
            _ if activity.is_some() => ServerState::Running,
            _ => ServerState::Waits,
        };
        let ready_activity = activity.filter(|activity| activity.is_ready);

        LanguageServerView {
            state,
            name: ready_activity.and_then(|_| lsp::server_name(command?)),
            symbols: ready_activity.is_some_and(|activity| activity.symbols),
            formats_ranges: ready_activity.is_none_or(|activity| activity.formats_ranges),
            project_indexed: ready_activity.is_some_and(|activity| {
                activity
                    .busy
                    .is_none_or(|(_, is_first_scan)| !is_first_scan)
            }),
        }
    }
}

impl ComputeView<ServerActivity> for RunningServer {
    fn compute_view(&self, _: &Program, _: &mut TrackingReader) -> ServerActivityView {
        let features = self.known_features.as_ref().map(|it| &it.features);

        ServerActivityView {
            process: self.subscription.id(),
            is_ready: features.is_some(),
            symbols: features.is_some_and(|it| it.symbols),
            formats_ranges: features.is_some_and(|it| it.formats_ranges),
            project_symbols: features.is_some_and(|it| it.project_symbols),
            busy: self.busy.map(|started_at| (started_at, self.is_indexing())),
            percent: self.indexing.share(),
            works: self.works(),
        }
    }
}

impl ComputeView<Works> for WaitingQuestions {
    /// Занятые серверы и вопросы, которые ждут запущенного сервера. Вопрос, который уже ушёл
    /// серверу, - запрос в очереди работ и показан сам.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Vec<WorkView> {
        let work = |number, label, rank, since| WorkView {
            id: WorkId {
                component: ComponentId::Servers,
                number,
            },
            label,
            look: WorkLook::Ring,
            rank,
            since,
            percent: None,
            can_stop: false,
            steps: None,
        };
        let servers: Vec<_> = views.ids::<ServerActivity>().collect();
        let mut works: Vec<WorkView> = (servers.into_iter())
            .filter_map(|server| {
                let activity = views.read::<ServerActivity>(server)?;
                let (since, is_first_scan) = activity.busy?;
                let (label, rank) = match is_first_scan {
                    true => (UiText::WorkIndexing, WorkRank::Preparing),
                    false => (UiText::WorkReferencing, WorkRank::Background),
                };

                let steps = || {
                    let name = pepe_lib::lsp::server_name(server).unwrap_or_default();
                    let works = activity.works.as_deref().unwrap_or_default();

                    format!("{name} {works}").into()
                };

                Some(WorkView {
                    percent: activity.percent,
                    steps: pepe_lib::infra::log::is_debug().then(steps),
                    ..work(activity.process.into(), label, rank, since)
                })
            })
            .collect();
        for waiting_question in &self.0 {
            let server = views.read::<LanguageServer>(&waiting_question.module);
            let is_running = server.is_some_and(|server| server.state == ServerState::Running);
            if is_running && waiting_question.question.kind.starts_server() {
                let (label, rank) = (UiText::WorkDefining, WorkRank::Requested);
                let number = waiting_question.responder.id().into();
                works.push(work(number, label, rank, waiting_question.asked_at));
            }
        }

        works
    }
}

impl Default for Servers {
    fn default() -> Self {
        Servers {
            modules: TrackedMap::default(),
            processes: TrackedMap::default(),
            waiting_questions: TrackedMap::with_initial([((), WaitingQuestions::default())]),
            typing_deadlines: BTreeMap::new(),
            prepared_for: BTreeMap::new(),
            problems: TrackedMap::default(),
            outlines: TrackedMap::default(),
            tokens: TrackedMap::default(),
            language_labels: TrackedMap::default(),
            root: None,
            applied_settings: None,
            review: false,
            restart_at: None,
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
    /// Идущие работы одной строкой: `"название" пояснение (метка)`.
    fn works(&self) -> Option<Arc<str>> {
        if self.work_descriptions.is_empty() {
            return None;
        }
        let works = self.work_descriptions.iter();
        let works = works.map(|(token, (title, message))| match message.as_str() {
            "" => format!("\"{title}\" ({token})"),
            _ => format!("\"{title}\" {message} ({token})"),
        });

        Some(works.collect::<Vec<_>>().join("; ").into())
    }

    /// Идёт ли первое чтение проекта: до его конца вопросы обо всём проекте ждут.
    fn is_indexing(&self) -> bool {
        self.indexing.busy() && !self.indexing.project_indexed
    }

    /// Может ли сервер ещё только начать чтение проекта, о котором просили в `asked_at`, до его
    /// готовности.
    fn may_start_reading(&self, asked_at: Instant) -> bool {
        self.awaiting_work_since
            .is_some_and(|since| asked_at < since)
    }

    fn notify(&self, invalidation: Invalidation, notice: DocumentNotice, cx: &mut Cx<Servers>) {
        let server = self.subscription.id();
        cx.notify(&self.subscription, invalidation, move |system| {
            system.notify_server(server, notice)
        });
    }

    /// Сообщает готовому серверу об изменённых на диске файлах `paths`, которые у него не открыты.
    /// Файл, которого нет, удалён, а есть - создан, если он среди `created_or_deleted`, иначе
    /// изменён.
    fn notify_watched_files(
        &self,
        paths: &[PathBuf],
        created_or_deleted: &[PathBuf],
        cx: &mut Cx<Servers>,
    ) {
        let is_closed = |path: &&PathBuf| !self.sent_texts.contains_key(*path);
        let closed: Vec<PathBuf> = paths.iter().filter(is_closed).cloned().collect();
        if self.known_features.is_none() || closed.is_empty() {
            return;
        }
        let created_or_deleted: HashSet<PathBuf> = created_or_deleted.iter().cloned().collect();
        let server = self.subscription.id();
        cx.notify(&self.subscription, Invalidation::Nothing, move |system| {
            let kind = |path: &PathBuf| match system.stamp(path) {
                Ok(None) => FileChangeType::DELETED,
                Ok(Some(_)) if created_or_deleted.contains(path) => FileChangeType::CREATED,
                Ok(Some(_)) | Err(_) => FileChangeType::CHANGED,
            };
            let files = closed.into_iter().map(|path| {
                let kind = kind(&path);

                (path, kind)
            });
            let files = files.collect();
            system.notify_server(server, DocumentNotice::WatchedFiles(files));
        });
    }

    /// Отправляет серверу нынешний текст, если он его ещё не знает.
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
        let sent_revision = self.sent_texts.get(path).map(|sent| sent.revision);
        if sent_revision == Some(revision) {
            return;
        }
        let (notice, invalidation, is_unchanged) = match sent_revision {
            Some(sent_revision) => {
                let journal = cx.read::<Journal>(path);
                let change = range_change(
                    known_features.features.accepts_ranges,
                    sent_revision,
                    &snapshot,
                    |sent_revision, max_changes| {
                        merge_changes(&journal?.changes_since(sent_revision)?, max_changes)
                    },
                );
                let notice = DocumentNotice::Change {
                    text: snapshot,
                    part: change,
                };

                (notice, Invalidation::File(path.clone()), false)
            }
            None => {
                let notice = DocumentNotice::Open {
                    text: snapshot,
                    language: language.id(),
                };

                (notice, Invalidation::Nothing, !text.is_dirty)
            }
        };
        self.notify(invalidation, notice, cx);
        self.sent_texts.insert(
            path.clone(),
            SentText {
                language,
                revision,
                sent_at: cx.now,
                unchanged: is_unchanged,
            },
        );
    }

    /// Отправлен ли текст так недавно, что сервер мог его ещё не прочесть.
    fn is_text_recent(&self, path: &Path, now: Instant) -> bool {
        self.sent_texts
            .get(path)
            .is_some_and(|it| now.saturating_duration_since(it.sent_at) < TEXT_READ_TIME)
    }

    fn knows_revision(&self, path: &Path, revision: u64) -> bool {
        self.sent_texts
            .get(path)
            .is_some_and(|it| it.revision == revision)
    }
}

impl Service for Servers {
    type Question = Question;
    type Reply = ServerResponse;

    fn question_msg(question: Question, responder: Responder<Servers>) -> ServersMsg {
        match question {
            Question::Text(question) => ServersMsg::Ask(question, responder),
            Question::ProjectSymbols(question) => {
                ServersMsg::AskProjectSymbols(question, responder)
            }
        }
    }

    fn withdrawn_msg(id: QuestionId) -> ServersMsg {
        ServersMsg::Withdrawn(id)
    }
}

/// Место, которое занимают и поиск сервера модуля, и вопрос `Requirements` о нём.
fn request_slot(module: usize) -> RequestSlot {
    RequestSlot::for_file("server", Path::new(Language::MODULES[module]))
}

fn refuse(responder: Responder<Servers>, reason: NoAnswerReason, cx: &mut Cx<Servers>) {
    cx.answer(responder, Reply::Answered(ServerResponse::Refused(reason)));
}

/// Сообщение об отказе сервера с сочетанием клавиш, которое его запустит.
fn restart_hint(failure: Failure, cx: &Cx<Servers>) -> Failure {
    let text = Phrase::ServerRestartsBy {
        failure: failure.text.into(),
        key: shown(cx.style().keys.get(KeyAction::CodeDefinition)),
    };

    Failure {
        text: text.into(),
        detail: failure.detail,
    }
}

/// Открытые тексты, которые показывают серверам, и их языки.
fn parsed_texts<'a>(
    cx: &Cx<'a, Servers>,
) -> impl Iterator<Item = (&'a PathBuf, &'a TextView, Language)> + use<'a> {
    let views = cx.views();

    views.ids::<Text>().filter_map(move |path| {
        let text = views.read::<Text>(path)?;

        Some((path, text, server_language(text)?))
    })
}

/// Язык, серверу которого показывают текст; `None` - текст слишком большой или это не текст.
fn server_language(text: &TextView) -> Option<Language> {
    text.served_as().filter(|_| text.is_supported)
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
            ServersMsg::Ask(question, responder) => self.accept_question(question, responder, cx),
            ServersMsg::AskProjectSymbols(question, responder) => {
                self.ask_project_symbols(question, responder, cx)
            }
            ServersMsg::Withdrawn(id) => {
                if let Some(waiting_questions) = self.waiting_questions.get_mut(&(), cx) {
                    waiting_questions
                        .0
                        .retain(|waiting_question| waiting_question.responder.id() != id);
                }
            }
            ServersMsg::Review(is_review) => self.review = is_review,
            ServersMsg::Restart => self.restart(cx),
            ServersMsg::RequirementAnswered(module, reply) => {
                self.requirement_answered(module, reply, cx)
            }
            ServersMsg::ProgramFound(module, command) => self.program_found(module, command, cx),
            ServersMsg::ProcessEvent(command, event) => {
                self.handle_server_event(command, event, cx)
            }
            ServersMsg::TextInfoReceived {
                path,
                revision,
                answer,
            } => self.text_info_received(path, revision, answer, cx),
        }
    }

    /// Файлы изменены на диске снаружи: сохранённые ответы серверов о них устарели, а готовый
    /// сервер узнаёт о тех, что не держит открытыми. О записи открытого текста он узнаёт отдельно.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::Status(StatusEvent::PartChosen {
            component: ComponentId::Servers,
            place,
            ..
        }) = event
            && let Some(path) = current_text(&cx.views()).cloned()
        {
            return cx.send(SettingsScreenMsg::ChooseFileLanguage(path, *place));
        }
        if let Event::Texts(TextsEvent::Saved { path }) = event {
            return self.text_saved(path, cx);
        }
        if matches!(event, Event::Disk(DiskEvent::EventsLost)) {
            self.restart_at = Some(cx.now + LOST_EVENTS_DELAY);
            return;
        }
        let Event::Disk(DiskEvent::Changed {
            paths,
            created_or_deleted,
            all,
        }) = event
        else {
            return;
        };
        for command in self.processes.ids() {
            let Some(process) = self.processes.get_mut(&command, cx) else {
                continue;
            };
            for (path, sent) in &mut process.sent_texts {
                sent.unchanged &= !all && !paths.contains(path);
            }
            let queue = process.subscription.queue();
            match all {
                true => cx.invalidate_answers(queue, Invalidation::All),
                false => (paths.iter()).for_each(|path| {
                    cx.invalidate_answers(queue, Invalidation::File(path.clone()))
                }),
            }
            process.notify_watched_files(paths, created_or_deleted, cx);
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => {
                self.sync_language_label(path, cx);
                self.text_changed(path, cx);
            }
            ViewId::Project(()) => {
                let root = cx.read::<Project>(&());
                if self.root.as_ref() == root {
                    return;
                }
                self.root = root.cloned();
                self.restart(cx);
            }
            _ => self.settings_changed(cx),
        }
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        let typing = self.typing_deadlines.values().min().copied();
        let first_work = (self.processes.iter())
            .filter_map(|(_, process)| Some(process.awaiting_work_since? + FIRST_WORK_DELAY))
            .min();
        let deadline = |at, name| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name,
        };

        [
            typing.map(|at| deadline(at, TYPING_DEADLINE)),
            first_work.map(|at| deadline(at, FIRST_WORK_DEADLINE)),
            (self.restart_at).map(|at| deadline(at, RESTART_DEADLINE)),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|deadline| deadline.at)
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        if self.restart_at.is_some_and(|at| at <= now) {
            self.restart_at = None;
            self.restart(cx);
        }
        for command in self.processes.ids() {
            let is_due = |process: &RunningServer| {
                (process.awaiting_work_since).is_some_and(|since| since + FIRST_WORK_DELAY <= now)
            };
            if self.processes.get(&command).is_some_and(is_due)
                && let Some(process) = self.processes.get_mut(&command, cx)
            {
                process.awaiting_work_since = None;
            }
        }
        let due_texts = self
            .typing_deadlines
            .iter()
            .filter(|(_, deadline)| **deadline <= now);
        for path in due_texts.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            self.sync_text(&path, cx);
        }
        self.retry_waiting(cx);
    }

    /// Сбрасывает состояние и останавливает процессы; найденные команды и отложенные серверы
    /// остаются.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Servers {
            modules: std::mem::take(&mut self.modules),
            root: self.root.take(),
            review: self.review,
            restart_at: self.restart_at,
            ..Servers::default()
        };
        let texts: Vec<PathBuf> = cx.ids::<Text>().cloned().collect();
        for path in texts {
            self.sync_language_label(&path, cx);
        }
        for module in self.modules.ids() {
            let is_preparing = |language_module: &LanguageModule| {
                matches!(
                    language_module.stage,
                    ServerStage::AwaitingPrograms | ServerStage::Providing
                )
            };
            if self.modules.get(&module).is_some_and(is_preparing) {
                self.set_stage(module, ServerStage::Idle, cx);
            }
        }
    }
}
