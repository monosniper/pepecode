//! Сеанс: смена проекта с вопросом `Guard`, запись окна и сеанса по сроку после действий, при
//! смене проекта и на выходе, недавние проекты, места закрытых файлов, вопрос о спасённом после
//! сбоя и забывание спасённого после записи.

mod choose;
mod keep;
pub mod msg;
pub mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::Encoding;
use pepe_lib::{
    editor::list::pick,
    infra::{dirs::shorten_home, util::moved},
    platform::os_str,
    session::{
        places::{Placement, encodings, entry, place_entry, places, wraps},
        projects::{parse, promote, session_name, without},
    },
};
use pepe_ui::{
    draw::base::POPUP_ROWS,
    draw::{
        Display, Look,
        pen::{Pen, WelcomePlace, WelcomeSpot},
    },
    text::{Phrase, Text as Label, t},
};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, Cx, Due, Event, ExecEvent, Family, Frames, KeyRef, Part, Reader, Reply, Seen,
        Tracked, View, feeds,
        input::{Act, Button, Context, Cursor, Input, K, Source, Tip, TipText, Under},
        view::{
            Area, AreaId, AreaKind, AreaView, Keys, Origin, Place, PlaceId, PlaceView, Point,
            Project, Rect, Sign, Window, WindowView, Working,
        },
        work::{Answer, Lane, Query, Slot},
    },
    file_ops::msg::FileOpsEvent,
    files::{msg::FilesMsg, view::Folders},
    guard::{Guard, msg::Leave},
    layout::{
        msg::LayoutMsg,
        view::{Favicon, Split, under_project},
    },
    panes::view::{Islands, Shown, Tabs, pane},
    popup::{
        Popup,
        msg::{
            Anchor, Ask, Choice, Item, Listing, Picked, PopupMsg, Question, Sign as RowSign, Size,
        },
    },
    status::msg::StatusMsg,
    texts::{
        self,
        msg::{TextsEvent, TextsMsg},
        view::{Kept, Text},
    },
    world::{RescuedFile, store::WINDOW},
};
use choose::recent;
use keep::After;
use msg::{Resume, SessionMsg};
use view::{Closed, Recent, RecentView, WELCOME};

/// Запись окна и сеанса - не раньше этого после прошлой, если были действия.
const KEEP: Duration = Duration::from_secs(2);
/// Сколько закрытых файлов проекта помнят своё место.
const PLACES: usize = 500;

const LEAVE: Slot = Slot::new("leave");
/// Места работ; в сверке с main - имена его потоков (`scenarios::replay::SESSION`).
const CHOOSE: Slot = Slot::new("choose");
const READ: Slot = Slot::new("read");
const RECENT_LIST: Slot = Slot::new("recent");
const RECENT_KEPT: Slot = Slot::new("recent-kept");
const KEPT: Slot = Slot::new("kept");
const FORGET: Slot = Slot::new("forget");
const LAUNCH: Slot = Slot::new("launch-window");
const ASKED: Slot = Slot::new("asked");
const PROJECTS: Slot = Slot::new("projects");
const RECALLED: Slot = Slot::new("recalled");
const RESCUE: Slot = Slot::new("rescue");
const KEEP_DEADLINE: &str = "запись сеанса";

/// Кнопки окошка о спасённом.
const DISCARD: usize = 0;
const RESTORE: usize = 1;

/// Файл списка недавних в каталоге состояния.
const RECENT: &str = "recent";

pub struct Session {
    /// Проект, о котором сеанс: его места и его файл сеанса; `None` - корня ещё не видели.
    root: Option<PathBuf>,
    /// Файл сеанса проекта прочитан и роздан: нынешний можно писать поверх.
    read: bool,
    /// Прочитанный сеанс роздан, подтверждения `Handed` ещё нет: паника до него отбросила
    /// розданное.
    handing: bool,
    /// Записанное последним: файлы каталога состояния и их текст.
    written: Vec<(PathBuf, Vec<u8>)>,
    /// Запись окна и сеанса начата, подтверждения `Ordered` ещё нет: паника до него отбросила
    /// заказ.
    ordering: bool,
    /// Время прошлой записи; `None` - действий ещё не было.
    checked_at: Option<Instant>,
    /// С прошлой записи окно или сеанс могли измениться.
    touched: bool,
    /// Окно, каким его видели в прошлый раз.
    window: Option<WindowView>,
    /// Недавние проекты и выбранная строка стартового экрана.
    start: Tracked<Start>,
    /// Стартовый экран открыт.
    welcome: Tracked<Welcome>,
    /// Пути недавних по порядку строк открытого меню проекта.
    menu: Option<Vec<PathBuf>>,
    /// Места закрытых файлов проекта.
    places: Tracked<Spot>,
    /// Счёт мест: давнее - меньше.
    aged: u64,
    /// Найденное после сбоя, о котором спрашивает окошко.
    found: Vec<RescuedFile>,
    /// Восстановленное в этом окне спасённое: файл и его спасённый текст. Запись файла забывает
    /// спасённое, равное записанному, а в окне, которое его восстановило, - и восстановленное.
    restored: HashMap<PathBuf, String>,
    /// Окно просмотра ветки: сеанс проекта не читается и не пишется, как main.
    review: bool,
}

/// Недавние проекты: каталог и его подпись; выбранная строка стартового экрана.
#[derive(Default)]
struct Start {
    recent: Vec<(PathBuf, String)>,
    picked: usize,
}

/// Стартовый экран.
struct Welcome;

/// Место закрытого файла и когда его запомнили.
struct Spot {
    placement: Placement,
    age: u64,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            root: None,
            read: false,
            handing: false,
            written: Vec::new(),
            ordering: false,
            checked_at: None,
            touched: false,
            window: None,
            start: Tracked::starting([((), Start::default())]),
            welcome: Tracked::default(),
            menu: None,
            places: Tracked::default(),
            aged: 0,
            found: Vec::new(),
            restored: HashMap::new(),
            review: false,
        }
    }
}

feeds! { Session {
    places: Spot[path: PathBuf] => { Closed(path) }
    start: Start[id: ()] => { Recent(id) }
    welcome: Welcome[id: ()] => {
        Area(WELCOME),
        Place(PlaceId { area: WELCOME, by: WELCOME }),
    }
} }

impl View<Recent> for Start {
    fn view(&self, (): &(), _: &mut Reader) -> RecentView {
        RecentView {
            recent: self.recent.clone(),
            picked: self.picked,
        }
    }
}

/// Действия стартового экрана.
const WELCOME_ACTS: &[K] = &[
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
    K::ListAccept,
    K::RecentForget,
    K::CommonCancel,
];

impl View<Area> for Welcome {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Welcome,
                text: false,
                passing: false,
            }),
            take: true,
            acts: WELCOME_ACTS,
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Welcome {
    /// На месте текста активной панели.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        seen.see::<Islands>(&());
        seen.see::<Shown>(&());

        Rect::from(pane(&seen.seen())).into()
    }
}

impl View<Closed> for Spot {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> Placement {
        self.placement.clone()
    }
}

impl Component for Session {
    const PART: Part = Part::Session;
    const WATCHES: &'static [Family] = &[Family::Project, Family::Window, Family::Text];
    type Msg = SessionMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SessionMsg, cx: &mut Cx<Self>) {
        match msg {
            SessionMsg::Exit => self.keep(After::Exit, cx),
            SessionMsg::Open(root) => self.open(root, cx),
            SessionMsg::Left { root, reply } => {
                // Неответ - не согласие: проект не меняется.
                if let Reply::Answered(true) = reply {
                    self.keep(After::Leave(root), cx);
                }
            }
            SessionMsg::Read { root, answer } => self.read(root, answer, cx),
            SessionMsg::Handed(root) => {
                if self.handing && self.project() == Some(&root) {
                    (self.read, self.handing) = (true, false);
                }
            }
            SessionMsg::Recent(answer) => {
                if let Answer::Fresh(recent) | Answer::Cached(recent) = answer
                    && let Some(start) = self.start.get_mut(&(), cx)
                {
                    start.recent = recent;
                }
            }
            SessionMsg::Choose => self.choose(cx),
            SessionMsg::Chosen(answer) => {
                let (Answer::Fresh(Some(root)) | Answer::Cached(Some(root))) = answer else {
                    return;
                };
                match self.project() {
                    // В открытом проекте папка открывается в новом окне.
                    Some(_) => {
                        let launch =
                            Query::new(Lane::Tools, move |world| world.launch(&root, None, None));
                        cx.query(launch.at(LAUNCH), SessionMsg::Launched);
                    }
                    None => self.open(root, cx),
                }
            }
            SessionMsg::Launched(answer) => {
                if let Answer::Fresh(Err(error)) = answer {
                    cx.to(StatusMsg::Fail(error));
                }
            }
            SessionMsg::Menu { origin, at } => self.project_menu(origin, at, cx),
            SessionMsg::Projects(reply) => self.projects(reply, cx),
            SessionMsg::Recalled { root, reply } => match reply {
                Reply::Answered(Picked::Item { .. }) => self.forget(&root, cx),
                // Меню недавнего - о нём одном: убранный проект его закрывает.
                Reply::Answered(Picked::Forget(_)) => {
                    self.forget(&root, cx);
                    cx.cancel(RECALLED);
                }
                _ => {}
            },
            SessionMsg::Rescued { root, answer } => self.found(root, answer, cx),
            SessionMsg::Restore(reply) => self.restore(reply, cx),
            SessionMsg::Kept => {}
            SessionMsg::Ordered => self.ordering = false,
            SessionMsg::Review => {
                self.review = true;
                cx.cancel(READ);
            }
        }
    }

    /// Действие - запись не раньше `KEEP`; место закрытого текста помнится; записанный без
    /// правок текст больше не держит ни спасённого, равного записанному, ни восстановленного
    /// из него; файл переехал - его место тоже.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::Acted(_)) => self.touch(cx.now),
            Event::Texts(TextsEvent::Closed {
                path,
                placement,
                root,
            }) => {
                if self.root.as_ref() == Some(root) {
                    self.remember(path, placement.clone(), cx);
                }
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: None,
            }) => {
                let clean = cx.see::<Text>(path).filter(|text| !text.dirty);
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
                    .filter_map(|(path, _)| Some((path.clone(), moved(path, old, new)?)))
                    .collect();
                for (path, to) in paths {
                    self.places.rename(&path, to, cx);
                }
            }
            _ => {}
        }
    }

    /// Проект другой - его сеанс; окно другого размера - запись по сроку.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Project(()) => {
                self.opened(cx);
                self.welcome(cx);
            }
            KeyRef::Text(_) => self.welcome(cx),
            KeyRef::Window(()) => {
                let window = cx.see::<Window>(&()).copied();
                let size = |window: &WindowView| (window.width, window.height, window.maximized);
                let was = std::mem::replace(&mut self.window, window);
                if was.is_some() && was.as_ref().map(size) != window.as_ref().map(size) {
                    self.touch(cx.now);
                }
            }
            _ => {}
        }
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.keep(After::Later, cx);
    }

    /// Стартовый экран: клавиши, нажатие строки, крестик, правая кнопка.
    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Act(K::ListAccept, Source::Row(index)) => self.accept(index + 1, cx),
            Input::Act(K::RecentForget, Source::Forget(index)) => {
                if let Some((root, _)) = self.recent().get(index).cloned() {
                    self.forget(&root, cx);
                }
            }
            Input::Act(act, _) => self.welcome_key(act, cx),
            Input::Pointer {
                at,
                button: Button::Right,
                source: Source::Row(index),
                ..
            } => self.recall_menu(index, at, cx),
            _ => {}
        }
    }

    fn under(&self, _: &AreaId, at: Point, _: Instant, seen: &Seen) -> Option<Under> {
        let (_, place) = seen.place(&WELCOME)?;
        let rect = place.rect;
        let mut out = Display::default();
        let (look, fonts) = (seen.look(), seen.fonts());
        let pen = Pen {
            out: &mut out,
            look,
            fonts,
        };
        let welcome = WelcomePlace::new(&pen, rect.area(), self.recent().len());
        let hand = |act: K, source| Under {
            act: Some(Act::Key(act)),
            source,
            cursor: Cursor::Pointer,
            ..Under::default()
        };

        Some(match welcome.under(&pen, (at.x - rect.x, at.y - rect.y)) {
            Some(WelcomeSpot::Open) => hand(K::ProjectOpen, Source::Empty(K::ProjectOpen)),
            Some(WelcomeSpot::Recent(index)) => Under {
                menu: Some(Act::Menu),
                ..hand(K::ListAccept, Source::Row(index))
            },
            Some(WelcomeSpot::Forget(index)) => Under {
                tip: Some(Tip {
                    text: TipText::Button {
                        name: t(Label::ForgetRecent),
                        act: Some(K::RecentForget),
                    },
                    spot: rect,
                }),
                ..hand(K::RecentForget, Source::Forget(index))
            },
            None => Under::default(),
        })
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        _: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let fonts = seen.fonts();
        let pen = &mut Pen { out, look, fonts };
        let area = rect.area();
        let welcome = WelcomePlace::new(pen, area, self.recent().len());
        let hot = Self::spot(seen.hot(&WELCOME));
        let logo = seen.see::<Favicon>(&()).map(|icon| &*icon.0);
        let recent = (self.recent(), self.picked());
        pen.part(area, |pen| welcome.paint(pen, recent, hot, logo));
    }

    fn next_deadline(&self, _: Instant, _: &Seen) -> Option<Due> {
        self.due().map(|at| Due {
            at,
            frames: Frames::No,
            why: KEEP_DEADLINE,
        })
    }

    /// Вопрос о спасённом снят исполнителем; остальное остаётся, как в main. Сеанс, ещё не
    /// розданный, читается снова: чтение снято вместе с запросами, розданное до `Handed` -
    /// отброшено паникой, а записанный поверх пустой сеанс затёр бы его вкладки. Запись без
    /// `Ordered` не ушла: записанным не считается ничего, срок - снова.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Session {
            root: self.root.take(),
            read: self.read,
            written: match self.ordering {
                true => Vec::new(),
                false => std::mem::take(&mut self.written),
            },
            checked_at: self.checked_at,
            touched: self.touched || self.ordering,
            window: self.window,
            start: std::mem::take(&mut self.start),
            welcome: std::mem::take(&mut self.welcome),
            places: std::mem::take(&mut self.places),
            aged: self.aged,
            restored: std::mem::take(&mut self.restored),
            review: self.review,
            ..Session::default()
        };
        if let Some(root) = self.project().filter(|_| !self.read).cloned() {
            self.read_session(root, cx);
        }
    }
}
