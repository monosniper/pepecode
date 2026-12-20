//! Серверы языка: команды и процессы, тексты, которые они знают, вопросы к ним, сказанное ими.
//! Говорит с серверами только этот компонент.

mod ask;
mod known;
pub mod msg;
mod questions;
mod start;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::joined;
use pepe_lib::{
    hints::crumbs,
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
                let found = crumbs::symbols(Some((**symbols).clone()), &text.snapshot);
                let (symbols, found) = (symbols.clone(), Arc::new(found));
                let shape = Shape(OutlineView {
                    revision,
                    symbols,
                    found,
                });
                self.outlines.insert(path, shape, cx);
            }
            _ => {}
        }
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
        let Event::Disk(DiskEvent::Changed { paths, all, .. }) = event else {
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
                cx.outdate(process.sub.lane(), Touch::All);
            }
            for path in paths {
                cx.outdate(process.sub.lane(), Touch::File(path.clone()));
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
