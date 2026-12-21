//! Тестовые компоненты: то, чего не показать на настоящих.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Instant};

use lsp_types::{HoverContents, InlayHintLabel, MarkedString};
use pepe_ui::{draw::TextDecorations, text::UiText};

use crate::{
    disk::{
        Disk,
        msg::{DiskEvent, SettingsWrite},
    },
    exec::{
        Component, ComponentId, ComputeView, Cx, Event, ExecEvent, Reply, SinglePublisher,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewType, ViewTypeId,
        input::{
            Action, Button, Context, Cursor, HitInfo, Input, InputSource, KeyAction, PointerCapture,
        },
        view::{
            Activity, ActivityView, Area, AreaId, AreaKind, AreaRef, AreaView, KeyHandling, Place,
            PlaceId, PlaceView, Point, Project, Rect, WorkIndicator,
        },
        views_from_state,
        work::{
            Answer, DependsOn, Invalidation, Query, RequestSlot, Subscription, SubscriptionSender,
            SubscriptionSource, WorkQueue,
        },
    },
    file_ops::msg::FileOpsEvent,
    files::view::{PanelList, PanelListView},
    highlighting::{
        Highlighting,
        msg::{FileColorsRequest, FileLineColors, HighlightingEvent},
    },
    popup::{
        Popup,
        msg::{
            Item, PopupAnswer, PopupMsg, PopupRequest, Question as PopupQuestion, QuestionOption,
        },
    },
    requirements::{Requirements, msg as need},
    servers::{
        Servers,
        msg::{Question, QuestionKind, ServerResponse},
    },
    system::{Inlays, ServerAnswer, ServerEvent, ServerReply, ServerStart, System},
    texts::{
        msg::{CommandKind, OpenParams, TextsEvent, TextsMsg},
        view::{Decorations, Text},
    },
    unsaved_changes::{UnsavedChanges, msg::CanSwitchProject},
    widget::list::{List, Rows},
};

/// Сколько действий пользователя видел `Echo`.
pub struct ActionCount;

impl ViewType for ActionCount {
    type Publisher = SinglePublisher<EchoProbe>;
    type Id = ();
    type Value = usize;
}

/// Тестовый компонент: на каждое действие пользователя меняет своё опубликованное.
#[derive(Default)]
pub struct EchoProbe {
    count: TrackedMap<Count>,
}

#[derive(Default)]
struct Count(usize);

views_from_state! { EchoProbe {
    count: Count[id: ()] => { ActionCount(id) }
} }

impl ComputeView<ActionCount> for Count {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> usize {
        self.0
    }
}

impl Component for EchoProbe {
    const ID: ComponentId = ComponentId::EchoProbe;
    const WATCHES: &'static [ViewTypeId] = &[];
    type Msg = crate::exec::Never;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx<Self>) {
        match msg {}
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::Exec(ExecEvent::UserInput(_)) = event {
            if self.count.get(&()).is_none() {
                self.count.insert((), Count::default(), cx);
            }
            if let Some(count) = self.count.get_mut(&(), cx) {
                count.0 += 1;
            }
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = EchoProbe::default();
    }
}

/// Что запомнил `Witness`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObserverRecordView {
    /// `Mark` на каждом действии пользователя.
    pub marks: Vec<Option<usize>>,
    /// Ответы сервера по порядку; отказ - `None`.
    pub answers: Vec<Option<String>>,
    /// Они же, как пришли.
    pub told: Vec<Reply<ServerResponse>>,
    /// Ответы о программах по порядку.
    pub needs: Vec<Reply<need::RequirementAnswer>>,
    /// Сколько раз просили записать.
    pub written: usize,
    /// Ответы на окошко по порядку.
    pub chosen: Vec<Reply<PopupAnswer>>,
    /// Изменения снаружи на диске.
    pub changes: usize,
    /// Отказы по порядку.
    pub refused: Vec<UiText>,
    /// Цвета кусков файла: ответы по порядку.
    pub tints: Vec<Reply<FileLineColors>>,
    /// Отказы подсветки.
    pub failures: Vec<String>,
    /// Команды текстам по порядку.
    pub did: Vec<CommandKind>,
    /// Ответы о записи настроек по порядку.
    pub stored: Vec<Reply<Result<String, String>>>,
    /// Ответы о смене проекта по порядку.
    pub left: Vec<Reply<bool>>,
}

pub struct ObserverRecord;

impl ViewType for ObserverRecord {
    type Publisher = SinglePublisher<ObserverProbe>;
    type Id = ();
    type Value = ObserverRecordView;
}

/// Есть ли текст, по мнению вида другого компонента.
pub struct TextPresence;

impl ViewType for TextPresence {
    type Publisher = SinglePublisher<ObserverProbe>;
    type Id = PathBuf;
    type Value = bool;
}

#[derive(Debug)]
pub enum ObserverProbeMsg {
    /// Спрашивать сервер о месте правленого текста.
    Ask(QuestionKind),
    /// Спросить сервер сейчас.
    AskNow(Question),
    Answered(Reply<ServerResponse>),
    /// Записать настройки.
    Store(SettingsWrite),
    Stored(Reply<Result<String, String>>),
    /// Спросить о смене проекта.
    Leave,
    Left(Reply<bool>),
    /// Спросить о программах; место запроса - имя.
    Need(&'static str, need::Question),
    Needed(Reply<need::RequirementAnswer>),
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
    Chosen(Reply<PopupAnswer>),
    /// Окошко или меню тестового компонента; ответы - в `NoteView::chosen`.
    Pop(Box<PopupRequest>),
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
    /// Показать экран, который берёт фокус, появляясь.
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
    /// Чужой процесс, за которым следит тестовый компонент; `None` - стоит.
    Busy(Option<ActivityView>),
    /// Своя работа со значком: на месте запроса с этим именем.
    Work(WorkIndicator, &'static str),
    /// Работа на этом месте не нужна.
    Drop(&'static str),
    /// Спросить цвета кусков файла.
    Tint(FileColorsRequest),
    Tinted(Reply<FileLineColors>),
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

/// Место запроса вопроса о файле.
const ASKED: RequestSlot = RequestSlot::new("проба");
const WINDOW: RequestSlot = RequestSlot::new("окошко");

fn window(title: &str) -> PopupRequest {
    PopupRequest::Question(PopupQuestion {
        title: title.into(),
        options: vec![QuestionOption::new("да")],
        cancel: Some(0),
        ..PopupQuestion::default()
    })
}

/// Тестовый наблюдатель.
#[derive(Default)]
pub struct ObserverProbe {
    note: TrackedMap<ObserverRecordView>,
    has: TrackedMap<Watched>,
    tree: TrackedMap<Tree>,
    list: TrackedMap<Completion>,
    line: TrackedMap<Line>,
    drawer: TrackedMap<Drawer>,
    screen: TrackedMap<Screen>,
    paints: TrackedMap<Paints>,
    busy: TrackedMap<Busy>,
    hits: TrackedMap<Hits>,
    ask: Option<QuestionKind>,
    known: BTreeMap<PathBuf, u64>,
    write: Option<PathBuf>,
    circle: bool,
    sub: Option<Subscription>,
}

/// Слова ответа: подсказка и подсказки в коде, остальное - видом.
fn words(found: &ServerAnswer) -> String {
    match found {
        ServerAnswer::Hover(Some(hover)) => match &hover.contents {
            HoverContents::Scalar(MarkedString::String(text)) => text.clone(),
            other => format!("{other:?}"),
        },
        ServerAnswer::Inlays(Inlays(hints)) => match hints.first().map(|it| &it.label) {
            Some(InlayHintLabel::String(text)) => text.clone(),
            _ => String::new(),
        },
        other => format!("{other:?}"),
    }
}

struct Serve;

impl SubscriptionSource for Serve {
    type Item = ServerEvent;

    fn open(self, world: &dyn System, feed: SubscriptionSender<ServerEvent>) {
        let start = ServerStart {
            root: PathBuf::new(),
            command: vec!["python".into()],
            options: None,
        };
        world.start_server(start, feed);
    }
}

const RECALL: RequestSlot = RequestSlot::new("помнит");

struct Watched;
struct Tree;
struct Completion {
    strokes: bool,
}

pub const LIST: AreaRef = AreaRef {
    component: ComponentId::ObserverProbe,
    area: AreaId::Menu,
};
struct Line;
struct Drawer;
struct Screen;
struct Paints(TextDecorations);
struct Busy(ActivityView);

/// Строки списка и выбранная.
struct Hits(Vec<String>, List);

/// Область дерева: фокус берёт, появляясь - нет.
pub const TREE: AreaRef = AreaRef {
    component: ComponentId::ObserverProbe,
    area: AreaId::Root,
};

/// Область, которая стоит поверх текста, пока меню открыто.
pub const DRAWER: AreaRef = AreaRef {
    component: ComponentId::ObserverProbe,
    area: AreaId::Editor,
};

/// Экран.
pub const SCREEN: AreaRef = AreaRef {
    component: ComponentId::ObserverProbe,
    area: AreaId::Frame,
};

/// Своя строка ввода.
pub const LINE_AREA: AreaRef = AreaRef {
    component: ComponentId::ObserverProbe,
    area: AreaId::InputLine,
};

views_from_state! { ObserverProbe {
    note: ObserverRecordView[id: ()] => { ObserverRecord(id) }
    has: Watched[path: PathBuf] => { TextPresence(path) }
    tree: Tree[id: ()] => {
        Area(TREE),
        Place(PlaceId { area: TREE, parent: TREE }),
    }
    list: Completion[id: ()] => {
        Area(LIST),
        Place(PlaceId { area: LIST, parent: LIST }),
    }
    line: Line[id: ()] => {
        Area(LINE_AREA),
        Place(PlaceId { area: LINE_AREA, parent: LINE_AREA }),
    }
    drawer: Drawer[id: ()] => {
        Area(DRAWER),
        Place(PlaceId { area: DRAWER, parent: DRAWER }),
    }
    screen: Screen[id: ()] => {
        Area(SCREEN),
        Place(PlaceId { area: SCREEN, parent: SCREEN }),
    }
    busy: Busy[id: ()] => { Activity(ComponentId::ObserverProbe) }
    hits: Hits[id: ()] => {
        PanelList(ComponentId::ObserverProbe),
        Area(AreaRef { component: ComponentId::ObserverProbe, area: AreaId::PanelList }),
    }
    paints: Paints[path: PathBuf] => { Decorations((ComponentId::ObserverProbe, path)) }
} }

impl ComputeView<ObserverRecord> for ObserverRecordView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ObserverRecordView {
        self.clone()
    }
}

impl ComputeView<TextPresence> for Watched {
    fn compute_view(&self, path: &PathBuf, seen: &mut TrackingReader) -> bool {
        seen.read::<Text>(path).is_some()
    }
}

impl ComputeView<Area> for Completion {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let (dismiss, passes) = (true, true);

        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Completion,
                accepts_text: false,
                sees_unhandled: true,
            }),
            actions: &[
                KeyAction::ListUp,
                KeyAction::ListDown,
                KeyAction::CompletionInsert,
                KeyAction::CommonCancel,
            ],
            captures_shortcuts: self.strokes,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: dismiss,
                click_through: passes,
            })
        }
    }
}

impl ComputeView<Place> for Completion {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PlaceView {
        Rect::new(700.0, 300.0, 100.0, 100.0).into()
    }
}

impl ComputeView<Area> for Tree {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Tree,
                accepts_text: false,
                sees_unhandled: false,
            }),
            actions: &[KeyAction::NavBack, KeyAction::NavForward],
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for Tree {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PlaceView {
        Rect::new(700.0, 300.0, 100.0, 100.0).into()
    }
}

impl ComputeView<Area> for Screen {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> AreaView {
        AreaView {
            takes_focus: true,
            ..ComputeView::<Area>::compute_view(&Tree, &(), seen)
        }
    }
}

impl ComputeView<Place> for Screen {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PlaceView {
        Rect::new(700.0, 200.0, 100.0, 100.0).into()
    }
}

impl ComputeView<PanelList> for Hits {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
            label: UiText::List,
            count: self.0.len(),
        }
    }
}

impl ComputeView<Area> for Hits {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> AreaView {
        AreaView {
            actions: &[
                KeyAction::ListUp,
                KeyAction::ListDown,
                KeyAction::ListPageUp,
                KeyAction::ListPageDown,
                KeyAction::ListFirst,
                KeyAction::ListLast,
                KeyAction::ListAccept,
                KeyAction::ListOpenAside,
                KeyAction::CommonCancel,
            ],
            ..ComputeView::<Area>::compute_view(&Tree, &(), seen)
        }
    }
}

impl ObserverProbe {
    fn hit(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        let Some(Hits(rows, list)) = self.hits.get_mut(&(), cx) else {
            return;
        };
        match act {
            KeyAction::CommonCancel => _ = self.hits.remove(&(), cx),
            KeyAction::ListAccept | KeyAction::ListOpenAside => {
                let (path, at) = (root.join(&rows[list.selected()]), None);
                let how = OpenParams {
                    show: true,
                    in_other_pane: act == KeyAction::ListOpenAside,
                    ..OpenParams::default()
                };
                cx.send(TextsMsg::Open { path, at, how });
            }
            _ => {
                let shape = Rows::PartialLast {
                    count: rows.len(),
                    page: 9.5,
                };
                if let Some(row) = list.step(act, shape, true, |_| false) {
                    list.select(row, shape, cx.now);
                }
            }
        }
    }
}

impl ComputeView<Activity> for Busy {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Option<ActivityView> {
        Some(self.0)
    }
}

impl ComputeView<Decorations> for Paints {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        self.0.clone()
    }
}

impl ComputeView<Area> for Drawer {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl ComputeView<Place> for Drawer {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let menu = AreaRef::new(ComponentId::Popup, AreaId::Menu);
        let y = match seen.read::<Area>(&menu) {
            Some(_) => 80.0,
            None => 300.0,
        };

        Rect::new(500.0, y, 100.0, 60.0).into()
    }
}

impl ComputeView<Area> for Line {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: &[KeyAction::CommonCancel],
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: false,
                keeps_focus: false,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<Place> for Line {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PlaceView {
        Rect::new(600.0, 300.0, 100.0, 20.0).into()
    }
}

impl ObserverProbe {
    fn observed(&mut self, cx: &mut Cx<Self>) -> Option<&mut ObserverRecordView> {
        if self.note.get(&()).is_none() {
            self.note.insert((), ObserverRecordView::default(), cx);
        }

        self.note.get_mut(&(), cx)
    }
}

impl Component for ObserverProbe {
    const ID: ComponentId = ComponentId::ObserverProbe;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text];
    type Msg = ObserverProbeMsg;
    type Event = FileOpsEvent;

    fn handle(&mut self, msg: ObserverProbeMsg, cx: &mut Cx<Self>) {
        match msg {
            ObserverProbeMsg::Ask(kind) => self.ask = Some(kind),
            ObserverProbeMsg::AskNow(question) => {
                cx.ask::<Servers>(question, ASKED, ObserverProbeMsg::Answered);
            }
            ObserverProbeMsg::Need(name, question) => {
                cx.ask::<Requirements>(question, RequestSlot::new(name), ObserverProbeMsg::Needed);
            }
            ObserverProbeMsg::Store(settings) => {
                cx.ask::<Disk>(
                    settings,
                    RequestSlot::new("settings"),
                    ObserverProbeMsg::Stored,
                );
            }
            ObserverProbeMsg::Stored(said) => {
                if let Some(note) = self.observed(cx) {
                    note.stored.push(said);
                }
            }
            ObserverProbeMsg::Leave => cx.ask::<UnsavedChanges>(
                CanSwitchProject,
                RequestSlot::new("leave"),
                ObserverProbeMsg::Left,
            ),
            ObserverProbeMsg::Left(said) => {
                if let Some(note) = self.observed(cx) {
                    note.left.push(said);
                }
            }
            ObserverProbeMsg::Needed(said) => {
                if let Some(note) = self.observed(cx) {
                    note.needs.push(said);
                }
            }
            ObserverProbeMsg::Answered(said) => {
                let words = match &said {
                    Reply::Answered(ServerResponse::Cached(it) | ServerResponse::Fresh(it)) => {
                        Some(words(&it.found))
                    }
                    _ => None,
                };
                if let Some(note) = self.observed(cx) {
                    note.answers.push(words);
                    note.told.push(said);
                }
            }
            ObserverProbeMsg::Write(path) => self.write = Some(path),
            ObserverProbeMsg::Now => {
                let Some(path) = self.write.take() else {
                    return;
                };
                let write = Query::new(WorkQueue::Writes, move |_| {
                    std::fs::write(path, "след").is_ok()
                });
                cx.query(write, |_| ObserverProbeMsg::Done);
            }
            ObserverProbeMsg::Done => {
                if let Some(note) = self.observed(cx) {
                    note.written += 1;
                }
            }
            ObserverProbeMsg::Has(path) => _ = self.has.insert(path, Watched, cx),
            ObserverProbeMsg::Tree => _ = self.tree.insert((), Tree, cx),
            ObserverProbeMsg::List { strokes } => {
                _ = self.list.insert((), Completion { strokes }, cx)
            }
            ObserverProbeMsg::Outdate(path) => {
                cx.invalidate_answers(WorkQueue::Highlight, Invalidation::File(path))
            }
            ObserverProbeMsg::Keep => {
                let work = Query::new(WorkQueue::Reads, |_| ()).must_finish();
                cx.query(work.in_slot(RequestSlot::new("хранит")), |_| {
                    ObserverProbeMsg::Nothing
                });
            }
            ObserverProbeMsg::Cancel => cx.cancel(ASKED),
            ObserverProbeMsg::Window => {
                self.observed(cx);
                cx.ask::<Popup>(window("проба"), WINDOW, ObserverProbeMsg::Chosen);
            }
            ObserverProbeMsg::OtherWindow => {
                let slot = RequestSlot::new("другое окошко");
                cx.ask::<Popup>(window("другая проба"), slot, ObserverProbeMsg::Chosen);
            }
            ObserverProbeMsg::Chosen(reply) => {
                if let Some(note) = self.observed(cx) {
                    note.chosen.push(reply);
                }
            }
            ObserverProbeMsg::Pop(ask) => cx.ask::<Popup>(*ask, WINDOW, ObserverProbeMsg::Chosen),
            ObserverProbeMsg::Reload(items) => {
                let owner = ComponentId::ObserverProbe;
                cx.send(PopupMsg::ReplaceItems { owner, items });
            }
            ObserverProbeMsg::CloseWindow => cx.cancel(WINDOW),
            ObserverProbeMsg::Moved { old, new } => cx.emit(FileOpsEvent::Moved { old, new }),
            ObserverProbeMsg::Drawer => _ = self.drawer.insert((), Drawer, cx),
            ObserverProbeMsg::Line => _ = self.line.insert((), Line, cx),
            ObserverProbeMsg::Screen => _ = self.screen.insert((), Screen, cx),
            ObserverProbeMsg::Decor(path, decor) => {
                _ = self.paints.insert(path, Paints(*decor), cx)
            }
            ObserverProbeMsg::Busy(Some(busy)) => _ = self.busy.insert((), Busy(busy), cx),
            ObserverProbeMsg::Busy(None) => _ = self.busy.remove(&(), cx),
            ObserverProbeMsg::Work(sign, slot) => {
                let work = Query::new(WorkQueue::Reads, |_| ()).indicator(sign);
                cx.query(work.in_slot(RequestSlot::new(slot)), |_| {
                    ObserverProbeMsg::Nothing
                });
            }
            ObserverProbeMsg::Drop(slot) => cx.cancel(RequestSlot::new(slot)),
            ObserverProbeMsg::Tint(question) => {
                let slot = RequestSlot::for_file("куски", &question.path);
                cx.ask::<Highlighting>(question, slot, ObserverProbeMsg::Tinted);
            }
            ObserverProbeMsg::Tinted(reply) => {
                if let Some(note) = self.observed(cx) {
                    note.tints.push(reply);
                }
            }
            ObserverProbeMsg::Circle => {
                cx.send(ObserverProbeMsg::Nothing);
                cx.send(ObserverProbeMsg::Nothing);
                cx.send(ObserverProbeMsg::Circle);
            }
            ObserverProbeMsg::Nothing => {}
            ObserverProbeMsg::CloseAfter { left: 0, path } => {
                cx.send(TextsMsg::CloseDiscarding { paths: vec![path] })
            }
            ObserverProbeMsg::CloseAfter { left, path } => cx.send(ObserverProbeMsg::CloseAfter {
                left: left - 1,
                path,
            }),
            ObserverProbeMsg::CircleOnWritten => self.circle = true,
            ObserverProbeMsg::Serve => {
                self.sub = Some(cx.subscribe(Serve, |_| ObserverProbeMsg::Signal))
            }
            ObserverProbeMsg::Signal => {}
            ObserverProbeMsg::Recall { cancel } => {
                let Some(sub) = &self.sub else {
                    return;
                };
                let id = sub.id();
                let query = Query::to_process(sub, move |world, answer| {
                    let read = |_| ServerReply(Ok(Arc::new(ServerAnswer::Hover(None))));
                    world.ask_server(id, "нет", serde_json::Value::Null, answer.map(read));
                })
                .cached_for(DependsOn::Project, "вопрос".into());
                if cancel {
                    cx.send(ObserverProbeMsg::CancelRecall);
                }
                cx.query(query.in_slot(RECALL), ObserverProbeMsg::Recalled);
            }
            ObserverProbeMsg::Recalled(_) => {
                if let Some(note) = self.observed(cx) {
                    note.written += 1;
                }
            }
            ObserverProbeMsg::CancelRecall => cx.cancel(RECALL),
            ObserverProbeMsg::Hits(rows) => {
                _ = self.hits.insert((), Hits(rows, List::default()), cx)
            }
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Highlighting(HighlightingEvent::Failed(error)) => {
                if let Some(note) = self.observed(cx) {
                    note.failures.push(error.clone());
                }
            }
            Event::Texts(TextsEvent::CommandDone {
                command_kind: did, ..
            }) => {
                if let Some(note) = self.observed(cx) {
                    note.did.push(did.clone());
                }
            }
            Event::Exec(ExecEvent::UserInput(_)) => {
                let mark = cx.read::<ActionCount>(&()).copied();
                if let Some(note) = self.observed(cx) {
                    note.marks.push(mark);
                }
            }
            Event::Exec(ExecEvent::ActionRefused(why)) => {
                if let Some(note) = self.observed(cx) {
                    note.refused.push(*why);
                }
            }
            Event::Disk(DiskEvent::Written { .. }) if self.write.is_some() => {
                cx.send(ObserverProbeMsg::Now);
            }
            Event::Disk(DiskEvent::Written { .. }) if std::mem::take(&mut self.circle) => {
                cx.send(ObserverProbeMsg::Circle);
            }
            Event::Disk(DiskEvent::Changed { .. }) => {
                if let Some(note) = self.observed(cx) {
                    note.changes += 1;
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        let (ViewId::Text(path), Some(kind)) = (key, self.ask.clone()) else {
            return;
        };
        let Some(revision) = cx.read::<Text>(path).map(|text| text.revision()) else {
            return;
        };
        if self.known.insert(path.clone(), revision) != Some(revision) {
            let path = path.clone();
            let question = Question {
                path,
                revision,
                kind,
            };
            cx.ask::<Servers>(question, ASKED, ObserverProbeMsg::Answered);
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        // Область дерева перетаскивают.
        if let (
            AreaId::Root,
            Input::Pointer {
                button: Button::Left,
                ..
            },
        ) = (area, &input)
        {
            cx.capture_pointer(PointerCapture::DragItem);
        }
        if let (AreaId::PanelList, Input::Action(act, _)) = (area, &input) {
            self.hit(*act, cx);
        }
        if let (AreaId::InputLine, Input::Close | Input::Action(KeyAction::CommonCancel, _)) =
            (area, input)
        {
            self.line.remove(&(), cx);
        }
    }

    /// Левая и правая половины области - разные цели.
    fn hit_test(&self, _: &AreaId, at: Point, _: Instant, _: &ViewReader) -> Option<HitInfo> {
        Some(HitInfo {
            menu_action: Some(Action::Menu),
            source: InputSource::Row(usize::from(at.x >= 750.0)),
            cursor: Cursor::Pointer,
            ..HitInfo::default()
        })
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = ObserverProbe::default();
    }
}
