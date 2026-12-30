//! Тестовые компоненты: в сценариях они показывают то, чего настоящие компоненты не делают.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Instant};

use lsp_types::{HoverContents, InlayHintLabel, MarkedString};
use pepe_ui::{
    draw::{DrawList, Face, Fit, TextDecorations, UiStyle},
    text::UiText,
};

use crate::{
    disk::{
        Disk,
        msg::{DiskEvent, DiskReply, DiskRequest, SettingsWrite},
    },
    exec::{
        Component, ComponentId, ComputeView, Cx, Event, ExecEvent, Reply, SinglePublisher,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewType, ViewTypeId,
        input::{
            Action, Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture,
        },
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceId, PlaceView,
            Point, Project, Rect, WorkRank, WorkView, Works,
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
        msg::{Item, PopupAnswer, PopupMsg, PopupQuestion, PopupRequest, QuestionOption},
    },
    requirements::{
        Requirements,
        msg::{RequirementAnswer, RequirementQuestion},
    },
    servers::{
        Servers,
        msg::{QuestionKind, ServerQuestion, ServerResponse},
    },
    status::msg::StatusEvent,
    system::{Inlays, ServerAnswer, ServerEvent, ServerReply, ServerStart, System},
    texts::{
        msg::{CommandKind, OpenParams, TextsEvent, TextsMsg},
        view::{Decorations, Text},
    },
    unsaved_changes::{UnsavedChanges, msg::CanSwitchProject},
    widget::list::{List, Rows},
};

/// Сколько действий пользователя видел `EchoProbe`.
pub struct ActionCount;

impl ViewType for ActionCount {
    type Publisher = SinglePublisher<EchoProbe>;
    type Id = ();
    type Value = usize;
}

/// Тестовый компонент, который меняет свой вид на каждое действие пользователя.
#[derive(Default)]
pub struct EchoProbe {
    count: TrackedMap<ActionCounter>,
}

#[derive(Default)]
struct ActionCounter(usize);

views_from_state! { EchoProbe {
    count: ActionCounter[id: ()] => { ActionCount(id) }
} }

impl ComputeView<ActionCount> for ActionCounter {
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
                self.count.insert((), ActionCounter::default(), cx);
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

/// Что запомнил `ObserverProbe`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObserverLogView {
    /// Что `ActionCount` показывал на каждом действии пользователя.
    pub action_counts: Vec<Option<usize>>,
    /// Слова ответов сервера по порядку; `None` - отказ.
    pub answers: Vec<Option<String>>,
    /// Те же ответы целиком.
    pub responses: Vec<Reply<ServerResponse>>,
    /// Ответы о программах по порядку.
    pub requirement_answers: Vec<Reply<RequirementAnswer>>,
    /// Сколько файлов записано по сообщению `WriteNow`.
    pub written_files: usize,
    /// Сколько ответов пришло на вопрос, который можно взять из кэша.
    pub cached_answers: usize,
    /// Ответы на вопросы и меню по порядку.
    pub popup_answers: Vec<Reply<PopupAnswer>>,
    /// Сколько раз `Disk` сообщил об изменении снаружи.
    pub changes: usize,
    /// Причины отказов по порядку.
    pub refused: Vec<UiText>,
    /// Ответы о цветах кусков файла по порядку.
    pub tints: Vec<Reply<FileLineColors>>,
    /// Ошибки подсветки по порядку.
    pub failures: Vec<String>,
    /// Команды, которые выполнили тексты, по порядку.
    pub commands: Vec<CommandKind>,
    /// Ответы о записи настроек по порядку.
    pub write_answers: Vec<Reply<DiskReply>>,
    /// Ответы о смене проекта по порядку.
    pub project_switch_answers: Vec<Reply<bool>>,
    /// Действия, выбранные в уведомлениях компонента, по порядку: дело и номер.
    pub chosen_actions: Vec<(UiText, usize)>,
}

pub struct ObserverLog;

impl ViewType for ObserverLog {
    type Publisher = SinglePublisher<ObserverProbe>;
    type Id = ();
    type Value = ObserverLogView;
}

/// Открыт ли текст: этот вид читает вид другого компонента.
pub struct TextPresence;

impl ViewType for TextPresence {
    type Publisher = SinglePublisher<ObserverProbe>;
    type Id = PathBuf;
    type Value = bool;
}

#[derive(Debug)]
pub enum ObserverProbeMsg {
    /// После каждой правки спрашивать сервер о тексте.
    AskOnEdit(QuestionKind),
    /// Спросить сервер сейчас.
    AskServer(ServerQuestion),
    Answered(Reply<ServerResponse>),
    /// Записать настройки.
    StoreSettings(SettingsWrite),
    Stored(Reply<DiskReply>),
    /// Спросить, можно ли сменить проект.
    AskCanSwitchProject,
    CanSwitchProjectAnswered(Reply<bool>),
    /// Спросить о программах; имя - место запроса.
    AskRequirements(&'static str, RequirementQuestion),
    RequirementAnswered(Reply<RequirementAnswer>),
    /// Когда закончится чужая запись файла, записать этот.
    Write(PathBuf),
    WriteNow,
    FileWritten,
    /// Публиковать `TextPresence` этого текста.
    WatchTextPresence(PathBuf),
    /// Показать область дерева.
    Tree,
    /// Показать список дополнения, а с `shortcuts` - область, которая перехватывает сочетания.
    ShowCompletionList {
        shortcuts: bool,
    },
    /// Начать работу, которую нельзя отменить.
    RunMustFinishWork,
    /// Сохранённые цвета файла устарели.
    Outdate(PathBuf),
    /// Отменить вопрос серверу.
    Cancel,
    /// Открыть окошко вопроса и в том же сообщении сменить свой вид.
    AskQuestion,
    Chosen(Reply<PopupAnswer>),
    /// Открыть вопрос или меню; ответы попадают в `ObserverLogView::popup_answers`.
    AskPopup(Box<PopupRequest>),
    /// Сменить строки открытого меню.
    ReplaceMenuItems(Vec<Item>),
    /// Открыть второе окошко, не отменяя первое.
    AskOtherQuestion,
    /// Отменить вопрос первого окошка.
    CancelQuestion,
    /// Сообщить, что файл или директория переехали.
    Moved {
        old: PathBuf,
        new: PathBuf,
    },
    /// Открыть свою строку ввода.
    Line,
    /// Показать область, которая уходит вниз, когда меню закрывают.
    Drawer,
    /// То же с надписью, которая в область не помещается.
    LabeledDrawer(&'static str),
    /// Показать экран, который при появлении берёт фокус.
    Screen,
    /// Без конца посылать себе это же сообщение, а между ними - `Nothing`.
    SendForever,
    Nothing,
    /// Посылать это сообщение себе, пока `left` не станет нулём, затем закрыть текст.
    CloseAfter {
        left: usize,
        path: PathBuf,
    },
    /// Послать `SendForever`, когда закончится запись файла.
    SendForeverOnWritten,
    /// Оформить текст.
    Decorate(PathBuf, Box<TextDecorations>),
    /// Показать работы, за которыми следит сам компонент.
    ShowWorks(Vec<WorkView>),
    /// Начать запрос с подписью; имя - место запроса.
    StartWork(UiText, &'static str),
    /// Отменить работу на месте запроса с этим именем.
    CancelWork(&'static str),
    /// Спросить цвета кусков файла.
    AskFileColors(FileColorsRequest),
    FileColorsAnswered(Reply<FileLineColors>),
    /// Запустить свой процесс сервера.
    SubscribeToProcess,
    ProcessEvent,
    /// Спросить сервер, разрешив ответ из кэша; `cancel` - тут же отменить вопрос предыдущим шагом
    /// той же доставки.
    AskCached {
        cancel: bool,
    },
    CachedAnswered(Answer<ServerReply>),
    CancelCached,
    /// Показать на месте дерева список файлов: стрелки ходят по нему, Enter открывает файл, Esc
    /// закрывает список.
    ShowFileList(Vec<String>),
}

/// Место запроса, на котором стоит вопрос серверу.
const SERVER_SLOT: RequestSlot = RequestSlot::new("проба");
const POPUP_SLOT: RequestSlot = RequestSlot::new("окошко");

fn question_popup(title: &str) -> PopupRequest {
    PopupRequest::Question(PopupQuestion {
        title: title.into(),
        options: vec![QuestionOption::new("да")],
        cancel: Some(0),
        ..PopupQuestion::default()
    })
}

/// Тестовый компонент, который спрашивает другие компоненты и записывает, что они ответили.
#[derive(Default)]
pub struct ObserverProbe {
    log: TrackedMap<ObserverLogView>,
    watched_texts: TrackedMap<WatchedText>,
    tree: TrackedMap<Tree>,
    completion: TrackedMap<Completion>,
    input_line: TrackedMap<Line>,
    drawer: TrackedMap<Drawer>,
    screen: TrackedMap<Screen>,
    decorations: TrackedMap<ProbeDecorations>,
    works: TrackedMap<ProbeWorks>,
    file_list: TrackedMap<FileList>,
    question_on_edit: Option<QuestionKind>,
    asked_revisions: BTreeMap<PathBuf, u64>,
    file_to_write: Option<PathBuf>,
    sends_forever: bool,
    subscription: Option<Subscription>,
}

/// Слова ответа: текст подсказки или первой подсказки в коде; прочие ответы выводит `Debug`.
fn answer_text(answer: &ServerAnswer) -> String {
    match answer {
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

struct ProbeProcess;

impl SubscriptionSource for ProbeProcess {
    type Item = ServerEvent;

    fn open(self, system: &dyn System, feed: SubscriptionSender<ServerEvent>) {
        let start = ServerStart {
            root: PathBuf::new(),
            command: vec!["python".into()],
            options: None,
            background_works: &[],
        };
        system.start_server(start, feed);
    }
}

const CACHED_SLOT: RequestSlot = RequestSlot::new("помнит");

struct WatchedText;
struct Tree;
struct Completion {
    shortcuts: bool,
}

pub const LIST: AreaKey = AreaKey {
    component: ComponentId::ObserverProbe,
    area: AreaId::Menu,
};
struct Line;
struct Drawer(Option<&'static str>);
struct Screen;
struct ProbeDecorations(TextDecorations);
struct ProbeWorks(Vec<WorkView>);

/// Строки списка и список с выбранной строкой.
struct FileList(Vec<String>, List);

/// Область, похожая на дерево: берёт фокус по нажатию, но не при появлении.
pub const TREE: AreaKey = AreaKey {
    component: ComponentId::ObserverProbe,
    area: AreaId::Root,
};

/// Область, которая при открытом меню стоит поверх текста.
pub const DRAWER: AreaKey = AreaKey {
    component: ComponentId::ObserverProbe,
    area: AreaId::Editor,
};

/// Область, которая берёт фокус при появлении.
pub const SCREEN: AreaKey = AreaKey {
    component: ComponentId::ObserverProbe,
    area: AreaId::WindowBackground,
};

/// Своя строка ввода.
pub const LINE_AREA: AreaKey = AreaKey {
    component: ComponentId::ObserverProbe,
    area: AreaId::InputLine,
};

views_from_state! { ObserverProbe {
    log: ObserverLogView[id: ()] => { ObserverLog(id) }
    watched_texts: WatchedText[path: PathBuf] => { TextPresence(path) }
    tree: Tree[id: ()] => {
        Area(TREE),
        Place(PlaceId { area: TREE, parent: TREE }),
    }
    completion: Completion[id: ()] => {
        Area(LIST),
        Place(PlaceId { area: LIST, parent: LIST }),
    }
    input_line: Line[id: ()] => {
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
    works: ProbeWorks[id: ()] => { Works(ComponentId::ObserverProbe) }
    file_list: FileList[id: ()] => {
        PanelList(ComponentId::ObserverProbe),
        Area(AreaKey { component: ComponentId::ObserverProbe, area: AreaId::PanelList }),
    }
    decorations: ProbeDecorations[path: PathBuf] => { Decorations((ComponentId::ObserverProbe, path)) }
} }

impl ComputeView<ObserverLog> for ObserverLogView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ObserverLogView {
        self.clone()
    }
}

impl ComputeView<TextPresence> for WatchedText {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> bool {
        views.read::<Text>(path).is_some()
    }
}

impl ComputeView<Area> for Completion {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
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
            captures_shortcuts: self.shortcuts,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: true,
                click_through: true,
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
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> AreaView {
        AreaView {
            takes_focus: true,
            ..ComputeView::<Area>::compute_view(&Tree, &(), views)
        }
    }
}

impl ComputeView<Place> for Screen {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PlaceView {
        Rect::new(700.0, 200.0, 100.0, 100.0).into()
    }
}

impl ComputeView<PanelList> for FileList {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
            label: UiText::Recent,
            count: self.0.len(),
        }
    }
}

impl ComputeView<Area> for FileList {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> AreaView {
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
            ..ComputeView::<Area>::compute_view(&Tree, &(), views)
        }
    }
}

impl ObserverProbe {
    fn list_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        let Some(FileList(rows, list)) = self.file_list.get_mut(&(), cx) else {
            return;
        };
        match action {
            KeyAction::CommonCancel => _ = self.file_list.remove(&(), cx),
            KeyAction::ListAccept | KeyAction::ListOpenAside => {
                let (path, at) = (root.join(&rows[list.selected()]), None);
                let params = OpenParams {
                    show: true,
                    in_other_pane: action == KeyAction::ListOpenAside,
                    ..OpenParams::default()
                };
                cx.send(TextsMsg::Open { path, at, params });
            }
            _ => {
                let shape = Rows::PartialLast {
                    count: rows.len(),
                    page: 9.5,
                };
                if let Some(row) = list.step(action, shape, true, |_| false) {
                    list.select(row, shape, cx.now);
                }
            }
        }
    }
}

impl ComputeView<Works> for ProbeWorks {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Vec<WorkView> {
        self.0.clone()
    }
}

impl ComputeView<Decorations> for ProbeDecorations {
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
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        let y = match views.read::<Area>(&menu) {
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
    fn log_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut ObserverLogView> {
        if self.log.get(&()).is_none() {
            self.log.insert((), ObserverLogView::default(), cx);
        }

        self.log.get_mut(&(), cx)
    }
}

impl Component for ObserverProbe {
    const ID: ComponentId = ComponentId::ObserverProbe;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text];
    type Msg = ObserverProbeMsg;
    type Event = FileOpsEvent;

    fn handle(&mut self, msg: ObserverProbeMsg, cx: &mut Cx<Self>) {
        match msg {
            ObserverProbeMsg::AskOnEdit(kind) => self.question_on_edit = Some(kind),
            ObserverProbeMsg::AskServer(question) => {
                cx.ask::<Servers>(question, SERVER_SLOT, ObserverProbeMsg::Answered);
            }
            ObserverProbeMsg::AskRequirements(name, question) => {
                cx.ask::<Requirements>(
                    question,
                    RequestSlot::new(name),
                    ObserverProbeMsg::RequirementAnswered,
                );
            }
            ObserverProbeMsg::StoreSettings(settings) => {
                cx.ask::<Disk>(
                    DiskRequest::Settings(settings),
                    RequestSlot::new("settings"),
                    ObserverProbeMsg::Stored,
                );
            }
            ObserverProbeMsg::Stored(reply) => {
                if let Some(log) = self.log_mut(cx) {
                    log.write_answers.push(reply);
                }
            }
            ObserverProbeMsg::AskCanSwitchProject => cx.ask::<UnsavedChanges>(
                CanSwitchProject,
                RequestSlot::new("leave"),
                ObserverProbeMsg::CanSwitchProjectAnswered,
            ),
            ObserverProbeMsg::CanSwitchProjectAnswered(reply) => {
                if let Some(log) = self.log_mut(cx) {
                    log.project_switch_answers.push(reply);
                }
            }
            ObserverProbeMsg::RequirementAnswered(reply) => {
                if let Some(log) = self.log_mut(cx) {
                    log.requirement_answers.push(reply);
                }
            }
            ObserverProbeMsg::Answered(reply) => {
                let text = match &reply {
                    Reply::Answered(ServerResponse::Cached(it) | ServerResponse::Fresh(it)) => {
                        Some(answer_text(&it.answer))
                    }
                    _ => None,
                };
                if let Some(log) = self.log_mut(cx) {
                    log.answers.push(text);
                    log.responses.push(reply);
                }
            }
            ObserverProbeMsg::Write(path) => self.file_to_write = Some(path),
            ObserverProbeMsg::WriteNow => {
                let Some(path) = self.file_to_write.take() else {
                    return;
                };
                let query = Query::new(WorkQueue::Writes, move |_| {
                    std::fs::write(path, "след").expect("файл записан")
                });
                cx.query(query, |_| ObserverProbeMsg::FileWritten);
            }
            ObserverProbeMsg::FileWritten => {
                if let Some(log) = self.log_mut(cx) {
                    log.written_files += 1;
                }
            }
            ObserverProbeMsg::WatchTextPresence(path) => {
                _ = self.watched_texts.insert(path, WatchedText, cx)
            }
            ObserverProbeMsg::Tree => _ = self.tree.insert((), Tree, cx),
            ObserverProbeMsg::ShowCompletionList { shortcuts } => {
                _ = self.completion.insert((), Completion { shortcuts }, cx)
            }
            ObserverProbeMsg::Outdate(path) => {
                cx.invalidate_answers(WorkQueue::Highlight, Invalidation::File(path))
            }
            ObserverProbeMsg::RunMustFinishWork => {
                let query = Query::new(WorkQueue::Reads, |_| ()).must_finish();
                cx.query(query.in_slot(RequestSlot::new("хранит")), |_| {
                    ObserverProbeMsg::Nothing
                });
            }
            ObserverProbeMsg::Cancel => cx.cancel(SERVER_SLOT),
            ObserverProbeMsg::AskQuestion => {
                self.log_mut(cx);
                cx.ask::<Popup>(
                    question_popup("проба"),
                    POPUP_SLOT,
                    ObserverProbeMsg::Chosen,
                );
            }
            ObserverProbeMsg::AskOtherQuestion => {
                let slot = RequestSlot::new("другое окошко");
                cx.ask::<Popup>(
                    question_popup("другая проба"),
                    slot,
                    ObserverProbeMsg::Chosen,
                );
            }
            ObserverProbeMsg::Chosen(reply) => {
                if let Some(log) = self.log_mut(cx) {
                    log.popup_answers.push(reply);
                }
            }
            ObserverProbeMsg::AskPopup(request) => {
                cx.ask::<Popup>(*request, POPUP_SLOT, ObserverProbeMsg::Chosen)
            }
            ObserverProbeMsg::ReplaceMenuItems(items) => {
                let owner = ComponentId::ObserverProbe;
                cx.send(PopupMsg::ReplaceItems { owner, items });
            }
            ObserverProbeMsg::CancelQuestion => cx.cancel(POPUP_SLOT),
            ObserverProbeMsg::Moved { old, new } => cx.emit(FileOpsEvent::Moved { old, new }),
            ObserverProbeMsg::Drawer => _ = self.drawer.insert((), Drawer(None), cx),
            ObserverProbeMsg::LabeledDrawer(text) => {
                _ = self.drawer.insert((), Drawer(Some(text)), cx)
            }
            ObserverProbeMsg::Line => _ = self.input_line.insert((), Line, cx),
            ObserverProbeMsg::Screen => _ = self.screen.insert((), Screen, cx),
            ObserverProbeMsg::Decorate(path, decorations) => {
                _ = self
                    .decorations
                    .insert(path, ProbeDecorations(*decorations), cx)
            }
            ObserverProbeMsg::ShowWorks(works) => {
                _ = self.works.insert((), ProbeWorks(works), cx);
            }
            ObserverProbeMsg::StartWork(label, slot) => {
                let query = Query::new(WorkQueue::Reads, |_| ()).shown(label, WorkRank::Requested);
                cx.query(query.in_slot(RequestSlot::new(slot)), |_| {
                    ObserverProbeMsg::Nothing
                });
            }
            ObserverProbeMsg::CancelWork(slot) => cx.cancel(RequestSlot::new(slot)),
            ObserverProbeMsg::AskFileColors(question) => {
                let slot = RequestSlot::for_file("куски", &question.path);
                cx.ask::<Highlighting>(question, slot, ObserverProbeMsg::FileColorsAnswered);
            }
            ObserverProbeMsg::FileColorsAnswered(reply) => {
                if let Some(log) = self.log_mut(cx) {
                    log.tints.push(reply);
                }
            }
            ObserverProbeMsg::SendForever => {
                cx.send(ObserverProbeMsg::Nothing);
                cx.send(ObserverProbeMsg::Nothing);
                cx.send(ObserverProbeMsg::SendForever);
            }
            ObserverProbeMsg::Nothing => {}
            ObserverProbeMsg::CloseAfter { left: 0, path } => {
                cx.send(TextsMsg::CloseDiscarding { paths: vec![path] })
            }
            ObserverProbeMsg::CloseAfter { left, path } => cx.send(ObserverProbeMsg::CloseAfter {
                left: left - 1,
                path,
            }),
            ObserverProbeMsg::SendForeverOnWritten => self.sends_forever = true,
            ObserverProbeMsg::SubscribeToProcess => {
                self.subscription =
                    Some(cx.subscribe(ProbeProcess, |_| ObserverProbeMsg::ProcessEvent))
            }
            ObserverProbeMsg::ProcessEvent => {}
            ObserverProbeMsg::AskCached { cancel } => {
                let Some(subscription) = &self.subscription else {
                    return;
                };
                let id = subscription.id();
                let query = Query::to_process(subscription, move |system, answer| {
                    let to_reply = |_| ServerReply(Ok(Arc::new(ServerAnswer::Hover(None))));
                    system.ask_server(id, "нет", serde_json::Value::Null, answer.map(to_reply));
                })
                .cached_for(DependsOn::Project, "вопрос".into());
                if cancel {
                    cx.send(ObserverProbeMsg::CancelCached);
                }
                cx.query(query.in_slot(CACHED_SLOT), ObserverProbeMsg::CachedAnswered);
            }
            ObserverProbeMsg::CachedAnswered(_) => {
                if let Some(log) = self.log_mut(cx) {
                    log.cached_answers += 1;
                }
            }
            ObserverProbeMsg::CancelCached => cx.cancel(CACHED_SLOT),
            ObserverProbeMsg::ShowFileList(rows) => {
                _ = self
                    .file_list
                    .insert((), FileList(rows, List::default()), cx)
            }
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Highlighting(HighlightingEvent::Failed(error)) => {
                if let Some(log) = self.log_mut(cx) {
                    log.failures.push(error.clone());
                }
            }
            Event::Texts(TextsEvent::CommandDone {
                command_kind: command,
                ..
            }) => {
                if let Some(log) = self.log_mut(cx) {
                    log.commands.push(command.clone());
                }
            }
            Event::Exec(ExecEvent::UserInput(_)) => {
                let action_count = cx.read::<ActionCount>(&()).copied();
                if let Some(log) = self.log_mut(cx) {
                    log.action_counts.push(action_count);
                }
            }
            Event::Status(StatusEvent::ActionChosen { origin, action })
                if origin.component == ComponentId::ObserverProbe =>
            {
                if let Some(log) = self.log_mut(cx) {
                    log.chosen_actions.push((origin.deed, *action));
                }
            }
            Event::Exec(ExecEvent::ActionRefused(reason)) => {
                if let Some(log) = self.log_mut(cx) {
                    log.refused.push(*reason);
                }
            }
            Event::Disk(DiskEvent::Written { .. }) if self.file_to_write.is_some() => {
                cx.send(ObserverProbeMsg::WriteNow);
            }
            Event::Disk(DiskEvent::Written { .. }) if std::mem::take(&mut self.sends_forever) => {
                cx.send(ObserverProbeMsg::SendForever);
            }
            Event::Disk(DiskEvent::Changed { .. }) => {
                if let Some(log) = self.log_mut(cx) {
                    log.changes += 1;
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        let (ViewId::Text(path), Some(kind)) = (view_id, self.question_on_edit.clone()) else {
            return;
        };
        let Some(revision) = cx.read::<Text>(path).map(|text| text.revision()) else {
            return;
        };
        if self.asked_revisions.insert(path.clone(), revision) != Some(revision) {
            let path = path.clone();
            let question = ServerQuestion {
                path,
                revision,
                kind,
            };
            cx.ask::<Servers>(question, SERVER_SLOT, ObserverProbeMsg::Answered);
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        // Нажатие в область дерева начинает перетаскивание.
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
        if let (AreaId::PanelList, Input::Action(action, _)) = (area, &input) {
            self.list_action(*action, cx);
        }
        if let (AreaId::InputLine, Input::Close | Input::Action(KeyAction::CommonCancel, _)) =
            (area, input)
        {
            self.input_line.remove(&(), cx);
        }
    }

    /// Левая и правая половины области - разные места под указателем.
    fn hit_test(&self, _: &AreaId, at: Point, _: Instant, _: &ViewReader) -> Option<HitInfo> {
        Some(HitInfo {
            menu_action: Some(Action::Menu),
            spot: HitSpot::Row(usize::from(at.x >= 750.0)),
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let label = self.drawer.get(&()).and_then(|drawer| drawer.0);
        if let Some(text) = label.filter(|_| *area == DRAWER.area) {
            let place = rect.area();
            let frame = pepe_ui::draw::Rect {
                height: 20,
                ..place.into()
            };
            let label = (views.fonts()).label(Face::Body, text, frame, Fit::CutEnd, style.scale);
            out.text(&label, style.theme.text);
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = ObserverProbe::default();
    }
}
