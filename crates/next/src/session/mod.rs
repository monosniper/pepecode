//! Сеанс: смена проекта с вопросом `Guard`, запись окна и сеанса по сроку после действий, при
//! смене проекта и на выходе, недавние проекты, места закрытых файлов, вопрос о спасённом после
//! сбоя и забывание спасённого после записи.

pub mod msg;
pub mod view;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::Encoding;
use pepe_lib::{
    infra::{dirs::shorten_home, util::moved},
    platform::os_str,
    session::{
        places::{Placement, encodings, entry, place_entry, places, wraps},
        projects::{parse, promote, session_name},
    },
};
use pepe_ui::text::{Phrase, Text as Label, t};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, Cx, Due, Event, ExecEvent, Family, Frames, KeyRef, Part, Reader, Reply, Seen,
        Tracked, View, feeds,
        view::{Project, Window, WindowView},
        work::{Answer, Lane, Query, Slot},
    },
    file_ops::msg::FileOpsEvent,
    files::{msg::FilesMsg, view::Folders},
    guard::{Guard, msg::Leave},
    layout::{msg::LayoutMsg, view::Split},
    panes::view::{Shown, Tabs},
    popup::{
        Popup,
        msg::{Ask, Choice, Picked, Question, Size},
    },
    texts::{
        self,
        msg::{TextsEvent, TextsMsg},
        view::{Kept, Text},
    },
    world::{RescuedFile, store::WINDOW},
};
use msg::{Resume, SessionMsg};
use view::Closed;

/// Запись окна и сеанса - не раньше этого после прошлой, если были действия.
const KEEP: Duration = Duration::from_secs(2);
/// Сколько закрытых файлов проекта помнят своё место.
const PLACES: usize = 500;

const LEAVE: Slot = Slot::new("смена проекта");
const RESCUE: Slot = Slot::new("спасённое");
const KEEP_DEADLINE: &str = "запись сеанса";

/// Кнопки окошка о спасённом.
const DISCARD: usize = 0;
const RESTORE: usize = 1;

/// Файл списка недавних в каталоге состояния.
const RECENT: &str = "recent";

#[derive(Default)]
pub struct Session {
    /// Проект, о котором сеанс: его места и его файл сеанса; `None` - корня ещё не видели.
    root: Option<PathBuf>,
    /// Файл сеанса проекта прочитан: нынешний можно писать поверх.
    read: bool,
    /// Записанное последним: файлы каталога состояния и их текст.
    written: Vec<(PathBuf, Vec<u8>)>,
    /// Время прошлой записи; `None` - действий ещё не было.
    checked_at: Option<Instant>,
    /// С прошлой записи окно или сеанс могли измениться.
    touched: bool,
    /// Окно, каким его видели в прошлый раз.
    window: Option<WindowView>,
    /// Недавние проекты: каталог и его подпись.
    recent: Vec<(PathBuf, String)>,
    /// Места закрытых файлов проекта.
    places: Tracked<Spot>,
    /// Счёт мест: давнее - меньше.
    aged: u64,
    /// Найденное после сбоя, о котором спрашивает окошко.
    found: Vec<RescuedFile>,
}

/// Место закрытого файла и когда его запомнили.
struct Spot {
    placement: Placement,
    age: u64,
}

feeds! { Session {
    places: Spot[path: PathBuf] => { Closed(path) }
} }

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
        (self.checked_at, self.touched) = (Some(cx.now), false);
        let window = cx.see::<Window>(&()).and_then(window_text);
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        files.extend(window.map(|window| (PathBuf::from(WINDOW), window)));
        if let Some(root) = self.project().filter(|_| self.read) {
            files.push((session_file(root), self.text(&cx.seen())));
        }
        if files != self.written {
            self.written.clone_from(&files);
            let job = move |world: &dyn crate::world::World| world.keep(&files);
            cx.query(Query::new(Lane::Writes, job), |_| SessionMsg::Kept);
        }
        match after {
            After::Later => {}
            After::Exit => cx.exit(),
            After::Leave(root) => cx.project(root),
        }
    }

    /// Проект другой: места и прочитанность сеанса - о нём; спасённое, недавние и сеанс ищутся.
    fn opened(&mut self, cx: &mut Cx<Self>) {
        let root = cx.see::<Project>(&()).cloned().unwrap_or_default();
        let first = self.root.is_none();
        if self.root.as_ref() == Some(&root) {
            return;
        }
        self.root = Some(root.clone());
        (self.read, self.found) = (false, Vec::new());
        self.forget_places(cx);
        cx.cancel(RESCUE);
        if first {
            cx.query(Query::new(Lane::Tools, recent), SessionMsg::Recent);
        }
        if root.as_os_str().is_empty() {
            return;
        }
        let (lost, file) = (root.clone(), root.clone());
        let found = Query::new(Lane::Tools, move |world| world.rescued(&file)).at(RESCUE);
        cx.query(found, move |answer| SessionMsg::Rescued {
            root: lost.clone(),
            answer,
        });
        let file = root.clone();
        let promoted = move |world: &dyn crate::world::World| {
            let listed = world.recall(Path::new(RECENT)).unwrap_or_default();
            world.keep(&[(PathBuf::from(RECENT), promote(&file, &listed))]);
        };
        cx.query(Query::new(Lane::Writes, promoted), |_| SessionMsg::Kept);
        let file = (session_file(&root), root.clone());
        let read = Query::new(Lane::Tools, move |world| {
            let text = world.recall(&file.0).unwrap_or_default();

            Box::new(resume(&text, world))
        });
        cx.query(read, move |answer| SessionMsg::Read {
            root: root.clone(),
            answer,
        });
    }

    /// Прочитан сеанс проекта `root`: о прежнем корне - отброшен; поток упал - сеанс пустой.
    /// Места - свои, каталоги - `Files`, спрятанная панель - `Layout`, вкладки - `Texts`.
    fn read(&mut self, root: PathBuf, answer: Answer<Box<Resume>>, cx: &mut Cx<Self>) {
        if self.project() != Some(&root) || self.read {
            return;
        }
        self.read = true;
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

    /// Найдено спасённое для проекта `root`: вопрос, восстановить ли.
    fn found(&mut self, root: PathBuf, answer: Answer<Vec<RescuedFile>>, cx: &mut Cx<Self>) {
        let (Answer::Fresh(found) | Answer::Cached(found)) = answer else {
            return;
        };
        if self.project() != Some(&root) || found.is_empty() {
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
        cx.ask::<Popup>(Ask::Question(question), RESCUE, SessionMsg::Restore);
    }

    /// Ответ о спасённом: восстановить - текст каждому файлу, отбросить - забыть всё спасённое.
    fn restore(&mut self, reply: Reply<Picked>, cx: &mut Cx<Self>) {
        let found = std::mem::take(&mut self.found);
        let Reply::Answered(Picked::Option { option, .. }) = reply else {
            return;
        };
        match option {
            RESTORE => {
                for RescuedFile { path, text } in found {
                    cx.to(TextsMsg::Rescued { path, text });
                }
            }
            DISCARD => self.forget_rescued(None, cx),
            _ => {}
        }
    }

    /// Спасённое о файлах `paths` больше не нужно; `None` - всё спасённое проекта.
    fn forget_rescued(&self, paths: Option<Vec<PathBuf>>, cx: &mut Cx<Self>) {
        let Some(root) = self.project().cloned() else {
            return;
        };
        let job = move |world: &dyn crate::world::World| {
            world.forget_rescued(&root, paths.as_deref());
        };
        cx.query(Query::new(Lane::Writes, job), |_| SessionMsg::Kept);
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
    const WATCHES: &'static [Family] = &[Family::Project, Family::Window];
    type Msg = SessionMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SessionMsg, cx: &mut Cx<Self>) {
        match msg {
            SessionMsg::Exit => self.keep(After::Exit, cx),
            SessionMsg::Open(root) => {
                cx.ask::<Guard>(Leave, LEAVE, move |reply| SessionMsg::Left {
                    root: root.clone(),
                    reply,
                });
            }
            SessionMsg::Left { root, reply } => {
                // Неответ - не согласие: проект не меняется.
                if let Reply::Answered(true) = reply {
                    self.keep(After::Leave(root), cx);
                }
            }
            SessionMsg::Read { root, answer } => self.read(root, answer, cx),
            SessionMsg::Recent(answer) => {
                if let Answer::Fresh(recent) | Answer::Cached(recent) = answer {
                    self.recent = recent;
                }
            }
            SessionMsg::Rescued { root, answer } => self.found(root, answer, cx),
            SessionMsg::Restore(reply) => self.restore(reply, cx),
            SessionMsg::Kept => {}
        }
    }

    /// Действие - запись не раньше `KEEP`; место закрытого текста помнится; записанный без
    /// правок текст спасённого больше не держит; файл переехал - его место тоже.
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
                let clean = cx.see::<Text>(path).is_some_and(|text| !text.dirty);
                if clean {
                    self.forget_rescued(Some(vec![path.clone()]), cx);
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
            KeyRef::Project(()) => self.opened(cx),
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

    fn next_deadline(&self, _: Instant, _: &Seen) -> Option<Due> {
        self.due().map(|at| Due {
            at,
            frames: Frames::No,
            why: KEEP_DEADLINE,
        })
    }

    /// Вопрос о спасённом снят исполнителем; остальное остаётся, как в main.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Session {
            root: self.root.take(),
            read: self.read,
            written: std::mem::take(&mut self.written),
            checked_at: self.checked_at,
            touched: self.touched,
            window: self.window,
            recent: std::mem::take(&mut self.recent),
            places: std::mem::take(&mut self.places),
            aged: self.aged,
            ..Session::default()
        };
    }
}
