//! Сеанс: смена проекта с вопросом `Guard`, запись окна и сеанса по сроку после действий, при
//! смене проекта и на выходе, недавние проекты, места закрытых файлов, вопрос о спасённом после
//! сбоя и забывание спасённого после записи.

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

/// Что после записи окна и сеанса.
enum After {
    /// Ничего: срок после действий.
    Later,
    /// Окно закрывается.
    Exit,
    /// Открывается проект с этим корнем.
    Leave(PathBuf),
}

/// Окно в файл: развёрнутое или размер; окна нет - ничего.
fn window_text(window: &WindowView) -> Option<Vec<u8>> {
    (window.width > 0.0).then(|| match window.maximized {
        true => b"maximized".to_vec(),
        false => format!("{} {}", window.width as u32, window.height as u32).into_bytes(),
    })
}

/// Файл сеанса проекта `root` в каталоге состояния.
fn session_file(root: &Path) -> PathBuf {
    Path::new("sessions").join(session_name(root))
}

/// Часть сеанса `Files`, `Panes` и `Layout` из опубликованного: раскрытые каталоги, вкладки
/// панелей, показанные, доля панелей при двух, спрятанная панель файлов.
fn layout_part(seen: &Seen) -> Vec<u8> {
    let mut text = Vec::new();
    for dir in seen.see::<Folders>(&()).into_iter().flatten() {
        text.extend(entry("dir", dir));
    }
    let rows = seen.see::<Tabs>(&()).map(|tabs| &tabs.rows);
    for (kind, row) in ["tab", "side"].into_iter().zip(rows.into_iter().flatten()) {
        text.extend(row.iter().flat_map(|path| entry(kind, path)));
    }
    if let Some(shown) = seen.see::<Shown>(&()) {
        let right = usize::from(shown.right);
        for (kind, at) in [("shown", right), ("other", 1 - right)] {
            text.extend(shown.shown[at].iter().flat_map(|path| entry(kind, path)));
        }
    }
    let split = seen.see::<Split>(&());
    let two = rows.is_some_and(|rows| !rows[1].is_empty());
    if let Some(split) = split.filter(|_| two) {
        text.extend(format!("share {}\n", split.share).into_bytes());
    }
    if split.is_some_and(|split| split.panel == 0.0) {
        text.extend(b"hidden\n");
    }

    text
}

/// Часть сеанса `Texts`: кодировки текстов не в UTF-8, перенос, где его переключали, места
/// открытых текстов.
fn texts_part(seen: &Seen) -> Vec<u8> {
    let mut text = Vec::new();
    let texts: Vec<_> = (seen.ids::<Text>())
        .filter_map(|path| Some((path, seen.see::<Text>(path)?)))
        .collect();
    for (path, view) in &texts {
        let encoding = view.snapshot.encoding();
        if encoding != Encoding::UTF8 {
            let kind = format!("encoding {}", encoding.name().replace(' ', "_"));
            text.extend(entry(&kind, path));
        }
    }
    for (path, view) in &texts {
        if let Some(on) = view.wraps {
            text.extend(entry(if on { "wrap on" } else { "wrap off" }, path));
        }
    }
    for (path, _) in &texts {
        if let Some(Some(placement)) = seen.see::<Kept>(path) {
            text.extend(place_entry(path, placement));
        }
    }

    text
}

impl Session {
    /// Корень открытого проекта; `None` - проекта нет.
    fn project(&self) -> Option<&PathBuf> {
        self.root
            .as_ref()
            .filter(|root| !root.as_os_str().is_empty())
    }

    /// Действие или другое окно: запись не раньше `KEEP` после прошлой.
    fn touch(&mut self, now: Instant) {
        self.touched = true;
        self.checked_at.get_or_insert(now);
    }

    fn due(&self) -> Option<Instant> {
        self.checked_at.filter(|_| self.touched).map(|at| at + KEEP)
    }

    /// Текст сеанса: части по порядку main, места закрытых - до мест открытых.
    fn text(&self, seen: &Seen) -> Vec<u8> {
        let mut text = layout_part(seen);
        let open = |path: &PathBuf| seen.see::<Text>(path).is_some();
        let mut closed: Vec<_> = self.places.iter().filter(|(path, _)| !open(path)).collect();
        closed.sort_by_key(|(_, spot)| spot.age);
        text.extend(
            closed
                .into_iter()
                .flat_map(|(path, spot)| place_entry(path, &spot.placement)),
        );
        text.extend(texts_part(seen));

        text
    }

    /// Окно и сеанс (прочитанного проекта) - в полосу записи, если они другие, затем `after`.
    fn keep(&mut self, after: After, cx: &mut Cx<Self>) {
        (self.checked_at, self.touched, self.ordering) = (Some(cx.now), false, true);
        let window = cx.see::<Window>(&()).and_then(window_text);
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        files.extend(window.map(|window| (PathBuf::from(WINDOW), window)));
        if let Some(root) = self.project().filter(|_| self.read) {
            files.push((session_file(root), self.text(&cx.seen())));
        }
        if files != self.written {
            self.written.clone_from(&files);
            let job = move |world: &dyn crate::world::World| world.keep(&files);
            cx.query(Query::new(Lane::Writes, job).at(KEPT), |_| SessionMsg::Kept);
        }
        cx.to(SessionMsg::Ordered);
        match after {
            After::Later => {}
            After::Exit => cx.exit(),
            After::Leave(root) => cx.project(root),
        }
    }

    /// Проект другой: места и прочитанность сеанса - о нём; спасённое (и окна без проекта),
    /// недавние и сеанс ищутся.
    fn opened(&mut self, cx: &mut Cx<Self>) {
        let root = cx.see::<Project>(&()).cloned().unwrap_or_default();
        let first = self.root.is_none();
        if self.root.as_ref() == Some(&root) {
            return;
        }
        self.root = Some(root.clone());
        (self.read, self.handing, self.found) = (false, false, Vec::new());
        self.restored.clear();
        self.forget_places(cx);
        cx.cancel(RESCUE);
        cx.cancel(ASKED);
        if first {
            let listed = Query::new(Lane::Tools, recent).at(RECENT_LIST);
            cx.query(listed, SessionMsg::Recent);
        }
        let (lost, file) = (root.clone(), root.clone());
        let found = Query::new(Lane::Tools, move |world| world.rescued(&file)).at(RESCUE);
        cx.query(found, move |answer| SessionMsg::Rescued {
            root: lost.clone(),
            answer,
        });
        if root.as_os_str().is_empty() {
            return;
        }
        let file = root.clone();
        let promoted = move |world: &dyn crate::world::World| {
            let listed = world.recall(Path::new(RECENT)).unwrap_or_default();
            world.keep(&[(PathBuf::from(RECENT), promote(&file, &listed))]);
        };
        cx.query(Query::new(Lane::Writes, promoted).at(RECENT_KEPT), |_| {
            SessionMsg::Kept
        });
        self.read_session(root, cx);
    }

    /// Файл сеанса проекта `root` - читать.
    fn read_session(&self, root: PathBuf, cx: &mut Cx<Self>) {
        if self.review {
            return;
        }
        let file = (session_file(&root), root.clone());
        let read = Query::new(Lane::Tools, move |world| {
            let text = world.recall(&file.0).unwrap_or_default();

            Box::new(resume(&text, world))
        })
        .at(READ);
        cx.query(read, move |answer| SessionMsg::Read {
            root: root.clone(),
            answer,
        });
    }

    /// Прочитан сеанс проекта `root`: о прежнем корне - отброшен; поток упал - сеанс пустой.
    /// Места - свои, каталоги - `Files`, спрятанная панель - `Layout`, вкладки - `Texts`;
    /// прочитанным он станет с `Handed`, который дойдёт только вместе с ними.
    fn read(&mut self, root: PathBuf, answer: Answer<Box<Resume>>, cx: &mut Cx<Self>) {
        if self.project() != Some(&root) || self.read || self.handing {
            return;
        }
        self.handing = true;
        let resume = match answer {
            Answer::Fresh(resume) | Answer::Cached(resume) => *resume,
            Answer::Failed => Resume::default(),
        };
        let Resume {
            dirs,
            tabs,
            sides,
            shown,
            other,
            share,
            hidden,
            encodings,
            wraps,
            places,
        } = resume;
        self.resume_places(places, cx);
        if !dirs.is_empty() {
            cx.to(FilesMsg::Resume(dirs));
        }
        let shown_panel = cx.see::<Split>(&()).is_some_and(|split| split.panel != 0.0);
        if hidden && shown_panel {
            cx.to(LayoutMsg::HidePanel);
        }
        cx.to(TextsMsg::Resume(texts::msg::Resume {
            tabs,
            sides,
            shown,
            other,
            share,
            encodings,
            wraps,
        }));
        cx.to(SessionMsg::Handed(root));
    }

    /// Места прошлого сеанса - давнее мест, запомненных до его прочтения.
    fn resume_places(&mut self, read: Vec<(PathBuf, Placement)>, cx: &mut Cx<Self>) {
        let first = self.places.iter().map(|(_, spot)| spot.age).min();
        let before = first.unwrap_or(self.aged + 1);
        let fresh: Vec<_> = (read.into_iter())
            .filter(|(path, _)| self.places.get(path).is_none())
            .collect();
        let count = fresh.len() as u64;
        for (at, (path, placement)) in fresh.into_iter().enumerate() {
            let age = (before + at as u64).saturating_sub(count);
            self.places.insert(path, Spot { placement, age }, cx);
        }
        self.trim(cx);
    }

    /// Место закрытого файла `path` - последним; `None` - место забыто.
    fn remember(&mut self, path: &Path, placement: Option<Placement>, cx: &mut Cx<Self>) {
        self.places.remove(&path.to_owned(), cx);
        if let Some(placement) = placement {
            self.aged += 1;
            let age = self.aged;
            self.places
                .insert(path.to_owned(), Spot { placement, age }, cx);
        }
        self.trim(cx);
    }

    /// Самые давние места сверх предела забыты.
    fn trim(&mut self, cx: &mut Cx<Self>) {
        let over = self.places.iter().count().saturating_sub(PLACES);
        let mut ages: Vec<(u64, PathBuf)> = (self.places.iter())
            .map(|(path, spot)| (spot.age, path.clone()))
            .collect();
        ages.sort();
        for (_, path) in ages.into_iter().take(over) {
            self.places.remove(&path, cx);
        }
    }

    /// Места другого проекта забыты.
    fn forget_places(&mut self, cx: &mut Cx<Self>) {
        let paths: Vec<PathBuf> = self.places.iter().map(|(path, _)| path.clone()).collect();
        for path in paths {
            self.places.remove(&path, cx);
        }
    }

    /// Найдено спасённое для проекта `root` (пустой - окна без проекта): вопрос, восстановить ли.
    fn found(&mut self, root: PathBuf, answer: Answer<Vec<RescuedFile>>, cx: &mut Cx<Self>) {
        let (Answer::Fresh(found) | Answer::Cached(found)) = answer else {
            return;
        };
        if self.root.as_ref() != Some(&root) || found.is_empty() {
            return;
        }
        let names: Vec<String> = found
            .iter()
            .map(|rescued| pepe_lib::infra::util::name(&rescued.path))
            .collect();
        let question = Question {
            title: Phrase::RescueFound(found.len()).to_string(),
            name: names.join(", "),
            text: t(Label::RestoreHint).into(),
            options: vec![
                Choice::danger(t(Label::Discard)),
                Choice::new(t(Label::Restore)),
            ],
            primary: RESTORE,
            warning: true,
            size: Size::Wide,
            ..Question::default()
        };
        self.found = found;
        cx.ask::<Popup>(Ask::Question(question), ASKED, SessionMsg::Restore);
    }

    /// Ответ о спасённом: восстановить - текст каждому файлу, отбросить - забыть то, о чём
    /// спрашивали.
    fn restore(&mut self, reply: Reply<Picked>, cx: &mut Cx<Self>) {
        let found = std::mem::take(&mut self.found);
        let Reply::Answered(Picked::Option { option, .. }) = reply else {
            return;
        };
        match option {
            RESTORE => {
                for RescuedFile { path, text } in found {
                    self.restored.insert(path.clone(), text.clone());
                    cx.to(TextsMsg::Rescued { path, text });
                }
            }
            DISCARD => self.forget_rescued(found, cx),
            _ => {}
        }
    }

    /// Спасённое `files` больше не нужно - если, когда до него дойдёт полоса записи, оно то же:
    /// спасённое при сбое позже остаётся.
    fn forget_rescued(&self, files: Vec<RescuedFile>, cx: &mut Cx<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let job = move |world: &dyn crate::world::World| world.forget_rescued(&root, &files);
        cx.query(Query::new(Lane::Writes, job).at(FORGET), |_| {
            SessionMsg::Kept
        });
    }
}

/// Сеанс из текста его файла; файлы, которых с прошлого сеанса не стало, не открываются.
fn resume(text: &[u8], world: &dyn crate::world::World) -> Resume {
    let lines = || text.split(|&byte| byte == b'\n');
    let of = |kind: &str| {
        let paths =
            lines().filter_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

        paths
            .map(|path| PathBuf::from(os_str(path)))
            .collect::<Vec<_>>()
    };
    let file = |path: &PathBuf| matches!(world.stamp(path), Ok(Some(_))) && !world.is_dir(path);
    let exist = |kind| of(kind).into_iter().filter(file).collect();
    let share = (lines())
        .filter_map(|line| std::str::from_utf8(line.strip_prefix(b"share ")?).ok())
        .find_map(|share| share.trim().parse().ok());

    Resume {
        dirs: of("dir"),
        tabs: exist("tab"),
        sides: exist("side"),
        shown: of("shown").pop(),
        other: of("other").pop(),
        share,
        hidden: lines().any(|line| line == b"hidden"),
        encodings: encodings(text),
        wraps: wraps(text),
        places: places(text),
    }
}

impl Session {
    /// Открыть проект `root` в этом окне: о правках прежнего спросит `Guard`.
    fn open(&mut self, root: PathBuf, cx: &mut Cx<Self>) {
        cx.ask::<Guard>(Leave, LEAVE, move |reply| SessionMsg::Left {
            root: root.clone(),
            reply,
        });
    }

    /// Окошко выбора папки; одно уже открыто - второго нет.
    fn choose(&mut self, cx: &mut Cx<Self>) {
        let working = cx.see::<Working>(&()).into_iter().flatten();
        if working.into_iter().any(|(sign, _)| *sign == Sign::Choosing) {
            return;
        }
        let chosen = Query::new(Lane::Tools, |world| world.choose_folder());
        cx.query(chosen.at(CHOOSE).sign(Sign::Choosing), SessionMsg::Chosen);
    }

    fn recent(&self) -> &[(PathBuf, String)] {
        self.start.get(&()).map_or(&[], |start| &start.recent)
    }

    fn picked(&self) -> usize {
        self.start.get(&()).map_or(0, |start| start.picked)
    }

    /// Стартовый экран есть, пока нет ни проекта, ни открытых файлов.
    fn welcome(&mut self, cx: &mut Cx<Self>) {
        let wanted = self.project().is_none() && cx.ids::<Text>().next().is_none();
        match (wanted, self.welcome.get(&()).is_some()) {
            (true, false) => _ = self.welcome.insert((), Welcome, cx),
            (false, true) => _ = self.welcome.remove(&(), cx),
            _ => {}
        }
    }

    /// Строки меню проекта: недавние, кроме открытого, и выбор папки; пути по порядку строк.
    fn rows(&self) -> (Vec<Item>, Vec<PathBuf>) {
        let root = self.project();
        let recent = self.recent().iter().filter(|(path, _)| Some(path) != root);
        let (mut rows, roots): (Vec<_>, Vec<_>) = (recent.take(POPUP_ROWS))
            .map(|(path, label)| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                let item = Item {
                    text: name.unwrap_or_else(|| label.clone()),
                    sub: label.clone(),
                    sign: Some(RowSign::Folder),
                    forget: true,
                    ..Item::default()
                };

                (item, path.clone())
            })
            .unzip();
        rows.push(Item {
            text: t(Label::OpenFolderDots).into(),
            sub: t(Label::InNewWindow).into(),
            key: Some(K::ProjectOpen),
            sign: Some(RowSign::FolderOpen),
            ..Item::default()
        });

        (rows, roots)
    }

    /// Меню проекта под заголовком у точки нажатия, без неё - у левого края окна, как main: недавние
    /// открываются в этом окне, выбранная папка - в новом.
    fn project_menu(&mut self, origin: Origin, at: Option<Point>, cx: &mut Cx<Self>) {
        let (items, roots) = self.rows();
        let mut under = under_project(&cx.seen()).unwrap_or_default();
        under.x = at.map_or(0.0, |at| at.x);
        let anchor = Anchor::Point(under);
        let listing = Listing {
            origin: Some(origin),
            anchor,
            items,
            tall: true,
            places: None,
        };
        self.menu = Some(roots);
        cx.ask::<Popup>(Ask::Menu(listing), PROJECTS, SessionMsg::Projects);
    }

    /// Ответ меню проекта: проект открывается, выбор папки, проект убирается из недавних.
    fn projects(&mut self, reply: Reply<Picked>, cx: &mut Cx<Self>) {
        match reply {
            Reply::Answered(Picked::Item { item, .. }) => {
                let roots = self.menu.take().unwrap_or_default();
                match roots.get(item) {
                    Some(root) => self.open(root.clone(), cx),
                    None => self.choose(cx),
                }
            }
            Reply::Answered(Picked::Forget(item)) => {
                let root = self
                    .menu
                    .as_ref()
                    .and_then(|roots| roots.get(item))
                    .cloned();
                if let Some(root) = root {
                    self.forget(&root, cx);
                }
            }
            Reply::Answered(Picked::Filter(_)) => {}
            _ => self.menu = None,
        }
    }

    /// Убирает проект `root` из недавних: открытый не убирается, папка не трогается, файл
    /// списка пишется сразу. Выбор стартового экрана и меню проекта - на соседней строке.
    fn forget(&mut self, root: &Path, cx: &mut Cx<Self>) {
        if self.project().is_some_and(|open| open == root) {
            return;
        }
        let Some(index) = self.recent().iter().position(|(path, _)| path == root) else {
            return;
        };
        if let Some(start) = self.start.get_mut(&(), cx) {
            start.recent.remove(index);
            // Строка 0 - "Открыть папку", проекты - с первой.
            if start.picked > index + 1 {
                start.picked -= 1;
            }
            start.picked = start.picked.min(start.recent.len());
        }
        if self.menu.is_some() {
            let (items, roots) = self.rows();
            self.menu = Some(roots);
            cx.to(PopupMsg::Reload {
                owner: Part::Session,
                items,
            });
        }
        let root = root.to_owned();
        let forgotten = move |world: &dyn crate::world::World| {
            let listed = world.recall(Path::new(RECENT)).unwrap_or_default();
            world.keep(&[(PathBuf::from(RECENT), without(&root, &listed))]);
        };
        cx.query(Query::new(Lane::Writes, forgotten).at(RECENT_KEPT), |_| {
            SessionMsg::Kept
        });
    }

    /// Сколько недавних видно на стартовом экране.
    fn fit(&self, cx: &Cx<Self>) -> usize {
        let Some((_, place)) = cx.seen().place(&WELCOME) else {
            return 0;
        };
        let mut out = Display::default();
        let pen = Pen {
            out: &mut out,
            look: cx.look(),
            fonts: cx.fonts(),
        };

        WelcomePlace::new(&pen, place.rect.area(), self.recent().len()).fit()
    }

    /// Клавиша стартового экрана: стрелки двигают выбор по видимым строкам, Enter открывает
    /// выбранное, Delete убирает выбранный проект из недавних.
    fn welcome_key(&mut self, act: K, cx: &mut Cx<Self>) {
        let last = self.recent().len().min(self.fit(cx));
        let picked = self.picked().min(last);
        let shape = (last + 1, last + 1);
        if let Some(picked) = pick(Some(act), picked, shape, true, |_| false) {
            if let Some(start) = self.start.get_mut(&(), cx) {
                start.picked = picked;
            }
            return;
        }
        match act {
            K::ListAccept => self.accept(picked, cx),
            K::RecentForget => {
                let root = picked.checked_sub(1).and_then(|at| self.recent().get(at));
                if let Some((root, _)) = root.cloned() {
                    self.forget(&root, cx);
                }
            }
            _ => {}
        }
    }

    /// Строка `picked` стартового экрана: первая - выбор папки, остальные - недавние проекты.
    fn accept(&mut self, picked: usize, cx: &mut Cx<Self>) {
        if let Some(start) = self.start.get_mut(&(), cx) {
            start.picked = picked;
        }
        match picked.checked_sub(1).and_then(|at| self.recent().get(at)) {
            Some((root, _)) => self.open(root.clone(), cx),
            None => self.choose(cx),
        }
    }

    /// Правая кнопка на недавнем проекте `index` стартового экрана: строка выбрана, меню - у
    /// точки `at`.
    fn recall_menu(&mut self, index: usize, at: Point, cx: &mut Cx<Self>) {
        let Some((root, _)) = self.recent().get(index).cloned() else {
            return;
        };
        if let Some(start) = self.start.get_mut(&(), cx) {
            start.picked = index + 1;
        }
        let listing = Listing {
            origin: Some(Origin {
                act: Act::Menu,
                source: Source::Row(index),
            }),
            anchor: Anchor::Point(at),
            items: vec![Item {
                text: t(Label::ForgetRecent).into(),
                key: Some(K::RecentForget),
                ..Item::default()
            }],
            tall: false,
            places: None,
        };
        cx.ask::<Popup>(Ask::Menu(listing), RECALLED, move |reply| {
            let root = root.clone();

            SessionMsg::Recalled { root, reply }
        });
    }

    /// Что стартового экрана под источником указателя.
    fn spot(source: Option<Source>) -> Option<WelcomeSpot> {
        match source? {
            Source::Empty(K::ProjectOpen) => Some(WelcomeSpot::Open),
            Source::Row(index) => Some(WelcomeSpot::Recent(index)),
            Source::Forget(index) => Some(WelcomeSpot::Forget(index)),
            _ => None,
        }
    }
}

/// Недавние проекты, которые есть на диске, с подписью от домашнего каталога.
fn recent(world: &dyn crate::world::World) -> Vec<(PathBuf, String)> {
    let listed = world.recall(Path::new(RECENT)).unwrap_or_default();
    let home = world.home().unwrap_or_default();
    let there = parse(&listed).into_iter().filter(|path| world.is_dir(path));

    there
        .map(|path| {
            let label = shorten_home(&path, &home);

            (path, label)
        })
        .collect()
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
