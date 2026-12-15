//! Серверы языка: процессы, отправленные им тексты, вопросы к ним, замечания, строение файлов.

pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_lib::lang::syntax::follow::moved_line;

use crate::{
    config::view::{Language, Languages},
    disk::msg::DiskEvent,
    exec::{
        AskId, Asker, Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Reader, Reply, Seen,
        Service, Tracked, View, feeds,
        view::Project,
        work::{About, Answer, Feed, Query, Slot, Stream, Sub, Touch},
    },
    texts::view::{Journal, Text, TextView},
    world::{Note, ServerReply, ServerSignal, World},
};
use msg::{Kind, Question, ServersMsg};
use view::{Outline, OutlineView, Problems, ProblemsView, Served};

/// Пауза набора, после которой правка уходит серверу.
const TYPING: Duration = Duration::from_millis(300);

/// Сервер, проживший меньше, падает при запуске: сам он не поднимается.
const SHORT_LIFE: Duration = Duration::from_secs(60);

const TYPING_DEADLINE: &str = "пауза набора";

/// Процесс сервера и тексты, которые он знает.
struct Server {
    sub: Sub,
    started: Instant,
    docs: BTreeMap<PathBuf, Told>,
}

/// Текст, отправленный серверу.
struct Told {
    revision: u64,
    /// С открытия у сервера не правился и на диске не менялся: закрытие его ответов не трогает.
    same: bool,
}

/// Замечания к тексту `revision`.
struct Held {
    revision: u64,
    view: ProblemsView,
}

struct Shape(OutlineView);

/// Имя готового сервера.
struct Ready(String);

#[derive(Default)]
pub struct Servers {
    services: BTreeMap<Language, Server>,
    /// Языки, чей сервер упал при запуске.
    deferred: BTreeSet<Language>,
    /// Правленые тексты и когда их отправить.
    due: BTreeMap<PathBuf, Instant>,
    /// Вопросы о файле, которые ждут отправки его текста.
    waiting: Vec<(PathBuf, Asker<Servers>)>,
    ready: Tracked<Ready>,
    problems: Tracked<Held>,
    outlines: Tracked<Shape>,
}

feeds! { Servers {
    ready: Ready[language: Language] => { Served(language) }
    problems: Held[path: PathBuf] => { Problems(path) }
    outlines: Shape[path: PathBuf] => { Outline(path) }
} }

impl View<Problems> for Held {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> ProblemsView {
        self.view.clone()
    }
}

impl View<Outline> for Shape {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> OutlineView {
        self.0.clone()
    }
}

impl View<Served> for Ready {
    fn view(&self, _: &Language, _: &mut Reader) -> String {
        self.0.clone()
    }
}

struct Serve {
    root: PathBuf,
    language: Language,
}

impl Stream for Serve {
    type Item = ServerSignal;

    fn open(self, world: &dyn World, feed: Feed<ServerSignal>) {
        world.serve(&self.root, self.language, feed);
    }
}

impl Server {
    fn new(language: Language, cx: &mut Cx<Servers>) -> Self {
        let root = cx.see::<Project>(&()).cloned().unwrap_or_default();
        let serve = Serve { root, language };
        let sub = cx.subscribe(serve, move |it| ServersMsg::Signal(language, it));

        Server {
            sub,
            started: cx.now,
            docs: BTreeMap::new(),
        }
    }

    fn note(&self, touch: Touch, note: Note, cx: &mut Cx<Servers>) {
        let server = self.sub.id();
        cx.tell(&self.sub, touch, move |world| world.note(server, note));
    }

    /// Вопрос о подсказке зависит от всего проекта, о строении - от файла.
    fn query(&self, path: &Path, kind: Kind) -> Query<ServerReply> {
        let (server, file) = (self.sub.id(), path.to_owned());
        match kind {
            Kind::Hover(at) => {
                let question = format!("hover {} {}:{}", path.display(), at.0, at.1);

                Query::to(&self.sub, move |world, answer| {
                    world.hover(server, &file, at, answer);
                })
                .about(About::Project, question)
            }
            Kind::Outline => {
                let question = format!("outline {}", path.display());

                Query::to(&self.sub, move |world, answer| {
                    world.outline(server, &file, answer);
                })
                .about(About::File(path.to_owned()), question)
            }
        }
    }
}

impl Service for Servers {
    type Question = Question;
    /// `Failed` - отказ: сервера нет или текст уже другой.
    type Reply = Answer<ServerReply>;

    fn asked(question: Question, asker: Asker<Servers>) -> ServersMsg {
        ServersMsg::Ask(question, asker)
    }

    fn withdrawn(id: AskId) -> ServersMsg {
        ServersMsg::Withdrawn(id)
    }
}

impl Servers {
    /// Сервер знает нынешний текст файла: незнакомый или правленый ему отправлен, ждавшие
    /// этого вопросы - следом. `None` - сервера у файла нет.
    fn told(&mut self, path: &PathBuf, cx: &mut Cx<Self>) -> Option<&Server> {
        self.due.remove(path);
        let text = cx.see::<Text>(path)?;
        let service = self.services.get_mut(&text.language?)?;
        let (revision, snapshot) = (text.revision(), text.snapshot.clone());
        let (note, touch, same) = match service.docs.get(path) {
            Some(told) if told.revision == revision => return Some(service),
            Some(_) => (Note::Change(snapshot), Touch::File(path.clone()), false),
            None => (Note::Open(snapshot), Touch::Nothing, !text.dirty),
        };
        service.docs.insert(path.clone(), Told { revision, same });
        service.note(touch, note, cx);
        let shape = service.query(path, Kind::Outline);
        let file = path.clone();
        cx.query(shape.at(Slot::of("outline", path)), move |answer| {
            let path = file.clone();

            ServersMsg::Outlined {
                path,
                revision,
                answer,
            }
        });
        for (_, asker) in self.waiting.extract_if(.., |(of, _)| of == path) {
            cx.relay(asker, service.query(path, Kind::Outline), |it| it);
        }

        Some(service)
    }

    /// Вопрос - серверу от имени спросившего; нет сервера или текст уже другой - отказ.
    fn ask(&mut self, question: Question, asker: Asker<Self>, cx: &mut Cx<Self>) {
        let Question {
            path,
            revision,
            kind,
        } = question;
        let text = cx.see::<Text>(&path);
        if text.is_none_or(|text| text.revision() != revision) {
            return cx.answer(asker, Reply::Answered(Answer::Failed));
        }
        if kind == Kind::Outline && self.due.contains_key(&path) {
            return self.waiting.push((path, asker));
        }
        match self.told(&path, cx) {
            Some(service) => cx.relay(asker, service.query(&path, kind), |it| it),
            None => cx.answer(asker, Reply::Answered(Answer::Failed)),
        }
    }

    /// Серверы, кроме сервера языка `but`, текст не держат.
    fn close(&mut self, path: &PathBuf, but: Option<Language>, cx: &mut Cx<Self>) {
        let late = self.due.contains_key(path);
        for (language, service) in &mut self.services {
            if Some(*language) == but {
                continue;
            }
            if let Some(told) = service.docs.remove(path) {
                let touch = match told.same && !late {
                    true => Touch::Nothing,
                    false => Touch::File(path.clone()),
                };
                service.note(touch, Note::Close(path.clone()), cx);
            }
        }
    }

    /// Текста сервер не получит: вопросам о файле - отказ.
    fn refuse(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        for (_, asker) in self.waiting.extract_if(.., |(of, _)| of == path) {
            cx.answer(asker, Reply::Answered(Answer::Failed));
        }
    }

    fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.due.remove(path);
        self.refuse(path, cx);
        self.problems.remove(path, cx);
        self.outlines.remove(path, cx);
    }

    /// Процесс кончился сам: замечания его файлов забыты; живший долго поднят снова.
    fn lost(&mut self, language: Language, cx: &mut Cx<Self>) {
        self.ready.remove(&language, cx);
        let Some(service) = self.services.remove(&language) else {
            return;
        };
        for path in service.docs.keys() {
            self.problems.remove(path, cx);
        }
        if cx.now - service.started < SHORT_LIFE {
            self.deferred.insert(language);
            return;
        }
        self.raise(language, cx);
    }

    /// Поднимает сервер, он получает тексты всех открытых файлов языка.
    fn raise(&mut self, language: Language, cx: &mut Cx<Self>) {
        let server = Server::new(language, cx);
        self.services.insert(language, server);
        for path in cx.ids::<Text>() {
            if cx.see::<Text>(path).and_then(|text| text.language) == Some(language) {
                self.told(path, cx);
            }
        }
    }

    /// Новый для сервера текст уходит сразу, правка - после паузы набора.
    fn prepare(&mut self, path: &PathBuf, language: Language, text: &TextView, cx: &mut Cx<Self>) {
        let Some(service) = self.services.get(&language) else {
            if !self.deferred.contains(&language) {
                self.raise(language, cx);
            }
            return;
        };
        match service.docs.get(path) {
            None => _ = self.told(path, cx),
            Some(told) if told.revision == text.revision() => _ = self.due.remove(path),
            Some(_) => _ = self.due.insert(path.clone(), cx.now + TYPING),
        }
    }

    /// Замечания сдвигаются за правками; журнал их не помнит - ждут свежих.
    fn follow(&mut self, path: &PathBuf, text: &TextView, cx: &mut Cx<Self>) {
        let behind = |held: &Held| held.revision != text.revision();
        if !self.problems.get(path).is_some_and(behind) {
            return;
        }
        let journal = cx.see::<Journal>(path);
        let Some(held) = self.problems.get_mut(path, cx) else {
            return;
        };
        let moves = journal.and_then(|journal| journal.since(held.revision));
        held.revision = text.revision();
        match moves {
            Some(moves) => held.view.lines.retain_mut(|(line, _)| {
                let moved = moved_line(*line, &moves);
                *line = moved.unwrap_or(*line);

                moved.is_some()
            }),
            None => held.view.lines.clear(),
        }
    }
}

impl Component for Servers {
    const PART: Part = Part::Servers;
    const WATCHES: &'static [Family] = &[Family::Languages, Family::Text];
    type Msg = ServersMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ServersMsg, cx: &mut Cx<Self>) {
        match msg {
            ServersMsg::Ask(question, asker) => self.ask(question, asker, cx),
            ServersMsg::Withdrawn(id) => self.waiting.retain(|(_, asker)| asker.id() != id),
            ServersMsg::Signal(language, ServerSignal::Ready(name)) => {
                self.ready.insert(language, Ready(name), cx);
            }
            ServersMsg::Signal(language, ServerSignal::Lost) => self.lost(language, cx),
            ServersMsg::Signal(
                _,
                ServerSignal::Problems {
                    path,
                    revision,
                    lines,
                },
            ) => {
                let Some(text) = cx.see::<Text>(&path) else {
                    return;
                };
                let (lines, texts): (Vec<_>, Vec<_>) = lines
                    .into_iter()
                    .enumerate()
                    .map(|(at, (line, text))| ((line, at), text))
                    .unzip();
                let texts = texts.into();
                let view = ProblemsView { lines, texts };
                self.problems
                    .insert(path.clone(), Held { revision, view }, cx);
                self.follow(&path, text, cx);
            }
            ServersMsg::Outlined {
                path,
                revision,
                answer: Answer::Cached(it) | Answer::Fresh(it),
            } if cx.see::<Text>(&path).is_some() => {
                let text = it.0;
                let shape = Shape(OutlineView { revision, text });
                self.outlines.insert(path, shape, cx);
            }
            ServersMsg::Outlined { .. } => {}
        }
    }

    /// Чужая перемена на диске: серверу ничего не уходит, его ответы о ней устарели.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        let Event::Disk(DiskEvent::Changed { paths, all }) = event else {
            return;
        };
        for service in self.services.values_mut() {
            for (path, told) in &mut service.docs {
                told.same &= !all && !paths.contains(path);
            }
            if *all {
                cx.tell(&service.sub, Touch::All, |_| {});
            }
            for path in paths {
                cx.tell(&service.sub, Touch::File(path.clone()), |_| {});
            }
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        let KeyRef::Text(path) = key else {
            // Сервер выключенного языка гаснет.
            let on = cx.see::<Languages>(&());
            let off = |language: &Language, _: &mut _| on.is_none_or(|it| !it.has(*language));
            for (language, _) in self.services.extract_if(.., off) {
                self.ready.remove(&language, cx);
            }

            return;
        };
        let text = cx.see::<Text>(path);
        let language = text.and_then(|text| text.language);
        self.close(path, language, cx);
        match text.zip(language) {
            Some((text, language)) => {
                self.prepare(path, language, text, cx);
                self.follow(path, text, cx);
            }
            None => self.forget(path, cx),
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
            if self.told(&path, cx).is_none() {
                self.refuse(&path, cx);
            }
        }
    }

    /// Серверы гаснут с состоянием; упавшие при запуске не поднимаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Servers {
            deferred: std::mem::take(&mut self.deferred),
            ..Servers::default()
        };
    }
}
