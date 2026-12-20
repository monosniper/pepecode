//! Пробные компоненты: то, чего не показать на настоящих.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Instant};

use lsp_types::{HoverContents, InlayHintLabel, MarkedString};
use pepe_ui::{draw::TextDecorations, text::Text as Label};

use crate::{
    disk::{
        Disk,
        msg::{DiskEvent, Settings},
    },
    exec::{
        Component, Cx, Event, ExecEvent, Family, Key, KeyRef, One, Part, Reader, Reply, Seen,
        Tracked, View, feeds,
        input::{Act, Button, Context, Cursor, Grab, Input, K, Source, Under},
        view::{
            Activity, ActivityView, Area, AreaId, AreaKind, AreaRef, AreaView, Keys, Place,
            PlaceId, PlaceView, Point, Project, Rect, Sign,
        },
        work::{About, Answer, Feed, Lane, Query, Slot, Stream, Sub, Touch},
    },
    file_ops::msg::FileOpsEvent,
    files::view::{Listing, ListingView},
    guard::{Guard, msg::Leave},
    need::{Need, msg as need},
    parse::{
        Parse,
        msg::{FileTint, ParseEvent, Question as TintQuestion},
    },
    popup::{
        Popup,
        msg::{Ask, Choice, Item, Picked, PopupMsg, Question as PopupQuestion},
    },
    servers::{
        Servers,
        msg::{Kind, Question, Told},
    },
    texts::{
        msg::{Did, How, TextsEvent, TextsMsg},
        view::{Decor, Text},
    },
    widget::list::{List, Rows},
    world::{Found, Inlays, ServerReply, ServerSignal, Start, World},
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
        if let Event::Exec(ExecEvent::Acted(_)) = event {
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
    /// Ответы сервера по порядку; отказ - `None`.
    pub answers: Vec<Option<String>>,
    /// Они же, как пришли.
    pub told: Vec<Reply<Told>>,
    /// Ответы о программах по порядку.
    pub needs: Vec<Reply<need::Answer>>,
    /// Сколько раз просили записать.
    pub written: usize,
    /// Ответы на окошко по порядку.
    pub chosen: Vec<Reply<Picked>>,
    /// Чужие перемены на диске.
    pub changes: usize,
    /// Отказы по порядку.
    pub refused: Vec<Label>,
    /// Цвета кусков файла: ответы по порядку.
    pub tints: Vec<Reply<FileTint>>,
    /// Отказы подсветки.
    pub failures: Vec<String>,
    /// Команды текстам по порядку.
    pub did: Vec<Did>,
    /// Ответы о записи настроек по порядку.
    pub stored: Vec<Reply<Result<String, String>>>,
    /// Ответы о смене проекта по порядку.
    pub left: Vec<Reply<bool>>,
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
    /// Спросить сервер сейчас.
    AskNow(Question),
    Answered(Reply<Told>),
    /// Записать настройки.
    Store(Settings),
    Stored(Reply<Result<String, String>>),
    /// Спросить о смене проекта.
    Leave,
    Left(Reply<bool>),
    /// Спросить о программах; место вопроса - имя.
    Need(&'static str, need::Question),
    Needed(Reply<need::Answer>),
    /// На конец записи файла писать свой.
    Write(PathBuf),
    Now,
    Done,
    /// Следить за текстом видом.
    Has(PathBuf),
    /// Показать область дерева.
    Tree,
    /// Список дополнения; `strokes` - вместо него запись сочетаний.
    List {
        strokes: bool,
    },
    /// Работа, которую отменить нельзя.
    Keep,
    /// Сохранённые цвета файла устарели.
    Outdate(PathBuf),
    /// Вопрос о файле не нужен.
    Cancel,
    /// Открыть окошко вопроса, сменив своё опубликованное.
    Window,
    Chosen(Reply<Picked>),
    /// Окошко или меню пробы; ответы - в `NoteView::chosen`.
    Pop(Box<Ask>),
    /// Другие строки её меню.
    Reload(Vec<Item>),
    /// Открыть второе окошко, не отменяя первого.
    OtherWindow,
    /// Окошко вопроса не нужно.
    CloseWindow,
    /// Файл или папка переехали.
    Moved {
        old: PathBuf,
        new: PathBuf,
    },
    /// Открыть свою строку ввода.
    Line,
    /// Показать область, которая уезжает, когда меню закрыто.
    Drawer,
    /// Показать экран, который берёт клавиши, появляясь.
    Screen,
    /// Слать это сообщение себе без конца, с пустыми между ними.
    Circle,
    Nothing,
    /// Слать себе, пока не кончится `left`, затем закрыть текст.
    CloseAfter {
        left: usize,
        path: PathBuf,
    },
    /// Слать `Circle` - на конец записи.
    CircleOnWritten,
    /// Оформить текст.
    Decor(PathBuf, Box<TextDecorations>),
    /// Чужой процесс, за которым следит проба; `None` - стоит.
    Busy(Option<ActivityView>),
    /// Своя работа со знаком: на месте с этим именем.
    Work(Sign, &'static str),
    /// Работа на этом месте не нужна.
    Drop(&'static str),
    /// Спросить цвета кусков файла.
    Tint(TintQuestion),
    Tinted(Reply<FileTint>),
    /// Свой сервер.
    Serve,
    Signal,
    /// Вопрос серверу с памятью; `cancel` - прежним шагом той же доставки он отменён.
    Recall {
        cancel: bool,
    },
    Recalled(Answer<ServerReply>),
    CancelRecall,
    /// Список файлов на месте дерева; стрелки ходят по нему, Enter открывает, Esc закрывает.
    Hits(Vec<String>),
}

/// Место вопроса о файле.
const ASKED: Slot = Slot::new("проба");
const WINDOW: Slot = Slot::new("окошко");

fn window(title: &str) -> Ask {
    Ask::Question(PopupQuestion {
        title: title.into(),
        options: vec![Choice::new("да")],
        cancel: Some(0),
        ..PopupQuestion::default()
    })
}

/// Пробный наблюдатель.
#[derive(Default)]
pub struct Witness {
    note: Tracked<NoteView>,
    has: Tracked<Watched>,
    tree: Tracked<Tree>,
    list: Tracked<Completion>,
    line: Tracked<Line>,
    drawer: Tracked<Drawer>,
    screen: Tracked<Screen>,
    paints: Tracked<Paints>,
    busy: Tracked<Busy>,
    hits: Tracked<Hits>,
    ask: Option<Kind>,
    known: BTreeMap<PathBuf, u64>,
    write: Option<PathBuf>,
    circle: bool,
    sub: Option<Sub>,
}

/// Слова ответа: подсказка и подсказки в коде, остальное - видом.
fn words(found: &Found) -> String {
    match found {
        Found::Info(Some(hover)) => match &hover.contents {
            HoverContents::Scalar(MarkedString::String(text)) => text.clone(),
            other => format!("{other:?}"),
        },
        Found::Inlays(Inlays(hints)) => match hints.first().map(|it| &it.label) {
            Some(InlayHintLabel::String(text)) => text.clone(),
            _ => String::new(),
        },
        other => format!("{other:?}"),
    }
}

struct Serve;

impl Stream for Serve {
    type Item = ServerSignal;

    fn open(self, world: &dyn World, feed: Feed<ServerSignal>) {
        let start = Start {
            root: PathBuf::new(),
            command: vec!["python".into()],
            options: None,
        };
        world.serve(start, feed);
    }
}

const RECALL: Slot = Slot::new("помнит");

struct Watched;
struct Tree;
struct Completion {
    strokes: bool,
}

pub const LIST: AreaRef = AreaRef {
    part: Part::Witness,
    area: AreaId::Menu,
};
struct Line;
struct Drawer;
struct Screen;
struct Paints(TextDecorations);
struct Busy(ActivityView);

/// Строки списка и выбранная.
struct Hits(Vec<String>, List);

/// Область дерева: клавиши берёт, появляясь - нет.
pub const TREE: AreaRef = AreaRef {
    part: Part::Witness,
    area: AreaId::Root,
};

/// Область, которая стоит поверх текста, пока меню открыто.
pub const DRAWER: AreaRef = AreaRef {
    part: Part::Witness,
    area: AreaId::Editor,
};

/// Экран.
pub const SCREEN: AreaRef = AreaRef {
    part: Part::Witness,
    area: AreaId::Frame,
};

/// Своя строка ввода.
pub const LINE_AREA: AreaRef = AreaRef {
    part: Part::Witness,
    area: AreaId::Prompt,
};

feeds! { Witness {
    note: NoteView[id: ()] => { Note(id) }
    has: Watched[path: PathBuf] => { Has(path) }
    tree: Tree[id: ()] => {
        Area(TREE),
        Place(PlaceId { area: TREE, by: TREE }),
    }
    list: Completion[id: ()] => {
        Area(LIST),
        Place(PlaceId { area: LIST, by: LIST }),
    }
    line: Line[id: ()] => {
        Area(LINE_AREA),
        Place(PlaceId { area: LINE_AREA, by: LINE_AREA }),
    }
    drawer: Drawer[id: ()] => {
        Area(DRAWER),
        Place(PlaceId { area: DRAWER, by: DRAWER }),
    }
    screen: Screen[id: ()] => {
        Area(SCREEN),
        Place(PlaceId { area: SCREEN, by: SCREEN }),
    }
    busy: Busy[id: ()] => { Activity(Part::Witness) }
    hits: Hits[id: ()] => {
        Listing(Part::Witness),
        Area(AreaRef { part: Part::Witness, area: AreaId::Listing }),
    }
    paints: Paints[path: PathBuf] => { Decor((Part::Witness, path)) }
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

impl View<Area> for Completion {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        let (dismiss, passes) = (true, true);

        AreaView {
            keys: Some(Keys {
                context: Context::Completion,
                text: false,
                passing: true,
            }),
            acts: &[K::ListUp, K::ListDown, K::CompletionInsert, K::CommonCancel],
            strokes: self.strokes,
            ..AreaView::plain(AreaKind::Overlay { dismiss, passes })
        }
    }
}

impl View<Place> for Completion {
    fn view(&self, (): &(), _: &mut Reader) -> PlaceView {
        Rect::new(700.0, 300.0, 100.0, 100.0).into()
    }
}

impl View<Area> for Tree {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Tree,
                text: false,
                passing: false,
            }),
            acts: &[K::NavBack, K::NavForward],
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Tree {
    fn view(&self, (): &(), _: &mut Reader) -> PlaceView {
        Rect::new(700.0, 300.0, 100.0, 100.0).into()
    }
}

impl View<Area> for Screen {
    fn view(&self, (): &(), seen: &mut Reader) -> AreaView {
        AreaView {
            take: true,
            ..View::<Area>::view(&Tree, &(), seen)
        }
    }
}

impl View<Place> for Screen {
    fn view(&self, (): &(), _: &mut Reader) -> PlaceView {
        Rect::new(700.0, 200.0, 100.0, 100.0).into()
    }
}

impl View<Listing> for Hits {
    fn view(&self, (): &(), _: &mut Reader) -> ListingView {
        ListingView {
            label: Label::List,
            count: self.0.len(),
        }
    }
}

impl View<Area> for Hits {
    fn view(&self, (): &(), seen: &mut Reader) -> AreaView {
        AreaView {
            acts: &[
                K::ListUp,
                K::ListDown,
                K::ListPageUp,
                K::ListPageDown,
                K::ListFirst,
                K::ListLast,
                K::ListAccept,
                K::ListOpenAside,
                K::CommonCancel,
            ],
            ..View::<Area>::view(&Tree, &(), seen)
        }
    }
}

impl Witness {
    fn hit(&mut self, act: K, cx: &mut Cx<Self>) {
        let root = cx.see::<Project>(&()).cloned().unwrap_or_default();
        let Some(Hits(rows, list)) = self.hits.get_mut(&(), cx) else {
            return;
        };
        match act {
            K::CommonCancel => _ = self.hits.remove(&(), cx),
            K::ListAccept | K::ListOpenAside => {
                let (path, at) = (root.join(&rows[list.picked()]), None);
                let how = How {
                    show: true,
                    aside: act == K::ListOpenAside,
                    ..How::default()
                };
                cx.to(TextsMsg::Open { path, at, how });
            }
            _ => {
                let shape = Rows::Cut {
                    count: rows.len(),
                    page: 9.5,
                };
                if let Some(row) = list.step(act, shape, true, |_| false) {
                    list.choose(row, shape, cx.now);
                }
            }
        }
    }
}

impl View<Activity> for Busy {
    fn view(&self, (): &(), _: &mut Reader) -> Option<ActivityView> {
        Some(self.0)
    }
}

impl View<Decor> for Paints {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> TextDecorations {
        self.0.clone()
    }
}

impl View<Area> for Drawer {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView::plain(AreaKind::Pane)
    }
}

impl View<Place> for Drawer {
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let menu = AreaRef::new(Part::Popup, AreaId::Menu);
        let y = match seen.see::<Area>(&menu) {
            Some(_) => 80.0,
            None => 300.0,
        };

        Rect::new(500.0, y, 100.0, 60.0).into()
    }
}

impl View<Area> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Prompt,
                text: true,
                passing: false,
            }),
            take: true,
            acts: &[K::CommonCancel],
            ..AreaView::plain(AreaKind::Line {
                dismiss: false,
                keeps: false,
                high: false,
            })
        }
    }
}

impl View<Place> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> PlaceView {
        Rect::new(600.0, 300.0, 100.0, 20.0).into()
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
    type Event = FileOpsEvent;

    fn handle(&mut self, msg: WitnessMsg, cx: &mut Cx<Self>) {
        match msg {
            WitnessMsg::Ask(kind) => self.ask = Some(kind),
            WitnessMsg::AskNow(question) => {
                cx.ask::<Servers>(question, ASKED, WitnessMsg::Answered);
            }
            WitnessMsg::Need(name, question) => {
                cx.ask::<Need>(question, Slot::new(name), WitnessMsg::Needed);
            }
            WitnessMsg::Store(settings) => {
                cx.ask::<Disk>(settings, Slot::new("settings"), WitnessMsg::Stored);
            }
            WitnessMsg::Stored(said) => {
                if let Some(note) = self.note(cx) {
                    note.stored.push(said);
                }
            }
            WitnessMsg::Leave => cx.ask::<Guard>(Leave, Slot::new("leave"), WitnessMsg::Left),
            WitnessMsg::Left(said) => {
                if let Some(note) = self.note(cx) {
                    note.left.push(said);
                }
            }
            WitnessMsg::Needed(said) => {
                if let Some(note) = self.note(cx) {
                    note.needs.push(said);
                }
            }
            WitnessMsg::Answered(said) => {
                let words = match &said {
                    Reply::Answered(Told::Cached(it) | Told::Fresh(it)) => Some(words(&it.found)),
                    _ => None,
                };
                if let Some(note) = self.note(cx) {
                    note.answers.push(words);
                    note.told.push(said);
                }
            }
            WitnessMsg::Write(path) => self.write = Some(path),
            WitnessMsg::Now => {
                let Some(path) = self.write.take() else {
                    return;
                };
                let write = Query::new(Lane::Writes, move |_| std::fs::write(path, "след").is_ok());
                cx.query(write, |_| WitnessMsg::Done);
            }
            WitnessMsg::Done => {
                if let Some(note) = self.note(cx) {
                    note.written += 1;
                }
            }
            WitnessMsg::Has(path) => _ = self.has.insert(path, Watched, cx),
            WitnessMsg::Tree => _ = self.tree.insert((), Tree, cx),
            WitnessMsg::List { strokes } => _ = self.list.insert((), Completion { strokes }, cx),
            WitnessMsg::Outdate(path) => cx.outdate(Lane::Highlight, Touch::File(path)),
            WitnessMsg::Keep => {
                let work = Query::new(Lane::Reads, |_| ()).keep();
                cx.query(work.at(Slot::new("хранит")), |_| WitnessMsg::Nothing);
            }
            WitnessMsg::Cancel => cx.cancel(ASKED),
            WitnessMsg::Window => {
                self.note(cx);
                cx.ask::<Popup>(window("проба"), WINDOW, WitnessMsg::Chosen);
            }
            WitnessMsg::OtherWindow => {
                let slot = Slot::new("другое окошко");
                cx.ask::<Popup>(window("другая проба"), slot, WitnessMsg::Chosen);
            }
            WitnessMsg::Chosen(reply) => {
                if let Some(note) = self.note(cx) {
                    note.chosen.push(reply);
                }
            }
            WitnessMsg::Pop(ask) => cx.ask::<Popup>(*ask, WINDOW, WitnessMsg::Chosen),
            WitnessMsg::Reload(items) => {
                let owner = Part::Witness;
                cx.to(PopupMsg::Reload { owner, items });
            }
            WitnessMsg::CloseWindow => cx.cancel(WINDOW),
            WitnessMsg::Moved { old, new } => cx.emit(FileOpsEvent::Moved { old, new }),
            WitnessMsg::Drawer => _ = self.drawer.insert((), Drawer, cx),
            WitnessMsg::Line => _ = self.line.insert((), Line, cx),
            WitnessMsg::Screen => _ = self.screen.insert((), Screen, cx),
            WitnessMsg::Decor(path, decor) => _ = self.paints.insert(path, Paints(*decor), cx),
            WitnessMsg::Busy(Some(busy)) => _ = self.busy.insert((), Busy(busy), cx),
            WitnessMsg::Busy(None) => _ = self.busy.remove(&(), cx),
            WitnessMsg::Work(sign, slot) => {
                let work = Query::new(Lane::Reads, |_| ()).sign(sign);
                cx.query(work.at(Slot::new(slot)), |_| WitnessMsg::Nothing);
            }
            WitnessMsg::Drop(slot) => cx.cancel(Slot::new(slot)),
            WitnessMsg::Tint(question) => {
                let slot = Slot::of("куски", &question.path);
                cx.ask::<Parse>(question, slot, WitnessMsg::Tinted);
            }
            WitnessMsg::Tinted(reply) => {
                if let Some(note) = self.note(cx) {
                    note.tints.push(reply);
                }
            }
            WitnessMsg::Circle => {
                cx.to(WitnessMsg::Nothing);
                cx.to(WitnessMsg::Nothing);
                cx.to(WitnessMsg::Circle);
            }
            WitnessMsg::Nothing => {}
            WitnessMsg::CloseAfter { left: 0, path } => cx.to(TextsMsg::Drop { paths: vec![path] }),
            WitnessMsg::CloseAfter { left, path } => cx.to(WitnessMsg::CloseAfter {
                left: left - 1,
                path,
            }),
            WitnessMsg::CircleOnWritten => self.circle = true,
            WitnessMsg::Serve => self.sub = Some(cx.subscribe(Serve, |_| WitnessMsg::Signal)),
            WitnessMsg::Signal => {}
            WitnessMsg::Recall { cancel } => {
                let Some(sub) = &self.sub else {
                    return;
                };
                let id = sub.id();
                let query = Query::to(sub, move |world, answer| {
                    let read = |_| ServerReply(Ok(Arc::new(Found::Info(None))));
                    world.ask(id, "нет", serde_json::Value::Null, answer.reading(read));
                })
                .about(About::Project, "вопрос".into());
                if cancel {
                    cx.to(WitnessMsg::CancelRecall);
                }
                cx.query(query.at(RECALL), WitnessMsg::Recalled);
            }
            WitnessMsg::Recalled(_) => {
                if let Some(note) = self.note(cx) {
                    note.written += 1;
                }
            }
            WitnessMsg::CancelRecall => cx.cancel(RECALL),
            WitnessMsg::Hits(rows) => _ = self.hits.insert((), Hits(rows, List::default()), cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Parse(ParseEvent::Failed(error)) => {
                if let Some(note) = self.note(cx) {
                    note.failures.push(error.clone());
                }
            }
            Event::Texts(TextsEvent::Ran { did, .. }) => {
                if let Some(note) = self.note(cx) {
                    note.did.push(did.clone());
                }
            }
            Event::Exec(ExecEvent::Acted(_)) => {
                let mark = cx.see::<Mark>(&()).copied();
                if let Some(note) = self.note(cx) {
                    note.marks.push(mark);
                }
            }
            Event::Exec(ExecEvent::Refused(why)) => {
                if let Some(note) = self.note(cx) {
                    note.refused.push(*why);
                }
            }
            Event::Disk(DiskEvent::Written { .. }) if self.write.is_some() => {
                cx.to(WitnessMsg::Now);
            }
            Event::Disk(DiskEvent::Written { .. }) if std::mem::take(&mut self.circle) => {
                cx.to(WitnessMsg::Circle);
            }
            Event::Disk(DiskEvent::Changed { .. }) => {
                if let Some(note) = self.note(cx) {
                    note.changes += 1;
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        let (KeyRef::Text(path), Some(kind)) = (key, self.ask.clone()) else {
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

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        // Область дерева несут.
        if let (
            AreaId::Root,
            Input::Pointer {
                button: Button::Left,
                ..
            },
        ) = (area, &input)
        {
            cx.grab(Grab::Carry);
        }
        if let (AreaId::Listing, Input::Act(act, _)) = (area, &input) {
            self.hit(*act, cx);
        }
        if let (AreaId::Prompt, Input::Close | Input::Act(K::CommonCancel, _)) = (area, input) {
            self.line.remove(&(), cx);
        }
    }

    /// Левая и правая половины области - разные цели.
    fn under(&self, _: &AreaId, at: Point, _: Instant, _: &Seen) -> Option<Under> {
        Some(Under {
            menu: Some(Act::Menu),
            source: Source::Row(usize::from(at.x >= 750.0)),
            cursor: Cursor::Pointer,
            ..Under::default()
        })
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Witness::default();
    }
}
