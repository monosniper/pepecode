//! Серверы языка: команды и процессы, тексты, которые они знают, вопросы к ним, сказанное ими.
//! Говорит с серверами только этот компонент.

mod ask;
mod known;
pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::joined;
use pepe_lib::{
    infra::guard::NOTICE,
    lsp::{
        self, Program, Progress,
        indexing::{Indexing, ProgressUpdate},
        registry::{self, Custom, Install},
        sync::ranged,
    },
};
use pepe_ui::{
    keys::Act,
    text::{Phrase, Text as Words, t},
};

use crate::{
    config::view::{Language, Languages, Tools},
    disk::msg::DiskEvent,
    exec::{
        AskId, Asker, Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Reader, Reply, Seen,
        Service, Tracked, View, feeds,
        view::{Activity, ActivityView, Project, Sign, Working},
        work::{Answer, Feed, Lane, Query, Slot, Stream, Sub, Touch},
    },
    need::{Need, msg as need},
    status::msg::StatusMsg,
    texts::view::{Decor, Journal, Text, TextView},
    world::{Abilities, Found, Note, ServerReply, ServerSignal, Start, World},
};
use known::{Held, Shape, Tokens};
use msg::{Kind, Question, Said, ServersMsg, Told, Why};
use view::{Outline, OutlineView, Problems, Running, RunningView, Served, ServedView, ServerState};

/// Пауза набора, после которой правка уходит серверу.
const TYPING: Duration = Duration::from_millis(300);

/// Сервер, проживший меньше, падает при запуске: сам он не поднимается.
const SHORT_LIFE: Duration = Duration::from_secs(60);

const TYPING_DEADLINE: &str = "пауза набора";

/// Что делается, чтобы у модуля языка был сервер.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Rest,
    /// `Need` спрошен, можно ли ставить.
    Asked,
    /// Команда находится или ставится.
    Providing,
    /// Сервер не поставился, не начал работу или упал сразу: его поднимают просьба о местах,
    /// другая команда в настройках и смена проекта.
    Deferred,
}

struct Module {
    /// Запись настроек, по которой готовится команда.
    made: Custom,
    /// Готовая команда; пустая - сервера нет.
    command: Option<Program>,
    stage: Stage,
}

/// Процесс сервера и тексты, которые он знает.
struct Process {
    sub: Sub,
    started: Instant,
    /// `None` - на приветствие не ответил.
    abilities: Option<Box<Abilities>>,
    indexing: Indexing,
    /// С какого времени он без перерыва занят.
    busy: Option<Instant>,
    percent: Option<u64>,
    docs: BTreeMap<PathBuf, Sent>,
}

/// Текст, отправленный серверу.
struct Sent {
    revision: u64,
    /// С открытия у сервера не правился и на диске не менялся: закрытие его ответов не трогает.
    same: bool,
}

/// Вопрос, который ждёт сервера или текста у него.
struct Wait {
    question: Question,
    asker: Asker<Servers>,
    since: Instant,
    /// Модуль языка.
    module: usize,
}

#[derive(Default)]
struct Waiting(Vec<Wait>);

pub struct Servers {
    modules: Tracked<Module>,
    processes: Tracked<Process>,
    waiting: Tracked<Waiting>,
    /// Правленые тексты и конец паузы набора.
    due: BTreeMap<PathBuf, Instant>,
    /// Открытия текстов, ради которых серверы уже готовились.
    met: BTreeMap<PathBuf, u64>,
    problems: Tracked<Held>,
    outlines: Tracked<Shape>,
    tokens: Tracked<Tokens>,
    /// Корень проекта запущенных серверов.
    root: Option<PathBuf>,
    /// Открыт чужой код.
    review: bool,
}

feeds! { Servers {
    modules: Module[module: usize] => { Served(module) }
    processes: Process[command: Program] => { Running(command) }
    waiting: Waiting[id: ()] => { Activity(Part::Servers) }
    problems: Held[path: PathBuf] => { Problems(path) }
    outlines: Shape[path: PathBuf] => { Outline(path) }
    tokens: Tokens[path: PathBuf] => { Decor((Part::Servers, path)) }
} }

impl View<Served> for Module {
    fn view(&self, _: &usize, seen: &mut Reader) -> ServedView {
        let command = self.command.as_ref();
        let running = command.and_then(|command| seen.see::<Running>(command));
        let state = match (self.stage, command) {
            (Stage::Providing, _) => ServerState::Preparing,
            (_, Some(command)) if command.is_empty() => ServerState::Absent,
            _ if running.is_some() => ServerState::Running,
            _ => ServerState::Waits,
        };
        let ready = running.filter(|it| it.ready);

        ServedView {
            state,
            name: ready.and_then(|_| lsp::server_name(command?)),
            symbols: ready.is_some_and(|it| it.symbols),
            scanned: ready.is_some_and(|it| it.busy.is_none_or(|(_, first)| !first)),
        }
    }
}

impl View<Running> for Process {
    fn view(&self, _: &Program, _: &mut Reader) -> RunningView {
        RunningView {
            ready: self.abilities.is_some(),
            symbols: self.abilities.as_ref().is_some_and(|it| it.own.symbols),
            busy: self.busy.map(|since| (since, self.scanning())),
            percent: self.percent,
        }
    }
}

impl View<Activity> for Waiting {
    /// Чтение проекта важнее вопроса о местах, а тот - дальнейшей индексации; знак вопроса,
    /// который ушёл серверу, горит сам.
    fn view(&self, (): &(), seen: &mut Reader) -> Option<ActivityView> {
        let all: Vec<_> = seen.ids::<Running>().collect();
        let all = all.into_iter().filter_map(|id| seen.see::<Running>(id));
        let busy: Vec<_> = all.filter_map(|it| Some((it.busy?, it.percent))).collect();
        let work = |sign, first| {
            let mine = busy.iter().filter(|((_, scan), _)| *scan == first);
            let found = mine.min_by_key(|((since, _), _)| *since)?;
            let &((since, _), percent) = found;

            Some(ActivityView {
                sign,
                since,
                percent,
            })
        };
        let mut started = |wait: &&Wait| {
            let served = seen.see::<Served>(&wait.module);

            matches!(wait.question.kind, Kind::Places(..))
                && served.is_some_and(|it| it.state == ServerState::Running)
        };
        let wanted = self.0.iter().find(&mut started).map(|wait| ActivityView {
            sign: Sign::Defining,
            since: wait.since,
            percent: None,
        });
        if let Some(lit) = work(Sign::Indexing, true).or(wanted) {
            return Some(lit);
        }
        let ours = seen.see::<Working>(&()).into_iter().flatten();
        let asked = ours.into_iter().any(|(sign, _)| *sign == Sign::Defining);

        work(Sign::Referencing, false).filter(|_| !asked)
    }
}

impl Default for Servers {
    fn default() -> Self {
        Servers {
            modules: Tracked::default(),
            processes: Tracked::default(),
            waiting: Tracked::starting([((), Waiting::default())]),
            due: BTreeMap::new(),
            met: BTreeMap::new(),
            problems: Tracked::default(),
            outlines: Tracked::default(),
            tokens: Tracked::default(),
            root: None,
            review: false,
        }
    }
}

struct Serve(Start);

impl Stream for Serve {
    type Item = ServerSignal;

    fn open(self, world: &dyn World, feed: Feed<ServerSignal>) {
        world.serve(self.0, feed);
    }
}

impl Process {
    /// Вопросы обо всём проекте придержаны: первое чтение проекта не кончилось.
    fn scanning(&self) -> bool {
        self.indexing.busy() && !self.indexing.scanned
    }

    fn note(&self, touch: Touch, note: Note, cx: &mut Cx<Servers>) {
        let server = self.sub.id();
        cx.tell(&self.sub, touch, move |world| world.note(server, note));
    }

    /// Нынешний текст отправлен; `false` - сервер его уже знал.
    fn send(
        &mut self,
        path: &PathBuf,
        (text, language): (&TextView, Language),
        cx: &mut Cx<Servers>,
    ) {
        let Some(abilities) = &self.abilities else {
            return;
        };
        let (revision, snapshot) = (text.revision(), text.snapshot.clone());
        let known = self.docs.get(path).map(|sent| sent.revision);
        if known == Some(revision) {
            return;
        }
        let (note, touch, same) = match known {
            Some(known) => {
                let journal = cx.see::<Journal>(path);
                let part = ranged(abilities.own.sync, known, &snapshot, |known, most| {
                    joined(&journal?.since(known)?, most)
                });
                let note = Note::Change {
                    text: snapshot,
                    part,
                };

                (note, Touch::File(path.clone()), false)
            }
            None => {
                let note = Note::Open {
                    text: snapshot,
                    language: language.id(),
                };

                (note, Touch::Nothing, !text.dirty)
            }
        };
        self.note(touch, note, cx);
        self.docs.insert(path.clone(), Sent { revision, same });
    }

    fn knows(&self, path: &Path, revision: u64) -> bool {
        self.docs
            .get(path)
            .is_some_and(|it| it.revision == revision)
    }
}

impl Service for Servers {
    type Question = Question;
    type Reply = Told;

    fn asked(question: Question, asker: Asker<Servers>) -> ServersMsg {
        ServersMsg::Ask(question, asker)
    }

    fn withdrawn(id: AskId) -> ServersMsg {
        ServersMsg::Withdrawn(id)
    }
}

/// Место работ и вопроса `Need` о сервере модуля.
fn slot(module: usize) -> Slot {
    Slot::of("server", Path::new(Language::MODULES[module]))
}

fn refuse(asker: Asker<Servers>, why: Why, cx: &mut Cx<Servers>) {
    cx.answer(asker, Reply::Answered(Told::Refused(why)));
}

/// Отказ сервера и каким сочетанием его поднять.
fn restarts_by(failure: &str, cx: &Cx<Servers>) -> String {
    let key = &cx.look().keys.get(Act::CodeDefinition);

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
    let seen = cx.seen();

    seen.ids::<Text>().filter_map(move |path| {
        let text = seen.see::<Text>(path)?;

        Some((path, text, served(text)?))
    })
}

/// Язык, сервер которого знает текст: нетекст и слишком большой текст ему не показывают.
fn served(text: &TextView) -> Option<Language> {
    text.parsed_as().filter(|_| text.supported)
}

/// Сервер: команда от готовности до запуска.
impl Servers {
    /// Команда сервера модуля, если она готова и сервер у языка есть.
    fn command(&self, module: usize) -> Option<&Program> {
        let command = self.modules.get(&module)?.command.as_ref()?;

        (!command.is_empty()).then_some(command)
    }

    /// Процесс, который готов к вопросам о текстах модуля.
    fn ready(&self, module: usize) -> Option<(&Program, &Process)> {
        let command = self.command(module)?;
        let process = self.processes.get(command)?;

        process.abilities.is_some().then_some((command, process))
    }

    fn stage(&mut self, module: usize, stage: Stage, cx: &mut Cx<Self>) {
        if let Some(it) = self.modules.get_mut(&module, cx) {
            it.stage = stage;
        }
    }

    /// Сервер языка готовится: команда известна - запуск; сервер, который ставит редактор, - с
    /// разрешения `Need`; остальные ищет край.
    fn prepare(&mut self, language: Language, cx: &mut Cx<Self>) {
        let module = language.module();
        let on = cx.see::<Languages>(&()).is_some_and(|on| on.has(language));
        let Some(tools) = cx.see::<Tools>(&()).filter(|_| on) else {
            return;
        };
        if self.modules.get(&module).is_none() {
            let made = Module {
                made: tools.servers[module].clone(),
                command: None,
                stage: Stage::Rest,
            };
            self.modules.insert(module, made, cx);
        }
        let known = self.modules.get(&module);
        let Some(known) = known.filter(|known| known.stage == Stage::Rest) else {
            return;
        };
        if let Some(command) = known.command.clone() {
            return self.start(command, module, cx);
        }
        match registry::entry(module, &tools.servers) {
            Some(entry) if entry.install == Install::Nothing => self.provide(module, cx),
            Some(_) => {
                self.stage(module, Stage::Asked, cx);
                let question = need::Question::Server(language);
                cx.ask::<Need>(question, slot(module), move |said| {
                    ServersMsg::Allowed(module, said)
                });
            }
            None => {
                if let Some(it) = self.modules.get_mut(&module, cx) {
                    it.command = Some(Program::new());
                }
            }
        }
    }

    /// Команда сервера модуля находится или ставится.
    fn provide(&mut self, module: usize, cx: &mut Cx<Self>) {
        let custom = cx.see::<Tools>(&()).map(|tools| &tools.servers);
        let Some(entry) = custom.and_then(|custom| registry::entry(module, custom)) else {
            return;
        };
        self.stage(module, Stage::Providing, cx);
        let find = Query::new(Lane::Tools, move |world| world.provide(&entry));
        cx.query(
            find.at(slot(module)).sign(Sign::Providing),
            move |command| ServersMsg::Provided(module, command),
        );
    }

    fn allowed(&mut self, module: usize, said: Reply<need::Answer>, cx: &mut Cx<Self>) {
        if self
            .modules
            .get(&module)
            .is_none_or(|it| it.stage != Stage::Asked)
        {
            return;
        }
        self.stage(module, Stage::Rest, cx);
        match said {
            Reply::Answered(need::Answer::Present | need::Answer::Installed) => {
                self.provide(module, cx);
            }
            // `Need` сброшен: ответа нет, а сервер нужен.
            Reply::Gone => self.prepare(Language::TABLE[module].0, cx),
            _ => self.give_up(module, &Why::NotReady, cx),
        }
    }

    fn provided(
        &mut self,
        module: usize,
        command: Answer<Result<Vec<OsString>, String>>,
        cx: &mut Cx<Self>,
    ) {
        let command = match command {
            Answer::Cached(command) | Answer::Fresh(command) => command,
            Answer::Failed => Err(NOTICE.into()),
        };
        match command {
            Ok(command) => {
                if let Some(it) = self.modules.get_mut(&module, cx) {
                    (it.command, it.stage) = (Some(command.clone()), Stage::Rest);
                }
                self.start(command, module, cx);
            }
            Err(error) => {
                self.stage(module, Stage::Deferred, cx);
                cx.to(StatusMsg::Fail(error));
                self.give_up(module, &Why::NotReady, cx);
            }
        }
    }

    /// Запускает сервер; уже запущенный узнаёт тексты модуля.
    fn start(&mut self, command: Program, module: usize, cx: &mut Cx<Self>) {
        let on = cx.see::<Languages>(&());
        let on = on.is_some_and(|on| on.has(Language::TABLE[module].0));
        if command.is_empty() || !on {
            return;
        }
        if self.processes.get(&command).is_some() {
            return self.serve_open(&command, cx);
        }
        let Some(root) = cx.see::<Project>(&()).cloned() else {
            return;
        };
        let custom = cx.see::<Tools>(&()).filter(|_| self.review);
        let entry = custom.and_then(|it| registry::entry(module, &it.servers));
        let start = Start {
            root,
            command: command.clone(),
            options: entry.and_then(|entry| entry.review),
        };
        let name = command.clone();
        let sub = cx.subscribe(Serve(start), move |it| ServersMsg::Signal(name.clone(), it));
        let process = Process {
            sub,
            started: cx.now,
            abilities: None,
            indexing: Indexing::default(),
            busy: None,
            percent: None,
            docs: BTreeMap::new(),
        };
        self.processes.insert(command, process, cx);
    }

    /// Серверы языков открытых текстов.
    fn prepare_all(&mut self, cx: &mut Cx<Self>) {
        let mut languages: Vec<Language> = texts(cx).map(|(.., language)| language).collect();
        languages.sort();
        languages.dedup_by_key(|language| language.module());
        for language in languages {
            self.prepare(language, cx);
        }
    }

    /// Сменились включённые языки или команды: команды по прежним записям забыты, процессы, не
    /// нужные включённым языкам, погашены.
    fn configured(&mut self, cx: &mut Cx<Self>) {
        let Some((on, tools)) = cx.see::<Languages>(&()).zip(cx.see::<Tools>(&())) else {
            return;
        };
        for module in self.modules.ids() {
            let other = |it: &Module| it.made != tools.servers[module];
            if self.modules.get(&module).is_some_and(other) {
                cx.cancel(slot(module));
                self.modules.remove(&module, cx);
            }
        }
        let used: BTreeSet<Program> = self
            .modules
            .iter()
            .filter(|&(&module, _)| on.has(Language::TABLE[module].0))
            .filter_map(|(_, it)| it.command.clone())
            .collect();
        for command in self.processes.ids() {
            if !used.contains(&command) {
                self.put_out(&command, cx);
            }
        }
        self.prepare_all(cx);
        // Вопрос о месте, который ждал прежней команды, ждёт новой.
        self.retry(cx);
    }

    /// Процесса нет: его замечания забыты.
    fn put_out(&mut self, command: &Program, cx: &mut Cx<Self>) -> Option<Process> {
        let process = self.processes.remove(command, cx)?;
        let server = process.sub.id();
        for path in self.problems.ids() {
            if self
                .problems
                .get(&path)
                .is_some_and(|held| held.from(server))
            {
                let held = self.problems.get_mut(&path, cx);
                if !held.is_some_and(|held| held.forget(server)) {
                    self.problems.remove(&path, cx);
                }
            }
        }

        Some(process)
    }

    /// Процесс кончился или не начал работу: живший долго поднят снова, остальные ждут просьбы.
    fn lost(&mut self, command: &Program, failure: Option<String>, cx: &mut Cx<Self>) {
        let Some(process) = self.put_out(command, cx) else {
            return;
        };
        if failure.is_none() && cx.now.saturating_duration_since(process.started) >= SHORT_LIFE {
            self.prepare_all(cx);
            return cx.to(StatusMsg::Show(t(Words::ServerRestarted).into()));
        }
        for module in self.modules.ids() {
            if self.command(module) == Some(command) {
                self.stage(module, Stage::Deferred, cx);
                self.give_up(module, &Why::Died, cx);
            }
        }
        let stopped = || restarts_by(t(Words::ServerStopped), cx);
        let failure = failure.unwrap_or_else(stopped);
        cx.to(StatusMsg::Fail(failure));
    }

    fn heard(&mut self, command: Program, signal: ServerSignal, cx: &mut Cx<Self>) {
        match signal {
            ServerSignal::Ready(abilities) => {
                if let Some(process) = self.processes.get_mut(&command, cx) {
                    process.abilities = Some(abilities);
                }
                self.serve_open(&command, cx);
            }
            ServerSignal::Refused(words) => {
                let failure = restarts_by(&words, cx);
                self.lost(&command, Some(failure), cx);
            }
            ServerSignal::NotStarted(error) => self.lost(&command, Some(error), cx),
            ServerSignal::Lost => self.lost(&command, None, cx),
            ServerSignal::Progress(kind, token, done) => {
                self.progress(&command, (kind, token, done), cx);
            }
            ServerSignal::Problems {
                path,
                revision,
                problems,
            } => {
                let Some(server) = self.processes.get(&command).map(|it| it.sub.id()) else {
                    return;
                };
                if self.problems.get(&path).is_none() {
                    self.problems.insert(path.clone(), Held::default(), cx);
                }
                let held = self.problems.get_mut(&path, cx);
                if !held.is_some_and(|held| held.said(server, revision, problems)) {
                    self.problems.remove(&path, cx);
                }
                self.follow(&path, cx);
            }
        }
    }

    /// Ход работы сервера; первое чтение проекта кончилось - ждавшие его вопросы уходят.
    fn progress(
        &mut self,
        command: &Program,
        (kind, token, done): (Progress, String, Option<u64>),
        cx: &mut Cx<Self>,
    ) {
        let now = cx.now;
        let Some(process) = self.processes.get_mut(command, cx) else {
            return;
        };
        let scanning = process.scanning();
        let update = process.indexing.note(Some(kind));
        process.indexing.note_share(Some(&kind), token, done);
        let busy = process.indexing.busy();
        process.busy = busy.then(|| process.busy.unwrap_or(now));
        let share = process.indexing.share().or(process.percent);
        process.percent = share.filter(|_| busy);
        if update == ProgressUpdate::Changed && scanning && !process.scanning() {
            self.retry(cx);
        }
    }
}

/// Тексты у серверов.
impl Servers {
    /// Открытые тексты, чей сервер - готовый `command` и которых он не знает, - ему.
    fn serve_open(&mut self, command: &Program, cx: &mut Cx<Self>) {
        for (path, _, language) in texts(cx) {
            let process = self.processes.get(command);
            if self.command(language.module()) == Some(command)
                && process.is_some_and(|process| !process.docs.contains_key(path))
            {
                self.settle(path, cx);
            }
        }
        self.retry(cx);
    }

    /// Готовый сервер узнаёт нынешний текст, и его спрашивают о токенах и строении.
    fn settle(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.due.remove(path);
        let text = cx.see::<Text>(path);
        let Some((text, language)) = text.and_then(|text| Some((text, served(text)?))) else {
            return;
        };
        let Some(command) = self.ready(language.module()).map(|(it, _)| it.clone()) else {
            return;
        };
        let Some(process) = self.processes.get_mut(&command, cx) else {
            return;
        };
        process.send(path, (text, language), cx);
        let Some(abilities) = &process.abilities else {
            return;
        };
        let mut asks = Vec::new();
        if !abilities.legend.is_empty() {
            let legend = abilities.legend.clone();
            let tokens = ask::tokens(&process.sub, &text.snapshot, legend);
            asks.push(tokens.at(Slot::of("tokens", path)));
        }
        if abilities.own.symbols {
            let outline = ask::symbols(&process.sub, path);
            asks.push(outline.at(Slot::of("outline", path)));
        }
        let revision = text.revision();
        for query in asks {
            let file = path.clone();
            cx.query(query, move |answer| {
                let path = file.clone();

                ServersMsg::Told {
                    path,
                    revision,
                    answer,
                }
            });
        }
    }

    /// Процессы, кроме `but`, текста не держат.
    fn close(&mut self, path: &PathBuf, but: Option<&Program>, cx: &mut Cx<Self>) {
        let late = self.due.contains_key(path);
        for command in self.processes.ids() {
            let held = self.processes.get(&command);
            if Some(&command) == but || held.is_none_or(|it| !it.docs.contains_key(path)) {
                continue;
            }
            let Some(process) = self.processes.get_mut(&command, cx) else {
                continue;
            };
            if let Some(sent) = process.docs.remove(path) {
                let touch = match sent.same && !late {
                    true => Touch::Nothing,
                    false => Touch::File(path.clone()),
                };
                process.note(touch, Note::Close(path.clone()), cx);
            }
        }
    }

    /// Текст сменился, появился или закрыт: новый для сервера уходит сразу, правка - после паузы
    /// набора.
    fn changed_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let text = cx.see::<Text>(path);
        let language = text.and_then(served);
        let but = language.and_then(|it| self.command(it.module()).cloned());
        self.close(path, but.as_ref(), cx);
        let Some((text, language)) = text.zip(language) else {
            return self.forget(path, text.is_some(), cx);
        };
        if self.met.insert(path.clone(), text.opened) != Some(text.opened) {
            self.prepare(language, cx);
        }
        self.follow(path, cx);
        let Some((_, process)) = self.ready(language.module()) else {
            return;
        };
        if !process.docs.contains_key(path) {
            self.settle(path, cx);
            self.retry(cx);
        } else if !process.knows(path, text.revision()) {
            self.due.insert(path.clone(), cx.now + TYPING);
        }
    }

    /// Текст закрыт или у него нет языка.
    fn forget(&mut self, path: &PathBuf, open: bool, cx: &mut Cx<Self>) {
        self.due.remove(path);
        self.met.remove(path);
        for name in ["tokens", "outline"] {
            cx.cancel(Slot::of(name, path));
        }
        self.problems.remove(path, cx);
        self.outlines.remove(path, cx);
        self.tokens.remove(path, cx);
        let why = match open {
            true => Why::NoServer,
            false => Why::Stale,
        };
        self.drop_waits(|wait| wait.question.path == *path, &why, cx);
    }

    /// Места замечаний и токенов - к нынешнему тексту.
    fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(path) else {
            return;
        };
        let (revision, journal) = (text.revision(), cx.see::<Journal>(path));
        if self
            .problems
            .get(path)
            .is_some_and(|held| held.behind(revision))
            && let Some(held) = self.problems.get_mut(path, cx)
        {
            held.follow(text, journal);
        }
        if self
            .tokens
            .get(path)
            .is_some_and(|it| it.revision != revision)
        {
            let tokens = self.tokens.get_mut(path, cx);
            if !tokens.is_some_and(|tokens| tokens.follow(text, journal)) {
                self.tokens.remove(path, cx);
            }
        }
    }

    /// Сервер рассказал о тексте `revision`.
    fn told(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<ServerReply>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(ServerReply(Ok(found))) | Answer::Fresh(ServerReply(Ok(found)))) =
            answer
        else {
            return;
        };
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        match &*found {
            Found::Tokens(list) => {
                let tokens = Tokens::new(revision, text, list.clone());
                self.tokens.insert(path.clone(), tokens, cx);
                self.follow(&path, cx);
            }
            Found::Symbols(Some(symbols)) => {
                let symbols = symbols.clone();
                let shape = Shape(OutlineView { revision, symbols });
                self.outlines.insert(path, shape, cx);
            }
            _ => {}
        }
    }
}

/// Вопросы.
impl Servers {
    /// Просьба о местах поднимает и сервер, который ждал её.
    fn asked(&mut self, question: Question, asker: Asker<Self>, cx: &mut Cx<Self>) {
        let text = cx.see::<Text>(&question.path);
        if let (Kind::Places(..), Some(language)) = (&question.kind, text.and_then(served)) {
            let module = language.module();
            if self
                .modules
                .get(&module)
                .is_some_and(|it| it.stage == Stage::Deferred)
            {
                self.stage(module, Stage::Rest, cx);
            }
        }
        let since = cx.now;
        self.put(question, asker, since, cx);
    }

    /// Вопрос - серверу от имени спросившего; рано - ждёт; некому или не о чем - отказ.
    fn put(&mut self, question: Question, asker: Asker<Self>, since: Instant, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&question.path) else {
            return refuse(asker, Why::Stale, cx);
        };
        let language = served(text);
        let places = matches!(question.kind, Kind::Places(..));
        let custom = cx.see::<Tools>(&()).map(|tools| &tools.servers);
        let entry = |language: Language| registry::entry(language.module(), custom?);
        let Some(language) = language.filter(|&language| entry(language).is_some()) else {
            if let Some(language) = language.filter(|_| places) {
                let none = Phrase::NoServerFor(&language.id()).to_string();
                cx.to(StatusMsg::Show(none));
            }

            return refuse(asker, Why::NoServer, cx);
        };
        let module = language.module();
        // Подсказки в коде - о тексте, который сервер узнал, иерархия - о проекте.
        let waits = matches!(question.kind, Kind::Inlays(_));
        let about = !waits && !matches!(question.kind, Kind::Types(_));
        if about && question.revision != text.revision() {
            return refuse(asker, Why::Stale, cx);
        }
        let able = |process: &Process| !(question.kind.scans() && process.scanning());
        let ready = self.ready(module).filter(|(_, process)| able(process));
        let ready = ready.filter(|(_, it)| !waits || it.knows(&question.path, text.revision()));
        let Some(command) = ready.map(|(command, _)| command.clone()) else {
            if places {
                self.prepare(language, cx);
            }
            if !(waits || places) || !self.comes(module) {
                return refuse(asker, Why::NotReady, cx);
            }
            if let Some(waiting) = self.waiting.get_mut(&(), cx) {
                waiting.0.push(Wait {
                    question,
                    asker,
                    since,
                    module,
                });
            }
            return;
        };
        let Some(process) = self.processes.get_mut(&command, cx) else {
            return;
        };
        let abilities = process.abilities.as_ref();
        if let Some(why) = abilities.and_then(|it| question.kind.refusal(&it.own)) {
            return refuse(asker, why, cx);
        }
        if about {
            process.send(&question.path, (text, language), cx);
        }
        let revision = text.revision();
        let query = ask::query(&process.sub, &text.snapshot, question.kind);
        cx.relay(asker, query, move |answer| {
            let said = |found| Said { revision, found };
            match answer {
                Answer::Cached(ServerReply(Ok(found))) => Told::Cached(said(found)),
                Answer::Fresh(ServerReply(Ok(found))) => Told::Fresh(said(found)),
                Answer::Cached(ServerReply(Err(words)))
                | Answer::Fresh(ServerReply(Err(words))) => Told::Refused(Why::Failed(words)),
                Answer::Failed => Told::Refused(Why::Died),
            }
        });
    }

    /// Ждущие вопросы заданы ещё раз: кому рано - ждёт дальше.
    fn retry(&mut self, cx: &mut Cx<Self>) {
        if self
            .waiting
            .get(&())
            .is_none_or(|waiting| waiting.0.is_empty())
        {
            return;
        }
        let waiting = self.waiting.get_mut(&(), cx);
        for wait in waiting
            .map(|it| std::mem::take(&mut it.0))
            .unwrap_or_default()
        {
            self.put(wait.question, wait.asker, wait.since, cx);
        }
    }

    /// Отказ ждущим, о которых `gone`.
    fn drop_waits(&mut self, gone: impl Fn(&Wait) -> bool, why: &Why, cx: &mut Cx<Self>) {
        if !self
            .waiting
            .get(&())
            .is_some_and(|it| it.0.iter().any(&gone))
        {
            return;
        }
        let Some(waiting) = self.waiting.get_mut(&(), cx) else {
            return;
        };
        for wait in waiting.0.extract_if(.., |wait| gone(wait)) {
            refuse(wait.asker, why.clone(), cx);
        }
    }

    /// Сервера модуля не будет: ждавшим его - отказ.
    fn give_up(&mut self, module: usize, why: &Why, cx: &mut Cx<Self>) {
        self.drop_waits(|wait| wait.module == module, why, cx);
    }

    /// Готовится ли сервер модуля или уже запущен: есть чего ждать.
    fn comes(&self, module: usize) -> bool {
        let stage = self.modules.get(&module).map(|it| it.stage);
        let command = self.command(module);

        matches!(stage, Some(Stage::Asked | Stage::Providing))
            || command.is_some_and(|it| self.processes.get(it).is_some())
    }
}

impl Component for Servers {
    const PART: Part = Part::Servers;
    const WATCHES: &'static [Family] = &[
        Family::Project,
        Family::Languages,
        Family::Tools,
        Family::Text,
    ];
    type Msg = ServersMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ServersMsg, cx: &mut Cx<Self>) {
        match msg {
            ServersMsg::Ask(question, asker) => self.asked(question, asker, cx),
            ServersMsg::Withdrawn(id) => {
                if let Some(waiting) = self.waiting.get_mut(&(), cx) {
                    waiting.0.retain(|wait| wait.asker.id() != id);
                }
            }
            ServersMsg::Review => self.review = true,
            ServersMsg::Allowed(module, said) => self.allowed(module, said, cx),
            ServersMsg::Provided(module, command) => self.provided(module, command, cx),
            ServersMsg::Signal(command, signal) => self.heard(command, signal, cx),
            ServersMsg::Told {
                path,
                revision,
                answer,
            } => self.told(path, revision, answer, cx),
        }
    }

    /// Чужая перемена на диске: серверам ничего не уходит, их ответы о ней устарели.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        let Event::Disk(DiskEvent::Changed { paths, all }) = event else {
            return;
        };
        for command in self.processes.ids() {
            let Some(process) = self.processes.get_mut(&command, cx) else {
                continue;
            };
            for (path, sent) in &mut process.docs {
                sent.same &= !all && !paths.contains(path);
            }
            if *all {
                cx.tell(&process.sub, Touch::All, |_| {});
            }
            for path in paths {
                cx.tell(&process.sub, Touch::File(path.clone()), |_| {});
            }
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Text(path) => self.changed_text(path, cx),
            KeyRef::Project(()) => {
                let root = cx.see::<Project>(&());
                if self.root.as_ref() == root {
                    return;
                }
                self.root = root.cloned();
                for command in self.processes.ids() {
                    self.put_out(&command, cx);
                }
                for module in self.modules.ids() {
                    if self
                        .modules
                        .get(&module)
                        .is_some_and(|it| it.stage == Stage::Deferred)
                    {
                        self.stage(module, Stage::Rest, cx);
                    }
                }
                self.prepare_all(cx);
            }
            _ => self.configured(cx),
        }
    }

    fn next_deadline(&self, _: Instant, _: &Seen) -> Option<Due> {
        Some(Due {
            at: *self.due.values().min()?,
            frames: Frames::No,
            why: TYPING_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        let ripe = self.due.iter().filter(|(_, at)| **at <= now);
        for path in ripe.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            self.settle(&path, cx);
        }
        self.retry(cx);
    }

    /// Процессы гаснут с состоянием; готовые команды и серверы, которые ждут просьбы, остаются.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Servers {
            modules: std::mem::take(&mut self.modules),
            root: self.root.take(),
            review: self.review,
            ..Servers::default()
        };
        for module in self.modules.ids() {
            let asks = |it: &Module| matches!(it.stage, Stage::Asked | Stage::Providing);
            if self.modules.get(&module).is_some_and(asks) {
                self.stage(module, Stage::Rest, cx);
            }
        }
    }
}
