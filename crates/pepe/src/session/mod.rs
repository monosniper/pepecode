//! Сеанс: какие вкладки, каталоги и размеры окна восстановить при следующем запуске. Записывает их
//! после действий пользователя, при смене проекта и на выходе. Хранит недавние проекты и места
//! закрытых файлов, показывает стартовый экран, пишет аварийные копии правленых текстов и спрашивает
//! о них после сбоя.

mod choose;
pub mod msg;
mod reviews;
mod storage;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Instant,
};

use choose::recent;
use msg::{OpenedReview, SavedSession, SessionMsg};
use pepe_core::FileEncoding;
use pepe_lib::{
    editor::list::next_selected,
    files::untitled::is_untitled,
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
use view::{
    COPY_DELAY, COPY_RETRY_DELAY, ClosedFileState, MAX_COPY_DELAY, MAX_REMEMBERED_FILES,
    RecentProjects, RecentProjectsView, SAVE_INTERVAL, SavedReview, SavedReviewView, WELCOME,
};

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
            Point, Project, Rect, RunningVersion, Window, WindowView,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    file_ops::msg::FileOpsEvent,
    files::{msg::FilesMsg, view::ExpandedFolders},
    layout::{
        msg::LayoutMsg,
        view::{Favicon, FilesPanelWidth, project_menu_point},
    },
    panes::{
        msg::TabOrder,
        view::{PaneRects, PaneTabs, ShownFiles, Tabs, active_text_area},
    },
    popup::{
        Popup,
        msg::{
            Anchor, DialogWidth, Item, ItemIcon, MenuRequest, PopupAnswer, PopupMsg, PopupQuestion,
            PopupRequest, QuestionOption,
        },
    },
    status::msg::StatusMsg,
    system::{RescuedFile, RescuedFiles, store::WINDOW},
    texts::{
        self,
        msg::{RescuedText, TextsEvent, TextsMsg},
        view::{Text, TextViewState},
    },
    unsaved_changes::{UnsavedChanges, msg::CanSwitchProject},
    widget::to_window_rect,
};

const SWITCH_PROJECT: RequestSlot = RequestSlot::new("leave");
/// Имена запросов. Как запись называется в итогах сценариев, задаёт `scenarios::replay::SESSION`.
const CHOOSE_FOLDER: RequestSlot = RequestSlot::new("choose");
const READ_SESSION: RequestSlot = RequestSlot::new("read");
const RECENT_LIST: RequestSlot = RequestSlot::new("recent");
const LEFT_REVIEW: RequestSlot = RequestSlot::new("left review");
const SAVE_RECENT: RequestSlot = RequestSlot::new("recent-kept");
const SAVE_SESSION: RequestSlot = RequestSlot::new("kept");
const FORGET_RESCUED: RequestSlot = RequestSlot::new("forget");
const RESCUE_QUESTION: RequestSlot = RequestSlot::new("asked");
const PROJECT_MENU: RequestSlot = RequestSlot::new("projects");
const RECENT_MENU: RequestSlot = RequestSlot::new("recalled");
const RESCUE: RequestSlot = RequestSlot::new("rescue");
const COPY_TEXT: &str = "copy";
const SAVE_DEADLINE: &str = "запись сеанса";
const COPY_DEADLINE: &str = "аварийная копия";

/// Кнопки вопроса об аварийной копии.
const DISCARD: usize = 0;
const RESTORE: usize = 1;

/// Файл списка недавних проектов в каталоге состояния.
const RECENT_FILE: &str = "recent";

pub struct Session {
    /// Проект, к которому относится сеанс; `None` - его корень ещё не известен.
    root: Option<PathBuf>,
    /// Файл сеанса прочитан, и восстановленное отправлено компонентам: теперь его можно
    /// перезаписывать.
    is_read: bool,
    /// Восстановленное отправлено компонентам, но `SessionMsg::Restored` ещё не пришло. Паника в
    /// этот момент отбросила бы отправленное.
    is_restoring: bool,
    /// Что записано последним: файлы каталога состояния и их содержимое.
    saved_files: Vec<(PathBuf, Vec<u8>)>,
    /// Запись окна и сеанса начата, но `SessionMsg::SaveQueued` ещё не пришло. Паника в этот момент
    /// отбросила бы запись.
    is_saving: bool,
    /// Время прошлой записи, а до неё - первого действия; `None` - действий ещё не было.
    last_save: Option<Instant>,
    /// После прошлой записи окно или сеанс могли измениться.
    is_dirty: bool,
    /// Каким окно было в прошлый раз.
    window: Option<WindowView>,
    recent_projects: TrackedMap<RecentProjectsState>,
    /// Есть, пока открыт стартовый экран.
    welcome: TrackedMap<Welcome>,
    /// Каталоги недавних проектов по порядку строк открытого меню проекта.
    menu_projects: Option<Vec<PathBuf>>,
    /// Места закрытых файлов проекта.
    file_states: TrackedMap<RememberedFileState>,
    /// Счётчик возраста мест: чем меньше число, тем раньше место запомнили. У мест прошлого сеанса
    /// числа бывают отрицательными.
    age_counter: i64,
    /// Файлы аварийной копии, о которых сейчас спрашивает окошко.
    pending_rescued: Vec<RescuedFile>,
    /// Копии безымянных текстов: они вернутся на свои места, когда встанут вкладки сеанса.
    untitled_copies: Vec<RescuedFile>,
    /// Вкладок прошлого сеанса ждать не нужно: они уже стоят, или их не будет.
    is_layout_settled: bool,
    /// Копии, восстановленные в этом окне, по исходным файлам: они удаляются, когда файл записан
    /// или закрыт или у окна появилась своя копия его текста.
    restored_copies: BTreeMap<PathBuf, PathBuf>,
    /// Копии, чей текст отправлен во вкладку, но ещё не стоит в ней. Если он туда не попадёт, копия
    /// останется до следующего запуска.
    restoring_copies: BTreeMap<PathBuf, PathBuf>,
    /// Вкладки прошлого сеанса, чьи файлы были недоступны, с номерами панелей: они остаются в сеансе,
    /// пока файл не откроют.
    unavailable_tabs: Vec<(usize, PathBuf)>,
    edited_texts: BTreeMap<PathBuf, EditedText>,
    /// Когда писать аварийные копии: правки к этому времени затихли.
    copy_at: Option<Instant>,
    /// Крайний срок копии: он отсчитан от первой правки, которой в ней нет.
    copy_by: Option<Instant>,
    /// О том, что копии не пишутся, уже сказано; скажут снова, когда удадутся записи всех, чьи не
    /// удались.
    is_copy_failure_reported: bool,
    /// Открытый запрос на слияние: сеанс относится к нему, а не к каталогу.
    review: Option<OpenedReview>,
    /// Запрос, который откроется, когда ответят о правках прежнего проекта.
    pending_review: Option<OpenedReview>,
    /// Копия просмотра переключается: сеанс запроса уже записан, а файлы на диске меняются.
    is_review_left: bool,
    /// Запрос, с которым окно закрыли в прошлый раз, ещё открывается: пока он не открыт, запись о нём
    /// остаётся.
    is_review_awaited: bool,
    /// Каким открытый запрос оставили в прошлый раз.
    saved_review: TrackedMap<SavedReviewView>,
}

/// Текст с несохранёнными правками.
struct EditedText {
    revision: u64,
    /// Аварийная копия этой ревизии записана или стоит в очереди.
    is_copied: bool,
    /// Последняя запись его копии не удалась.
    is_copy_failed: bool,
}

/// Недавние проекты (каталог и подпись) и выбранная строка стартового экрана.
#[derive(Default)]
struct RecentProjectsState {
    recent: Vec<(PathBuf, String)>,
    selected: usize,
}

/// Стартовый экран; его строки хранит `RecentProjectsState`.
struct Welcome;

/// Место закрытого файла; чем меньше `age`, тем раньше его запомнили.
struct RememberedFileState {
    view_state: FileViewState,
    age: i64,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            root: None,
            is_read: false,
            is_restoring: false,
            saved_files: Vec::new(),
            is_saving: false,
            last_save: None,
            is_dirty: false,
            window: None,
            recent_projects: TrackedMap::with_initial([((), RecentProjectsState::default())]),
            welcome: TrackedMap::default(),
            menu_projects: None,
            file_states: TrackedMap::default(),
            age_counter: 0,
            pending_rescued: Vec::new(),
            untitled_copies: Vec::new(),
            is_layout_settled: false,
            restored_copies: BTreeMap::new(),
            restoring_copies: BTreeMap::new(),
            unavailable_tabs: Vec::new(),
            edited_texts: BTreeMap::new(),
            copy_at: None,
            copy_by: None,
            is_copy_failure_reported: false,
            review: None,
            pending_review: None,
            is_review_left: false,
            is_review_awaited: false,
            saved_review: TrackedMap::default(),
        }
    }
}

views_from_state! { Session {
    file_states: RememberedFileState[path: PathBuf] => { ClosedFileState(path) }
    recent_projects: RecentProjectsState[id: ()] => { RecentProjects(id) }
    saved_review: SavedReviewView[id: ()] => { SavedReview(id) }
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

impl ComputeView<SavedReview> for SavedReviewView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> SavedReviewView {
        self.clone()
    }
}

const WELCOME_ACTIONS: &[KeyAction] = &[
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
            actions: WELCOME_ACTIONS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for Welcome {
    /// Занимает место текста активной панели.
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

/// Вопрос об аварийных копиях для сценариев: вид окошка сверяется с настоящим.
#[cfg(test)]
pub(crate) fn rescue_question(names: &[String]) -> PopupQuestion {
    storage::rescue_question(names)
}

impl Component for Session {
    const ID: ComponentId = ComponentId::Session;
    const WATCHES: &'static [ViewTypeId] =
        &[ViewTypeId::Project, ViewTypeId::Window, ViewTypeId::Text];
    type Msg = SessionMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SessionMsg, cx: &mut Cx<Self>) {
        match msg {
            SessionMsg::Exit(after_exit) => self.save(AfterSave::Exit(after_exit), cx),
            SessionMsg::Open(root) => self.open(root, cx),
            SessionMsg::SwitchAnswered { root, reply } => {
                // Без ответа проект не меняется.
                match reply {
                    Reply::Answered(true) => self.save(AfterSave::OpenProject(root), cx),
                    _ => self.is_review_awaited = false,
                }
            }
            SessionMsg::Read { root, answer } => self.restore_session(root, answer, cx),
            SessionMsg::Restored { root, review } => {
                if self.is_restoring && self.project() == Some(&root) {
                    (self.is_read, self.is_restoring) = (true, false);
                    self.publish_review(*review, cx);
                    self.settle_layout(cx);
                }
            }
            SessionMsg::Recent(answer) => {
                if let Answer::Fresh(recent) | Answer::Cached(recent) = answer
                    && let Some(recent_projects) = self.recent_projects.get_mut(&(), cx)
                {
                    recent_projects.recent = recent;
                }
            }
            SessionMsg::Choose => self.choose_folder(cx),
            SessionMsg::FolderChosen(answer) => {
                let root = match answer {
                    Answer::Fresh(Ok(Some(root))) | Answer::Cached(Ok(Some(root))) => root,
                    Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                        let message = error.of(UiText::NoFileDialog).into();

                        return cx.send(StatusMsg::Fail(message));
                    }
                    _ => return,
                };
                match self.project() {
                    // В открытом проекте директория открывается в новом окне.
                    Some(_) => {
                        // О падении одного окна сообщают, даже если уже открыто следующее.
                        let slot = RequestSlot::for_file("launch-window", &root);
                        let query =
                            Query::new(WorkQueue::Windows, move |system| system.open_window(&root));
                        cx.query(query.in_slot(slot), SessionMsg::LaunchFinished);
                    }
                    None => self.open(root, cx),
                }
            }
            SessionMsg::LaunchFinished(answer) => {
                if let Answer::Fresh(Err(error)) = answer {
                    cx.send(StatusMsg::Fail(error.into()));
                }
            }
            SessionMsg::Menu { origin: cause, at } => self.project_menu(cause, at, cx),
            SessionMsg::ProjectMenuAnswered(reply) => self.project_menu_answered(reply, cx),
            SessionMsg::RecentMenuAnswered { root, reply } => match reply {
                Reply::Answered(PopupAnswer::Item { .. }) => self.forget_recent(&root, cx),
                // Меню относится к одному недавнему проекту: когда его убрали, оно закрывается.
                Reply::Answered(PopupAnswer::RemoveItem(_)) => {
                    self.forget_recent(&root, cx);
                    cx.cancel(RECENT_MENU);
                }
                _ => {}
            },
            SessionMsg::Rescued { root, answer } => self.rescued_files_found(root, answer, cx),
            SessionMsg::RescueAnswered(reply) => self.rescue_answered(reply, cx),
            SessionMsg::StateWritten => {}
            SessionMsg::RecentForgotten(is_saved) => {
                if !is_saved {
                    cx.send(StatusMsg::Fail(t(UiText::RecentNotSaved).into()));
                }
            }
            SessionMsg::SessionWritten(answer) => {
                // Незаписанный сеанс пишется при следующем сохранении, даже если не менялся.
                if !matches!(answer, Answer::Cached(true) | Answer::Fresh(true)) {
                    self.saved_files.clear();
                }
            }
            SessionMsg::CopyWritten {
                path,
                revision,
                answer,
            } => self.copy_written(&path, revision, answer, cx),
            SessionMsg::SaveQueued => self.is_saving = false,
            SessionMsg::OpenReview(review) => {
                let root = review.root.clone();
                self.pending_review = Some(review);
                self.open(root, cx);
            }
            SessionMsg::LeaveReview => {
                if !self.is_review_left {
                    self.save(AfterSave::LeaveReview, cx);
                }
            }
            SessionMsg::KeepReview => {
                (self.is_review_left, self.is_review_awaited) = (false, false);
            }
            SessionMsg::RestoreReview(link) => self.restore_review(link, cx),
            SessionMsg::LeftReviewRead { root, answer } => {
                self.left_review_read(&root, answer, cx);
            }
            SessionMsg::ReplaceReview(review) => self.replace_review(review, cx),
        }
    }

    /// После действия пользователя назначает запись сеанса, запоминает место закрытого текста и
    /// переносит место переехавшего файла. Когда файл записан и правок в нём нет, убирает его из
    /// аварийной копии.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => self.mark_dirty(cx.now),
            Event::Texts(TextsEvent::Closed {
                path,
                view_state,
                root,
            }) => {
                self.forget_copies(cx, |edited_path| edited_path == path);
                self.forget_restored(path, cx);
                if self.root.as_ref() == Some(root) {
                    let view_state = view_state.clone().filter(|_| !is_untitled(path));
                    self.remember_file_state(path, view_state, cx);
                }
            }
            Event::Texts(TextsEvent::SavedAs { old, .. }) => {
                self.forget_copies(cx, |path| path == old);
                self.forget_restored(old, cx);
            }
            Event::Texts(TextsEvent::Rescued { path }) => {
                if let Some(copy) = self.restoring_copies.remove(path) {
                    self.restored_copies.insert(path.clone(), copy);
                }
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: None,
            }) => {
                if cx.read::<Text>(path).is_some_and(|text| !text.is_dirty) {
                    self.forget_restored(path, cx);
                }
            }
            Event::FileOps(FileOpsEvent::Moved { old, new }) => {
                let paths: Vec<(PathBuf, PathBuf)> = (self.file_states.iter())
                    .filter_map(|(path, _)| Some((path.clone(), path_after_move(path, old, new)?)))
                    .collect();
                for (path, new_path) in paths {
                    self.file_states.rename(&path, new_path, cx);
                }
                self.forget_copies(cx, |path| path_after_move(path, old, new).is_some());
            }
            _ => {}
        }
    }

    /// Проект сменился - читает его сеанс; изменился размер окна - назначает запись.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Project(()) => {
                self.project_changed(cx);
                self.update_welcome(cx);
            }
            ViewId::Text(path) => {
                if cx.read::<Text>(path).is_some() {
                    self.unavailable_tabs.retain(|(_, tab)| tab != path);
                }
                self.track_edits(path, cx);
                self.update_welcome(cx);
            }
            ViewId::Window(()) => {
                let window = cx.read::<Window>(&()).copied();
                let size = |window: &WindowView| (window.width, window.height, window.maximized);
                let previous_window = std::mem::replace(&mut self.window, window);
                if previous_window.is_some()
                    && previous_window.as_ref().map(size) != window.as_ref().map(size)
                {
                    self.mark_dirty(cx.now);
                }
            }
            _ => {}
        }
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.copy_at.is_some_and(|at| at <= cx.now) {
            self.copy_edited_texts(cx);
        }
        if self.save_deadline().is_some_and(|at| at <= cx.now) {
            self.save(AfterSave::Nothing, cx);
        }
    }

    /// Стартовый экран: клавиши, открытие строки, крестик и правая кнопка.
    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(KeyAction::ListAccept, HitSpot::Row(index)) => {
                self.open_selected(index + 1, cx)
            }
            Input::Action(KeyAction::RecentForget, HitSpot::RemoveRow(index)) => {
                if let Some((root, _)) = self.recent().get(index).cloned() {
                    self.forget_recent(&root, cx);
                }
            }
            Input::Action(action, _) => self.welcome_action(action, cx),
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
        let layout = WelcomeLayout::new(&painter, rect.area(), self.recent().len());
        let button_hit = |action: KeyAction, spot| HitInfo {
            action: Some(Action::Key(action)),
            spot,
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };

        Some(
            match layout.under(&painter, (at.x - rect.x, at.y - rect.y)) {
                Some(WelcomeSpot::Open) => button_hit(
                    KeyAction::ProjectOpen,
                    HitSpot::EmptyEditorButton(KeyAction::ProjectOpen),
                ),
                Some(WelcomeSpot::Recent(index)) => HitInfo {
                    menu_action: Some(Action::Menu),
                    ..button_hit(KeyAction::ListAccept, HitSpot::Row(index))
                },
                Some(WelcomeSpot::Forget(index)) => HitInfo {
                    tooltip: Some(TooltipContent {
                        text: TooltipText::Button {
                            name: t(UiText::ForgetRecent),
                            action: Some(KeyAction::RecentForget),
                        },
                        anchor: to_window_rect(rect, layout.forget_rect(&painter, index)),
                    }),
                    ..button_hit(KeyAction::RecentForget, HitSpot::RemoveRow(index))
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
        let layout = WelcomeLayout::new(painter, area, self.recent().len());
        let hovered = Self::welcome_spot(views.hovered_spot(&WELCOME));
        let logo = views.read::<Favicon>(&()).map(|icon| &*icon.0);
        let recent = (self.recent(), self.selected());
        let version = views.read::<RunningVersion>(&());
        let version = version.map(ToString::to_string).unwrap_or_default();
        painter.part(area, |painter| {
            layout.paint(painter, recent, hovered, logo, &version);
        });
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        let deadlines = [
            (self.save_deadline(), SAVE_DEADLINE),
            (self.copy_at, COPY_DEADLINE),
        ];
        let nearest = (deadlines.into_iter())
            .filter_map(|(at, name)| Some((at?, name)))
            .min();

        nearest.map(|(at, name)| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name,
        })
    }

    /// Исполнитель отменил вопрос об аварийной копии и запись начатых копий, поэтому все они пишутся
    /// снова; остальное остаётся. Если сеанс ещё не
    /// восстановлен, он читается снова: чтение отменено вместе с запросами, а отправленное
    /// компонентам отброшено паникой, и запись пустого сеанса затёрла бы его вкладки. Если не
    /// пришло `SessionMsg::SaveQueued`, запись не ушла: записанным не считается ничего, и она
    /// назначается снова.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Session {
            root: self.root.take(),
            is_read: self.is_read,
            saved_files: match self.is_saving {
                true => Vec::new(),
                false => std::mem::take(&mut self.saved_files),
            },
            last_save: self.last_save,
            is_dirty: self.is_dirty || self.is_saving,
            window: self.window,
            recent_projects: std::mem::take(&mut self.recent_projects),
            welcome: std::mem::take(&mut self.welcome),
            file_states: std::mem::take(&mut self.file_states),
            age_counter: self.age_counter,
            restored_copies: std::mem::take(&mut self.restored_copies),
            restoring_copies: std::mem::take(&mut self.restoring_copies),
            untitled_copies: std::mem::take(&mut self.untitled_copies),
            is_layout_settled: self.is_layout_settled,
            unavailable_tabs: std::mem::take(&mut self.unavailable_tabs),
            is_copy_failure_reported: self.is_copy_failure_reported,
            edited_texts: std::mem::take(&mut self.edited_texts),
            review: self.review.take(),
            pending_review: self.pending_review.take(),
            is_review_left: self.is_review_left,
            is_review_awaited: self.is_review_awaited,
            saved_review: std::mem::take(&mut self.saved_review),
            ..Session::default()
        };
        for edited_text in self.edited_texts.values_mut() {
            edited_text.is_copied = false;
        }
        self.copy_at = (!self.edited_texts.is_empty()).then_some(cx.now);
        if let Some(root) = self.project().filter(|_| !self.is_read).cloned() {
            self.read_session(root, cx);
        }
    }
}
