//! Сеанс: смена проекта с вопросом `UnsavedChanges`, запись окна и сеанса по сроку после действий, при
//! смене проекта и на выходе, недавние проекты, места закрытых файлов, вопрос об аварийной копии
//! после сбоя и забывание аварийной копии после записи.

mod choose;
pub mod msg;
mod storage;
pub mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use choose::recent;
use msg::{SavedSession, SessionMsg};
use pepe_core::FileEncoding;
use pepe_lib::{
    editor::list::next_selected,
    infra::{dirs::shorten_home, util::path_after_move},
    platform::os_str,
    session::{
        file_view_states::{
            FileViewState, encodings, entry, file_view_state_entry, file_view_states, wraps,
        },
        projects::{parse, promote, session_name, without},
    },
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{POPUP_ROWS, Painter, WelcomeLayout, WelcomeSpot},
    },
    text::{Phrase, UiText, t},
};
use storage::AfterSave;
use view::{ClosedFileState, RecentProjects, RecentProjectsView, WELCOME};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed, Reply,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{
            Action, Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction,
            TooltipContent, TooltipText,
        },
        view::{
            Area, AreaId, AreaKind, AreaView, KeyHandling, OpenCause, Place, PlaceId, PlaceView,
            Point, Project, Rect, Window, WindowView, WorkIndicator, WorkIndicators,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    file_ops::msg::FileOpsEvent,
    files::{msg::FilesMsg, view::ExpandedFolders},
    layout::{
        msg::LayoutMsg,
        view::{Favicon, Split, project_menu_point},
    },
    panes::view::{PaneRects, ShownFiles, Tabs, active_text_area},
    popup::{
        Popup,
        msg::{
            Anchor, DialogWidth, Item, ItemIcon, MenuRequest, PopupAnswer, PopupMsg, PopupQuestion,
            PopupRequest, QuestionOption,
        },
    },
    status::msg::StatusMsg,
    system::{RescuedFile, store::WINDOW},
    texts::{
        self,
        msg::{TextsEvent, TextsMsg},
        view::{Text, TextViewState},
    },
    unsaved_changes::{UnsavedChanges, msg::CanSwitchProject},
};

/// Запись окна и сеанса - не раньше этого после прошлой, если были действия.
const SAVE_INTERVAL: Duration = Duration::from_secs(2);
/// Сколько закрытых файлов проекта помнят своё место.
const MAX_REMEMBERED_FILES: usize = 500;

const LEAVE: RequestSlot = RequestSlot::new("leave");
/// Места работ; их слова в итогах записей - `scenarios::replay::SESSION`.
const CHOOSE: RequestSlot = RequestSlot::new("choose");
const READ: RequestSlot = RequestSlot::new("read");
const RECENT_LIST: RequestSlot = RequestSlot::new("recent");
const SAVE_RECENT: RequestSlot = RequestSlot::new("recent-kept");
const SAVE_SESSION: RequestSlot = RequestSlot::new("kept");
const FORGET_RESCUED: RequestSlot = RequestSlot::new("forget");
const LAUNCH: RequestSlot = RequestSlot::new("launch-window");
const RESCUE_QUESTION: RequestSlot = RequestSlot::new("asked");
const PROJECT_MENU: RequestSlot = RequestSlot::new("projects");
const RECENT_MENU: RequestSlot = RequestSlot::new("recalled");
const RESCUE: RequestSlot = RequestSlot::new("rescue");
const KEEP_DEADLINE: &str = "запись сеанса";

/// Кнопки окошка об аварийной копии.
const DISCARD: usize = 0;
const RESTORE: usize = 1;

/// Файл списка недавних в каталоге состояния.
const RECENT: &str = "recent";

pub struct Session {
    /// Проект, о котором сеанс: его места и его файл сеанса; `None` - корня ещё не видели.
    root: Option<PathBuf>,
    /// Файл сеанса проекта прочитан, восстановленное отправлено компонентам: нынешний можно писать поверх.
    read: bool,
    /// Восстановленное отправлено компонентам, `SessionMsg::Restored` ещё не пришло: паника до
    /// него отбросила отправленное.
    is_restoring: bool,
    /// Записанное последним: файлы каталога состояния и их текст.
    written: Vec<(PathBuf, Vec<u8>)>,
    /// Запись окна и сеанса начата, `SessionMsg::SaveQueued` ещё не пришло: паника до него отбросила
    /// запись.
    is_saving: bool,
    /// Время прошлой записи; `None` - действий ещё не было.
    last_save: Option<Instant>,
    /// С прошлой записи окно или сеанс могли измениться.
    is_dirty: bool,
    /// Окно, каким его видели в прошлый раз.
    window: Option<WindowView>,
    /// Недавние проекты и выбранная строка стартового экрана.
    recent_projects: TrackedMap<RecentProjectsState>,
    /// Стартовый экран открыт.
    welcome: TrackedMap<Welcome>,
    /// Пути недавних по порядку строк открытого меню проекта.
    menu: Option<Vec<PathBuf>>,
    /// Места закрытых файлов проекта.
    places: TrackedMap<RememberedFileState>,
    /// Счёт мест: давнее - меньше.
    age_counter: u64,
    /// Найденное после сбоя, о котором спрашивает окошко.
    pending_rescued: Vec<RescuedFile>,
    /// Восстановленная в этом окне аварийная копия: файл и его текст из копии. Запись файла
    /// забывает аварийную копию, равную записанному, а в окне, которое её восстановило, - и
    /// восстановленное.
    restored: HashMap<PathBuf, String>,
    /// Окно просмотра ветки: сеанс проекта не читается и не пишется.
    review: bool,
}

/// Недавние проекты: каталог и его подпись; выбранная строка стартового экрана.
#[derive(Default)]
struct RecentProjectsState {
    recent: Vec<(PathBuf, String)>,
    selected: usize,
}

/// Стартовый экран.
struct Welcome;

/// Место закрытого файла и когда его запомнили.
struct RememberedFileState {
    view_state: FileViewState,
    age: u64,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            root: None,
            read: false,
            is_restoring: false,
            written: Vec::new(),
            is_saving: false,
            last_save: None,
            is_dirty: false,
            window: None,
            recent_projects: TrackedMap::with_initial([((), RecentProjectsState::default())]),
            welcome: TrackedMap::default(),
            menu: None,
            places: TrackedMap::default(),
            age_counter: 0,
            pending_rescued: Vec::new(),
            restored: HashMap::new(),
            review: false,
        }
    }
}

views_from_state! { Session {
    places: RememberedFileState[path: PathBuf] => { ClosedFileState(path) }
    recent_projects: RecentProjectsState[id: ()] => { RecentProjects(id) }
    welcome: Welcome[id: ()] => {
        Area(WELCOME),
        Place(PlaceId { area: WELCOME, parent: WELCOME }),
    }
} }

impl ComputeView<RecentProjects> for RecentProjectsState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> RecentProjectsView {
        RecentProjectsView {
            projects: self.recent.clone(),
            selected: self.selected,
        }
    }
}

/// Действия стартового экрана.
const WELCOME_ACTS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::RecentForget,
    KeyAction::CommonCancel,
];

impl ComputeView<Area> for Welcome {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Welcome,
                accepts_text: false,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: WELCOME_ACTS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for Welcome {
    /// На месте текста активной панели.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<PaneRects>(&());
        views.read::<ShownFiles>(&());

        Rect::from(active_text_area(&views.views())).into()
    }
}

impl ComputeView<ClosedFileState> for RememberedFileState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> FileViewState {
        self.view_state.clone()
    }
}

impl Component for Session {
    const ID: ComponentId = ComponentId::Session;
    const WATCHES: &'static [ViewTypeId] =
        &[ViewTypeId::Project, ViewTypeId::Window, ViewTypeId::Text];
    type Msg = SessionMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SessionMsg, cx: &mut Cx<Self>) {
        match msg {
            SessionMsg::Exit => self.save(AfterSave::Exit, cx),
            SessionMsg::Open(root) => self.open(root, cx),
            SessionMsg::SwitchAnswered { root, reply } => {
                // Неответ - не согласие: проект не меняется.
                if let Reply::Answered(true) = reply {
                    self.save(AfterSave::OpenProject(root), cx);
                }
            }
            SessionMsg::Read { root, answer } => self.read(root, answer, cx),
            SessionMsg::Restored(root) => {
                if self.is_restoring && self.project() == Some(&root) {
                    (self.read, self.is_restoring) = (true, false);
                }
            }
            SessionMsg::Recent(answer) => {
                if let Answer::Fresh(recent) | Answer::Cached(recent) = answer
                    && let Some(start) = self.recent_projects.get_mut(&(), cx)
                {
                    start.recent = recent;
                }
            }
            SessionMsg::Choose => self.choose(cx),
            SessionMsg::FolderChosen(answer) => {
                let (Answer::Fresh(Some(root)) | Answer::Cached(Some(root))) = answer else {
                    return;
                };
                match self.project() {
                    // В открытом проекте папка открывается в новом окне.
                    Some(_) => {
                        let launch = Query::new(WorkQueue::Programs, move |system| {
                            system.open_window(&root, None, None)
                        });
                        cx.query(launch.in_slot(LAUNCH), SessionMsg::LaunchFinished);
                    }
                    None => self.open(root, cx),
                }
            }
            SessionMsg::LaunchFinished(answer) => {
                if let Answer::Fresh(Err(error)) = answer {
                    cx.send(StatusMsg::Fail(error));
                }
            }
            SessionMsg::Menu { origin: cause, at } => self.project_menu(cause, at, cx),
            SessionMsg::ProjectMenuAnswered(reply) => self.project_menu_answered(reply, cx),
            SessionMsg::RecentMenuAnswered { root, reply } => match reply {
                Reply::Answered(PopupAnswer::Item { .. }) => self.forget_recent(&root, cx),
                // Меню недавнего - о нём одном: убранный проект его закрывает.
                Reply::Answered(PopupAnswer::RemoveItem(_)) => {
                    self.forget_recent(&root, cx);
                    cx.cancel(RECENT_MENU);
                }
                _ => {}
            },
            SessionMsg::Rescued { root, answer } => self.rescued_found(root, answer, cx),
            SessionMsg::RescueAnswered(reply) => self.restore(reply, cx),
            SessionMsg::StateWritten => {}
            SessionMsg::SaveQueued => self.is_saving = false,
            SessionMsg::Review => {
                self.review = true;
                cx.cancel(READ);
            }
        }
    }

    /// Действие - запись не раньше `SAVE_INTERVAL`; место закрытого текста помнится; записанный без
    /// правок текст больше не держит ни аварийной копии, равной записанному, ни восстановленного
    /// из неё; файл переехал - его место тоже.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => self.mark_dirty(cx.now),
            Event::Texts(TextsEvent::Closed {
                path,
                view_state,
                root,
            }) => {
                if self.root.as_ref() == Some(root) {
                    self.remember(path, view_state.clone(), cx);
                }
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: None,
            }) => {
                let clean = cx.read::<Text>(path).filter(|text| !text.dirty);
                if let Some(text) = clean {
                    let restored = self.restored.remove(path);
                    let texts = std::iter::once(text.snapshot.text()).chain(restored);
                    let files = texts.map(|text| RescuedFile {
                        path: path.clone(),
                        text,
                    });
                    self.forget_rescued(files.collect(), cx);
                }
            }
            Event::FileOps(FileOpsEvent::Moved { old, new }) => {
                let paths: Vec<(PathBuf, PathBuf)> = (self.places.iter())
                    .filter_map(|(path, _)| Some((path.clone(), path_after_move(path, old, new)?)))
                    .collect();
                for (path, to) in paths {
                    self.places.rename(&path, to, cx);
                }
            }
            _ => {}
        }
    }

    /// Проект другой - его сеанс; окно другого размера - запись по сроку.
    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Project(()) => {
                self.opened(cx);
                self.welcome(cx);
            }
            ViewId::Text(_) => self.welcome(cx),
            ViewId::Window(()) => {
                let window = cx.read::<Window>(&()).copied();
                let size = |window: &WindowView| (window.width, window.height, window.maximized);
                let was = std::mem::replace(&mut self.window, window);
                if was.is_some() && was.as_ref().map(size) != window.as_ref().map(size) {
                    self.mark_dirty(cx.now);
                }
            }
            _ => {}
        }
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.save(AfterSave::Nothing, cx);
    }

    /// Стартовый экран: клавиши, нажатие строки, крестик, правая кнопка.
    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(KeyAction::ListAccept, HitSpot::Row(index)) => self.accept(index + 1, cx),
            Input::Action(KeyAction::RecentForget, HitSpot::RemoveRow(index)) => {
                if let Some((root, _)) = self.recent().get(index).cloned() {
                    self.forget_recent(&root, cx);
                }
            }
            Input::Action(act, _) => self.welcome_key(act, cx),
            Input::Pointer {
                at,
                button: Button::Right,
                spot: HitSpot::Row(index),
                ..
            } => self.recent_project_menu(index, at, cx),
            _ => {}
        }
    }

    fn hit_test(&self, _: &AreaId, at: Point, _: Instant, views: &ViewReader) -> Option<HitInfo> {
        let (_, place) = views.place(&WELCOME)?;
        let rect = place.rect;
        let mut out = DrawList::default();
        let (style, fonts) = (views.style(), views.fonts());
        let painter = Painter {
            out: &mut out,
            style,
            fonts,
        };
        let welcome = WelcomeLayout::new(&painter, rect.area(), self.recent().len());
        let hand = |act: KeyAction, spot| HitInfo {
            action: Some(Action::Key(act)),
            spot,
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };

        Some(
            match welcome.under(&painter, (at.x - rect.x, at.y - rect.y)) {
                Some(WelcomeSpot::Open) => hand(
                    KeyAction::ProjectOpen,
                    HitSpot::EmptyEditorButton(KeyAction::ProjectOpen),
                ),
                Some(WelcomeSpot::Recent(index)) => HitInfo {
                    menu_action: Some(Action::Menu),
                    ..hand(KeyAction::ListAccept, HitSpot::Row(index))
                },
                Some(WelcomeSpot::Forget(index)) => HitInfo {
                    tooltip: Some(TooltipContent {
                        text: TooltipText::Button {
                            name: t(UiText::ForgetRecent),
                            action: Some(KeyAction::RecentForget),
                        },
                        anchor: rect,
                    }),
                    ..hand(KeyAction::RecentForget, HitSpot::RemoveRow(index))
                },
                None => HitInfo::default(),
            },
        )
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        _: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        let area = rect.area();
        let welcome = WelcomeLayout::new(painter, area, self.recent().len());
        let hovered = Self::welcome_spot(views.hovered_spot(&WELCOME));
        let logo = views.read::<Favicon>(&()).map(|icon| &*icon.0);
        let recent = (self.recent(), self.selected());
        painter.part(area, |painter| {
            welcome.paint(painter, recent, hovered, logo)
        });
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        self.due().map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: KEEP_DEADLINE,
        })
    }

    /// Вопрос об аварийной копии отменён исполнителем; остальное остаётся. Сеанс, ещё не
    /// восстановленный, читается снова: чтение отменено вместе с запросами, отправленное до
    /// `SessionMsg::Restored` - отброшено паникой, а записанный поверх пустой сеанс затёр бы его
    /// вкладки. Запись без `SessionMsg::SaveQueued` не ушла: записанным не считается ничего, срок - снова.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Session {
            root: self.root.take(),
            read: self.read,
            written: match self.is_saving {
                true => Vec::new(),
                false => std::mem::take(&mut self.written),
            },
            last_save: self.last_save,
            is_dirty: self.is_dirty || self.is_saving,
            window: self.window,
            recent_projects: std::mem::take(&mut self.recent_projects),
            welcome: std::mem::take(&mut self.welcome),
            places: std::mem::take(&mut self.places),
            age_counter: self.age_counter,
            restored: std::mem::take(&mut self.restored),
            review: self.review,
            ..Session::default()
        };
        if let Some(root) = self.project().filter(|_| !self.read).cloned() {
            self.read_session(root, cx);
        }
    }
}
