//! Пробные компоненты: то, чего не показать на настоящих.

use std::{collections::BTreeMap, path::PathBuf, time::Instant};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, Cx, Event, ExecEvent, Family, Key, KeyRef, One, Part, Reader, Reply, Seen,
        Tracked, View, feeds,
        input::{Act, Context, Cursor, Input, Source, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Keys, Place, PlaceId, PlaceView, Point, Rect,
        },
        work::{Answer, Lane, Query, Slot},
    },
    popup::{Popup, msg::Question as PopupQuestion},
    servers::{
        Servers,
        msg::{Kind, Question},
        view::ServerReply,
    },
    texts::view::Text,
};

/// Сколько действий пользователя видел `Echo`.
pub struct Mark;

impl Key for Mark {
    type Pub = One<Echo>;
    type Id = ();
    type Value = usize;
}

/// Пробный владелец: на каждое действие пользователя меняет своё опубликованное.
#[derive(Default)]
pub struct Echo {
    count: Tracked<Count>,
}

#[derive(Default)]
struct Count(usize);

feeds! { Echo {
    count: Count[id: ()] => { Mark(id) }
} }

impl View<Mark> for Count {
    fn view(&self, (): &(), _: &mut Reader) -> usize {
        self.0
    }
}

impl Component for Echo {
    const PART: Part = Part::Echo;
    const WATCHES: &'static [Family] = &[];
    type Msg = crate::exec::Never;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx<Self>) {
        match msg {}
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::Exec(ExecEvent::Acted) = event {
            if self.count.get(&()).is_none() {
                self.count.insert((), Count::default(), cx);
            }
            if let Some(count) = self.count.get_mut(&(), cx) {
                count.0 += 1;
            }
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Echo::default();
    }
}

/// Что запомнил `Witness`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteView {
    /// `Mark` на каждом действии пользователя.
    pub marks: Vec<Option<usize>>,
    /// Ответы сервера по порядку.
    pub answers: Vec<Option<String>>,
    /// Сколько раз просили записать.
    pub written: usize,
}

pub struct Note;

impl Key for Note {
    type Pub = One<Witness>;
    type Id = ();
    type Value = NoteView;
}

/// Есть ли текст, по мнению вида другого компонента.
pub struct Has;

impl Key for Has {
    type Pub = One<Witness>;
    type Id = PathBuf;
    type Value = bool;
}

#[derive(Debug)]
pub enum WitnessMsg {
    /// Спрашивать сервер о месте правленого текста.
    Ask(Kind),
    Answered(Reply<Answer<ServerReply>>),
    /// На конец записи файла писать свой.
    Write(PathBuf),
    Now,
    Done,
    /// Следить за текстом видом.
    Has(PathBuf),
    /// Показать область дерева.
    Tree,
    /// Вопрос о файле не нужен.
    Cancel,
    /// Открыть окошко вопроса, сменив своё опубликованное.
    Window,
    Chosen(Reply<usize>),
}

/// Место вопроса о файле.
const ASKED: Slot = Slot::new("проба");

/// Пробный наблюдатель.
#[derive(Default)]
pub struct Witness {
    note: Tracked<NoteView>,
    has: Tracked<Watched>,
    tree: Tracked<Tree>,
    ask: Option<Kind>,
    known: BTreeMap<PathBuf, u64>,
    write: Option<PathBuf>,
}

struct Watched;
struct Tree;

/// Область дерева: клавиши берёт, появляясь - нет.
pub const TREE: AreaRef = AreaRef {
    part: Part::Witness,
    area: AreaId::Root,
};

feeds! { Witness {
    note: NoteView[id: ()] => { Note(id) }
    has: Watched[path: PathBuf] => { Has(path) }
    tree: Tree[id: ()] => {
        Area(TREE),
        Place(PlaceId { area: TREE, by: TREE }),
    }
} }

impl View<Note> for NoteView {
    fn view(&self, (): &(), _: &mut Reader) -> NoteView {
        self.clone()
    }
}

impl View<Has> for Watched {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> bool {
        seen.see::<Text>(path).is_some()
    }
}

impl View<Area> for Tree {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Tree,
                text: false,
            }),
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Tree {
    fn view(&self, (): &(), _: &mut Reader) -> PlaceView {
        Rect::new(700.0, 300.0, 100.0, 100.0).into()
    }
}

impl Witness {
    fn note(&mut self, cx: &mut Cx<Self>) -> Option<&mut NoteView> {
        if self.note.get(&()).is_none() {
            self.note.insert((), NoteView::default(), cx);
        }

        self.note.get_mut(&(), cx)
    }
}

impl Component for Witness {
    const PART: Part = Part::Witness;
    const WATCHES: &'static [Family] = &[Family::Text];
    type Msg = WitnessMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: WitnessMsg, cx: &mut Cx<Self>) {
        match msg {
            WitnessMsg::Ask(kind) => self.ask = Some(kind),
            WitnessMsg::Answered(Reply::Answered(Answer::Cached(it) | Answer::Fresh(it))) => {
                if let Some(note) = self.note(cx) {
                    note.answers.push(it.0);
                }
            }
            WitnessMsg::Answered(_) => {
                if let Some(note) = self.note(cx) {
                    note.answers.push(None);
                }
            }
            WitnessMsg::Write(path) => self.write = Some(path),
            WitnessMsg::Now => {
                let Some(path) = self.write.take() else {
                    return;
                };
                let write = Query::new(Lane::Writes, move |_| std::fs::write(path, "след").is_ok());
                cx.query(write.keep(), |_| WitnessMsg::Done);
            }
            WitnessMsg::Done => {
                if let Some(note) = self.note(cx) {
                    note.written += 1;
                }
            }
            WitnessMsg::Has(path) => _ = self.has.insert(path, Watched, cx),
            WitnessMsg::Tree => _ = self.tree.insert((), Tree, cx),
            WitnessMsg::Cancel => cx.cancel(ASKED),
            WitnessMsg::Window => {
                self.note(cx);
                let window = PopupQuestion {
                    title: "проба".into(),
                    options: vec!["да".into()],
                    primary: 0,
                    cancel: 0,
                };
                cx.ask::<Popup>(window, Slot::new("окошко"), WitnessMsg::Chosen);
            }
            WitnessMsg::Chosen(_) => {}
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::Acted) => {
                let mark = cx.see::<Mark>(&()).copied();
                if let Some(note) = self.note(cx) {
                    note.marks.push(mark);
                }
            }
            Event::Disk(DiskEvent::Written { .. }) if self.write.is_some() => {
                cx.to(WitnessMsg::Now);
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        let (KeyRef::Text(path), Some(kind)) = (key, self.ask) else {
            return;
        };
        let Some(revision) = cx.see::<Text>(path).map(|text| text.revision()) else {
            return;
        };
        if self.known.insert(path.clone(), revision) != Some(revision) {
            let path = path.clone();
            let question = Question {
                path,
                revision,
                kind,
            };
            cx.ask::<Servers>(question, ASKED, WitnessMsg::Answered);
        }
    }

    fn input(&mut self, _: &AreaId, _: Input, _: &mut Cx<Self>) {}

    /// Левая и правая половины области - разные цели.
    fn under(&self, _: &AreaId, at: Point, _: Instant, _: &Seen) -> Under {
        Under {
            act: None,
            menu: Some(Act::TextMenu),
            source: Source::Row(usize::from(at.x >= 750.0)),
            cursor: Cursor::Hand,
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Witness::default();
    }
}
