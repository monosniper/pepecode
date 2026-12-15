//! Серверы языка: процессы, открытые им тексты, замечания, строение файлов.

pub mod msg;
pub mod view;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::{
    config::view::{Language, Languages},
    exec::{
        Component, Cx, Family, KeyRef, Part, Reader, Tracked, View, feeds,
        work::{Answer, Feed, Lane, Stream, Sub, SubId},
    },
    follow,
    texts::view::{Journal, Text, TextView},
    world::{Note, World},
};
use msg::{ServerSignal, ServersMsg};
use view::{Outline, Problems, Server};

/// Процесс сервера и ревизии текстов, которые он знает.
struct Service {
    sub: Sub,
    docs: BTreeMap<PathBuf, u64>,
}

/// Замечания к тексту `revision`.
struct Held {
    revision: u64,
    lines: Vec<(usize, String)>,
}

struct Shape(Option<String>);

#[derive(Default)]
pub struct Servers {
    services: Tracked<Service>,
    problems: Tracked<Held>,
    outlines: Tracked<Shape>,
}

feeds! { Servers {
    services: Service[language: Language] => { Server(language) }
    problems: Held[path: PathBuf] => { Problems(path) }
    outlines: Shape[path: PathBuf] => { Outline(path) }
} }

impl View<Server> for Service {
    fn view(&self, _: &Language, _: &mut Reader) -> SubId {
        self.sub.id()
    }
}

impl View<Problems> for Held {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> Vec<(usize, String)> {
        self.lines.clone()
    }
}

impl View<Outline> for Shape {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> Option<String> {
        self.0.clone()
    }
}

struct Serve(Language);

impl Stream for Serve {
    type Item = ServerSignal;

    fn open(self, world: &dyn World, feed: Feed<ServerSignal>) {
        world.serve(self.0, feed);
    }
}

fn note(server: SubId, note: Note, cx: &mut Cx<Servers>) {
    cx.tell(Lane::Server(server), move |world| world.note(server, note));
}

impl Servers {
    /// Серверу языка `language` известен нынешний текст.
    fn tell(&mut self, path: &Path, language: Language, text: &TextView, cx: &mut Cx<Self>) {
        if self.services.get(&language).is_none() {
            let sub = cx.subscribe(Serve(language), move |it| ServersMsg::Signal(language, it));
            self.services.insert(
                language,
                Service {
                    sub,
                    docs: BTreeMap::new(),
                },
                cx,
            );
        }
        let Some(service) = self.services.get_mut(&language, cx) else {
            return;
        };
        let (server, revision) = (service.sub.id(), text.revision());
        let snapshot = text.snapshot.clone();
        match service.docs.insert(path.to_owned(), revision) {
            Some(known) if known == revision => return,
            Some(_) => note(server, Note::Change(snapshot), cx),
            None => note(server, Note::Open(snapshot), cx),
        }
        if let Some((query, key)) = view::outline(&cx.seen(), server, path) {
            let path = path.to_owned();
            cx.query_cached(query, key, move |answer| ServersMsg::Outlined {
                path: path.clone(),
                answer,
            });
        }
    }

    /// Серверы, кроме сервера языка `but`, текст не держат.
    fn close(&mut self, path: &Path, but: Option<Language>, cx: &mut Cx<Self>) {
        let others = self.services.iter().filter(|(language, service)| {
            Some(**language) != but && service.docs.contains_key(path)
        });
        for language in others.map(|(language, _)| *language).collect::<Vec<_>>() {
            let Some(service) = self.services.get_mut(&language, cx) else {
                continue;
            };
            service.docs.remove(path);
            note(service.sub.id(), Note::Close(path.to_owned()), cx);
        }
    }

    /// Сервер выключенного языка гаснет.
    fn keep_enabled(&mut self, cx: &mut Cx<Self>) {
        let on = |language| cx.see::<Languages>(&()).is_some_and(|it| it.has(language));
        let off = self
            .services
            .iter()
            .map(|(language, _)| *language)
            .filter(|it| !on(*it));
        for language in off.collect::<Vec<_>>() {
            self.services.remove(&language, cx);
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
            Some(moves) => held.lines.retain_mut(|(line, _)| {
                let moved = follow::moved_line(*line, &moves);
                *line = moved.unwrap_or(*line);

                moved.is_some()
            }),
            None => held.lines.clear(),
        }
    }
}

impl Component for Servers {
    const PART: Part = Part::Servers;
    const WATCHES: &'static [Family] = &[Family::Languages, Family::Text, Family::Changes];
    type Msg = ServersMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ServersMsg, cx: &mut Cx<Self>) {
        match msg {
            ServersMsg::Signal(language, ServerSignal::Lost) => {
                self.services.remove(&language, cx);
            }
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
                self.problems
                    .insert(path.clone(), Held { revision, lines }, cx);
                self.follow(&path, text, cx);
            }
            ServersMsg::Outlined {
                path,
                answer: Answer::Cached(it) | Answer::Fresh(it),
            } if cx.see::<Text>(&path).is_some() => {
                self.outlines.insert(path, Shape(it.0), cx);
            }
            ServersMsg::Outlined { .. } => {}
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        let path = match key {
            KeyRef::Text(path) => path,
            KeyRef::Languages(()) => return self.keep_enabled(cx),
            _ => {
                let servers = self.services.iter().map(|(_, service)| service.sub.id());

                return servers.for_each(|server| note(server, Note::Files, cx));
            }
        };
        let text = cx.see::<Text>(path);
        let language = text.and_then(|text| text.language);
        self.close(path, language, cx);
        if let Some((text, language)) = text.zip(language) {
            self.tell(path, language, text, cx);
            self.follow(path, text, cx);
        } else {
            self.problems.remove(path, cx);
            self.outlines.remove(path, cx);
        }
    }

    /// Серверы гаснут с состоянием.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Servers::default();
    }
}
