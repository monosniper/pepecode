//! Сеанс: смена проекта с вопросом `Guard`, запись окна и сеанса по сроку после действий, при
//! смене проекта и на выходе, недавние проекты, места закрытых файлов, вопрос о спасённом после
//! сбоя и забывание спасённого после записи.

pub mod msg;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::Encoding;
use pepe_lib::{
    infra::{dirs::shorten_home, util::moved},
    session::{
        places::{Placement, entry, place_entry, places},
        projects::{parse, promote, session_name},
    },
};
use pepe_ui::text::{Phrase, Text as Label, t};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, Cx, Due, Event, ExecEvent, Family, Frames, KeyRef, Part, Reply, Seen, feeds,
        view::{Project, Window, WindowView},
        work::{Answer, Lane, Query, Slot},
    },
    file_ops::msg::FileOpsEvent,
    files::view::Folders,
    guard::{Guard, msg::Leave},
    layout::view::Split,
    panes::view::{Shown, Tabs},
    popup::{
        Popup,
        msg::{Ask, Choice, Picked, Question, Size},
    },
    texts::{
        msg::{TextsEvent, TextsMsg},
        view::{Kept, Text},
    },
    world::{RescuedFile, store::WINDOW},
};
use msg::SessionMsg;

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
    /// Места закрытых файлов проекта, давние - первыми.
    places: Vec<(PathBuf, Placement)>,
    /// Найденное после сбоя, о котором спрашивает окошко.
    found: Vec<RescuedFile>,
}

feeds! { Session {} }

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
        let closed = self.places.iter().filter(|(path, _)| !open(path));
        text.extend(closed.flat_map(|(path, placement)| place_entry(path, placement)));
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
        self.places.clear();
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
        let file = session_file(&root);
        let read = Query::new(Lane::Tools, move |world| world.recall(&file));
        cx.query(read, move |answer| SessionMsg::Read {
            root: root.clone(),
            answer,
        });
    }

    /// Прочитан сеанс проекта `root`: о прежнем корне - отброшен; поток упал - сеанс пустой.
    fn read(&mut self, root: PathBuf, answer: Answer<Option<Vec<u8>>>) {
        if self.project() != Some(&root) || self.read {
            return;
        }
        self.read = true;
        let text = match answer {
            Answer::Fresh(text) | Answer::Cached(text) => text.unwrap_or_default(),
            Answer::Failed => Vec::new(),
        };
        self.resume_places(places(&text));
    }

    /// Места прошлого сеанса - давнее мест, запомненных до его прочтения.
    fn resume_places(&mut self, mut read: Vec<(PathBuf, Placement)>) {
        read.retain(|(path, _)| !self.places.iter().any(|(kept, _)| kept == path));
        read.append(&mut self.places);
        self.places = read;
        let over = self.places.len().saturating_sub(PLACES);
        self.places.drain(..over);
    }

    /// Место закрытого файла `path` - последним; `None` - место забыто.
    fn remember(&mut self, path: &Path, placement: Option<Placement>) {
        self.places.retain(|(kept, _)| kept != path);
        (self.places).extend(placement.map(|placement| (path.to_owned(), placement)));
        let over = self.places.len().saturating_sub(PLACES);
        self.places.drain(..over);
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
            SessionMsg::Read { root, answer } => self.read(root, answer),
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
                    self.remember(path, placement.clone());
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
                for (path, _) in &mut self.places {
                    if let Some(to) = moved(path, old, new) {
                        *path = to;
                    }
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
            ..Session::default()
        };
    }
}
