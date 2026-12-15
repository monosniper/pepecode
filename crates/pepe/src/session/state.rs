//! Сеанс: прошлый сеанс проекта читается своим потоком и раздаётся владельцам частей
//! (`Files`, `Texts`); запись окна и сеанса - по сроку после действий, при смене проекта и
//! выходе, текст сеанса - части владельцев по вопросу `Keep` в порядке `Session`, поток записи по
//! одному; окно при запуске встаёт прежним; недавние проекты, меню проекта, выбор папки; копия
//! открытых текстов и их правок.

use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use winit::{dpi::PhysicalSize, window::WindowAttributes};

use pepe_ui::keys::Act;

use crate::app::ask::{Never, PartAnswer, Pending, Ticket};
use crate::app::{Answer, Cx, Fact, Fx, Keep, Part, Reply, WindowOp};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::panes::msg::PanesMsg;
use crate::editor::texts::msg::{TextsMsg, TextsResume};
use crate::editor::{Panes, Texts};
use crate::files::{Files, msg::FilesMsg};
use crate::infra::util::{STATE, read_regular};
use crate::layout::{Layout, msg::LayoutMsg};
use crate::session::msg::{Resume, SessionMsg};
use crate::text::Phrase;
use pepe_lib::session::places::Placement;
use pepe_lib::session::places::place_entry;

/// Запись окна и сеанса - не раньше этого после прошлой, если были действия.
const KEEP: Duration = Duration::from_secs(2);

/// Кодировки вкладок из текста сеанса `text`: строки `encoding <имя с _ вместо пробела> <путь>`.
fn encodings(text: &[u8]) -> HashMap<PathBuf, pepe_core::Encoding> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"encoding ")?;
            let at = line.iter().position(|&byte| byte == b' ')?;
            let name = std::str::from_utf8(&line[..at]).ok()?.replace('_', " ");
            let path = PathBuf::from(crate::platform::os_str(&line[at + 1..]));

            Some((path, pepe_core::Encoding::named(&name)?))
        })
        .collect()
}

/// Перенос строк вкладок из текста сеанса `text`: строки `wrap on <путь>` и `wrap off <путь>`.
fn wraps(text: &[u8]) -> Vec<(PathBuf, bool)> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"wrap ")?;
            let (on, path) = match line.strip_prefix(b"on ") {
                Some(path) => (true, path),
                None => (false, line.strip_prefix(b"off ")?),
            };

            Some((PathBuf::from(crate::platform::os_str(path)), on))
        })
        .collect()
}

/// Имя файла сеанса проекта `root`: путь с `%` вместо `/`. Длинное имя укорачивается и
/// дополняется хешем пути: имя файла не длиннее 255 байт.
pub(crate) fn session_name(root: &Path) -> OsString {
    let bytes: Vec<u8> = (crate::platform::bytes(root.as_os_str()).iter())
        .map(|&byte| if byte == b'/' { b'%' } else { byte })
        .collect();
    if bytes.len() <= 200 {
        return crate::platform::os_string(bytes);
    }
    let hash = crate::infra::dirs::stable_hash(crate::platform::bytes(root.as_os_str()));
    let mut name = bytes[bytes.len() - 180..].to_vec();
    name.extend(format!("-{hash:016x}").into_bytes());

    crate::platform::os_string(name)
}

/// Прошлый сеанс проекта `root` из текста его файла; файлы, которых с прошлого сеанса не стало,
/// не открываются.
pub(crate) fn resume(root: PathBuf, text: &[u8]) -> Resume {
    let of = |kind: &str| {
        let paths = (text.split(|&byte| byte == b'\n'))
            .filter_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

        paths
            .map(|path| PathBuf::from(crate::platform::os_str(path)))
            .collect::<Vec<_>>()
    };
    // Файл, которого с прошлого сеанса не стало, не открывается.
    let exist = |kind| of(kind).into_iter().filter(|path| path.is_file()).collect();
    let share = (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| std::str::from_utf8(line.strip_prefix(b"share ")?).ok())
        .find_map(|share| share.trim().parse().ok());
    let hidden = text
        .split(|&byte| byte == b'\n')
        .any(|line| line == b"hidden");
    let encodings = encodings(text);
    let wraps = wraps(text);
    let places = pepe_lib::session::places::places(text);

    Resume {
        root,
        dirs: of("dir"),
        tabs: exist("tab"),
        sides: exist("side"),
        shown: of("shown").pop(),
        other: of("other").pop(),
        share,
        hidden,
        encodings,
        wraps,
        places,
    }
}

/// Записанные файлы окна и сеанса с текстом; в сводке - только пути: текст несёт пути проекта
/// байтами.
#[derive(Default, PartialEq)]
struct Written(Vec<(PathBuf, Vec<u8>)>);

impl std::fmt::Debug for Written {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(path, _)| path))
            .finish()
    }
}

/// Сеанс: чтение и запись сохранённого, недавние проекты и выбор проекта.
#[derive(Debug)]
pub(crate) struct Session {
    /// Окно просмотра ветки: сеанс проекта не читается и не пишется.
    pub(super) review: bool,
    /// Прошлый сеанс проекта прочитан: нынешний можно записывать поверх.
    pub(super) session_read: bool,
    /// Последнее записанное окно и сеанс (файл и текст).
    written: Written,
    /// Время прошлой записи; `None` - действий ещё не было.
    checked_at: Option<Instant>,
    /// С прошлой записи были действия: окно или сеанс могли измениться.
    touched: bool,
    /// Вопросы частей сеанса: билет - место части в записи.
    parts: Pending<usize>,
    /// Запись, которая ждёт части.
    keeping: Option<Keeping>,
    /// Идёт поток записи окна и сеанса.
    writing: bool,
    /// Запись, которая ждёт конца идущей.
    queued: Option<Written>,
    /// Окно закроется, когда ждущая запись уйдёт в поток.
    exiting: bool,
    /// Недавние проекты на стартовом экране: каталог и его подпись.
    pub(super) recent: Vec<(PathBuf, String)>,
    /// Выбранная строка стартового экрана: ноль - "Открыть папку", дальше недавние проекты.
    pub(super) picked: usize,
    /// Показан диалог выбора папки: второй не открывается.
    pub(super) choosing: bool,
    /// Правки списка недавних, ждущие потока, и идёт ли он.
    pub(super) recent_queue: Vec<crate::session::Recent>,
    pub(super) recent_writing: bool,
    /// Каталог состояния: окно, сеансы, недавние проекты, аварийное сохранение.
    pub(super) state: Option<PathBuf>,
    /// Места закрытых файлов проекта, давние - первыми.
    pub(super) places: Vec<(PathBuf, Placement)>,
    /// Корень открытого проекта; пустой - проекта нет.
    pub(super) root: PathBuf,
    /// Проект закрывается: места закрытых файлов не пишутся до открытия следующего.
    leaving: bool,
    /// Открытые тексты и есть ли в них правки (копия фактов `Texts`).
    pub(super) dirty: HashMap<PathBuf, bool>,
    /// Открытые меню проекта и недавнего по билету.
    pub(super) asked: Pending<crate::session::menu::Asked>,
}

impl Session {
    /// Сеанс с каталогом состояния `state` (`None` - состояние не пишется и не читается);
    /// `review` - окно просмотра ветки.
    pub(crate) fn new(state: Option<PathBuf>, review: bool) -> Self {
        Self {
            review,
            session_read: false,
            written: Written::default(),
            checked_at: None,
            touched: false,
            parts: Pending::default(),
            keeping: None,
            writing: false,
            queued: None,
            exiting: false,
            recent: Vec::new(),
            picked: 0,
            choosing: false,
            recent_queue: Vec::new(),
            recent_writing: false,
            state,
            places: Vec::new(),
            root: PathBuf::new(),
            leaving: false,
            dirty: HashMap::new(),
            asked: Pending::default(),
        }
    }
}

impl Session {
    /// Проект `root` открывается в этом окне: с несохранёнными правками - отказ с подсказкой
    /// сохранить; без них сеанс прежнего пишется сразу, затем `Files` открывает новый.
    pub(super) fn switch(&mut self, root: PathBuf, cx: &Cx, fx: &mut Fx<Session>) {
        if self.dirty.values().any(|&dirty| dirty) {
            let save = cx.measure.key(Act::FileSave);
            return fx.to(NoticeMsg::Show(
                Phrase::SaveBeforeProject(&save).to_string(),
            ));
        }
        self.keep(After::Leave(root), cx, fx);
    }

    /// Прочитан прошлый сеанс: о прежнем корне - отброшен; места закрытых файлов - свои,
    /// каталоги и панель - `Files`, вкладки - `Texts`.
    fn read(&mut self, resume: Resume, fx: &mut Fx<Session>) {
        if resume.root != self.root {
            return;
        }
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
            ..
        } = resume;
        self.session_read = true;
        self.resume_places(places);
        fx.to(FilesMsg::Resume { dirs, hidden });
        fx.to(TextsMsg::Resume(TextsResume {
            tabs,
            sides,
            shown,
            other,
            share,
            encodings,
            wraps,
        }));
    }

    /// Недавние проекты: каталог и его подпись.
    pub(crate) fn recent(&self) -> &[(PathBuf, String)] {
        &self.recent
    }

    /// Выбранная строка стартового экрана: ноль - "Открыть папку", дальше недавние проекты.
    pub(crate) fn picked(&self) -> usize {
        self.picked
    }
}

/// Окно встаёт таким, каким его закрыли: развёрнутым либо прежнего размера.
pub(crate) fn kept_window(attributes: WindowAttributes) -> WindowAttributes {
    let kept = crate::platform::state()
        .and_then(|state| read_regular(&state.join("window"), STATE).ok())
        .map(|kept| String::from_utf8_lossy(&kept).into_owned());
    let size = kept.as_deref().and_then(|kept| {
        let (width, height) = kept.trim().split_once(' ')?;

        Some(PhysicalSize::new(
            width.parse::<u32>().ok()?,
            height.parse::<u32>().ok()?,
        ))
    });
    match (kept.as_deref().map(str::trim), size) {
        (Some("maximized"), _) => attributes.with_maximized(true),
        (_, Some(size)) => attributes.with_inner_size(size),
        _ => attributes,
    }
}

/// Поток записи окна и сеанса в трассе.
const KEEP_THREAD: &str = "запись сеанса";

/// Что после записи окна и сеанса.
#[derive(Debug)]
enum After {
    /// Ничего: срок после действий.
    Later,
    /// Окно закрывается.
    Exit,
    /// Открывается проект с этим корнем.
    Leave(PathBuf),
}

/// Запись, которая ждёт части сеанса: что после неё, полученные части по порядку вопросов,
/// сколько ещё ждать; `whole` - ни один владелец части не сброшен.
#[derive(Debug)]
struct Keeping {
    after: After,
    parts: [Vec<u8>; 4],
    left: usize,
    whole: bool,
}

impl Session {
    /// Действие пользователя: окно или сеанс могли измениться - запись не раньше `KEEP` после
    /// прошлой.
    fn touch(&mut self, cx: &Cx) {
        self.touched = true;
        self.checked_at.get_or_insert(cx.now);
    }

    /// Срок записи после действий.
    fn keep_due(&self) -> Option<std::time::Instant> {
        self.checked_at.filter(|_| self.touched).map(|at| at + KEEP)
    }

    /// Пора писать: сеанс готов - вопросы частей владельцам, иначе только окно и сразу `after`.
    fn keep(&mut self, after: After, cx: &Cx, fx: &mut Fx<Self>) {
        (self.checked_at, self.touched) = (Some(cx.now), false);
        if !self.ready() {
            return self.finish(after, None, cx, fx);
        }
        let (texts, asker) = fx.ask::<Texts>();
        fx.to(TextsMsg::Keep { asker });
        let (panes, asker) = fx.ask::<Panes>();
        fx.to(PanesMsg::Keep { asker });
        let (files, asker) = fx.ask::<Files>();
        fx.to(FilesMsg::Keep { asker });
        let (layout, asker) = fx.ask::<Layout>();
        fx.to(LayoutMsg::Keep { asker });
        for (slot, ticket) in [texts, panes, files, layout].into_iter().enumerate() {
            self.parts.wait(ticket, slot);
        }
        self.keeping = Some(Keeping {
            after,
            parts: Default::default(),
            left: 4,
            whole: true,
        });
    }

    /// Сеанс проекта можно записать: проект открыт, окно не просмотр ветки, прошлый сеанс
    /// прочитан (иначе его затёрло бы пустым).
    fn ready(&self) -> bool {
        !self.root.as_os_str().is_empty() && !self.review && self.session_read
    }
}

impl Session {
    /// Часть сеанса от владельца по билету `ticket`; последняя - запись.
    fn part(&mut self, ticket: Ticket, answer: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let (Answer::Texts(part)
        | Answer::Panes(part)
        | Answer::Files(part)
        | Answer::Layout(part)) = answer
        else {
            return;
        };
        let PartAnswer::Part(text) = *part;
        let (Some(slot), Some(keeping)) = (self.parts.take(ticket), self.keeping.as_mut()) else {
            return;
        };
        keeping.parts[slot] = text;
        keeping.left -= 1;
        self.parts_done(cx, fx);
    }

    /// Владелец части `part` сброшен: его части не будет, сеанс этой записи не пишется.
    fn part_lost(&mut self, part: Part, cx: &Cx, fx: &mut Fx<Self>) {
        if !self.parts.waits_on(part) {
            return;
        }
        self.parts.forget(part);
        if let Some(keeping) = &mut self.keeping {
            (keeping.left, keeping.whole) = (keeping.left - 1, false);
        }
        self.parts_done(cx, fx);
    }

    /// Частей больше не ждать: запись.
    fn parts_done(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(keeping) = self.keeping.take_if(|keeping| keeping.left == 0) else {
            return;
        };
        let Keeping {
            after,
            parts: [texts, panes, files, layout],
            whole,
            ..
        } = keeping;
        let mut text = Vec::new();
        for part in [files, panes, layout, self.closed_places(), texts] {
            text.extend(part);
        }
        self.finish(after, whole.then_some(text), cx, fx);
    }

    /// Места закрытых файлов: давние - первыми, до мест открытых.
    fn closed_places(&self) -> Vec<u8> {
        (self.places.iter())
            .filter(|(path, _)| !self.dirty.contains_key(path))
            .flat_map(|(path, placement)| place_entry(path, placement))
            .collect()
    }

    /// Окно (`Cx.screen`; окна нет - ничего) и сеанс `session` - в поток записи, затем
    /// `after`.
    fn finish(&mut self, after: After, session: Option<Vec<u8>>, cx: &Cx, fx: &mut Fx<Self>) {
        let screen = cx.screen;
        let window = (screen.width > 0).then(|| match screen.maximized {
            true => b"maximized".to_vec(),
            false => format!("{} {}", screen.width, screen.height).into_bytes(),
        });
        if let Some(state) = self.state.clone() {
            let file = state.join("sessions").join(session_name(&self.root));
            let session = session.map(|text| (file, text));
            let window = window.map(|text| (state.join("window"), text));
            self.write(window.into_iter().chain(session).collect(), fx);
        }
        match after {
            After::Later => {}
            After::Exit if self.queued.is_some() => self.exiting = true,
            After::Exit => fx.window(WindowOp::Exit),
            After::Leave(root) => fx.to(FilesMsg::OpenProject(root)),
        }
    }

    /// Файлы `files` в поток записи, если они изменились; идёт прошлая запись - после неё.
    fn write(&mut self, files: Vec<(PathBuf, Vec<u8>)>, fx: &mut Fx<Self>) {
        if files == self.written.0 {
            return;
        }
        self.written.0.clone_from(&files);
        match self.writing {
            true => self.queued = Some(Written(files)),
            false => self.spawn_write(files, fx),
        }
    }

    fn spawn_write(&mut self, files: Vec<(PathBuf, Vec<u8>)>, fx: &mut Fx<Self>) {
        self.writing = true;
        let job = move |reply: Reply<Session>| {
            for (file, text) in files {
                // Ошибка записи работе не мешает: окно и проект откроются как впервые.
                let _ = file
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| {
                        pepe_lib::files::disk::save::replace(&file, |writer| {
                            std::io::Write::write_all(writer, &text)
                        })
                    });
            }
            reply.last(SessionMsg::Kept);
        };
        fx.stream(KEEP_THREAD, job, SessionMsg::Kept, Keep::JoinOnExit);
    }

    /// Поток записи кончил: следующая запись; окно ждало её, чтобы закрыться, - закрывается.
    fn kept(&mut self, fx: &mut Fx<Self>) {
        self.writing = false;
        if let Some(Written(files)) = self.queued.take() {
            self.spawn_write(files, fx);
        }
        if std::mem::take(&mut self.exiting) {
            fx.window(WindowOp::Exit);
        }
    }
}

/// Имя срока в трассе.
const KEEP_DEADLINE: &str = "запись сеанса";

impl crate::app::Component for Session {
    const PART: crate::app::Part = crate::app::Part::Session;
    type Msg = SessionMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            SessionMsg::ProjectMenu { at } => self.project_menu(at, cx, fx),
            SessionMsg::RecentMenu { index, at } => self.recent_menu(index, at, cx, fx),
            SessionMsg::Answered(ticket, answer @ Answer::Popup(_)) => {
                self.answered(ticket, answer, cx, fx)
            }
            SessionMsg::Answered(ticket, answer) => self.part(ticket, answer, cx, fx),
            SessionMsg::Exit => self.keep(After::Exit, cx, fx),
            SessionMsg::Read(resume) => self.read(*resume, fx),
            SessionMsg::Kept => self.kept(fx),
            SessionMsg::RecentKept => self.recent_kept(fx),
            msg => self.receive(msg, cx, fx),
        }
    }

    /// Действие - запись не раньше `KEEP`; место закрытого текста помнится и встаёт при его
    /// следующем открытии; правки открытых текстов - для отказа сменить проект; проект закрыт -
    /// корня и мест нет, сеанс не прочитан; открыт - недавние, сохранённое после сбоя, прошлый
    /// сеанс; сброшенный владелец части сеанса - запись без сеанса.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Acted { .. } => self.touch(cx),
            Fact::Opened(doc) | Fact::Edited { doc, .. } => {
                self.dirty.insert(doc.path.clone(), doc.dirty);
            }
            Fact::Saved { path, clean, .. } => {
                self.dirty.insert(path.clone(), !clean);
            }
            Fact::Resynced(state) => {
                let docs = state.docs.iter();
                self.dirty = docs.map(|doc| (doc.path.clone(), doc.dirty)).collect();
            }
            Fact::Moved(old, new) => {
                self.dirty.retain(|path, _| !path.starts_with(old));
                self.places_moved(old, new);
            }
            Fact::ProjectClosing => {
                (self.root, self.leaving, self.session_read) = (PathBuf::new(), true, false);
                self.forget_places();
            }
            Fact::ProjectOpened(root) => {
                self.leaving = false;
                self.opened(root, fx);
            }
            Fact::Reset(part) => {
                self.asked.forget(*part);
                self.part_lost(*part, cx, fx);
            }
            _ => {}
        }
        match fact {
            Fact::Opened(doc) => {
                if let Some(placement) = self.placement(&doc.path) {
                    fx.to(TextsMsg::Place {
                        path: doc.path.clone(),
                        revision: doc.revision,
                        placement: placement.clone(),
                    });
                }
            }
            Fact::Closed {
                path, placement, ..
            } => {
                self.dirty.remove(path);
                if !self.leaving {
                    self.remember(path, placement.clone());
                }
            }
            // Записанное без правок после снимка: сохранённое после сбоя больше не нужно.
            Fact::Saved {
                path, clean: true, ..
            } => {
                let saved = crate::session::msg::Rescue::Saved(vec![path.clone()]);
                self.rescued(saved, fx);
            }
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part) || self.parts.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Запись после действий.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.keep_due().map(|at| (at, KEEP_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.keep(After::Later, cx, fx);
    }

    /// Вопросы меню и частей забыты; идущий поток записи ответит сам.
    fn reset_after_panic(&mut self) {
        (self.asked, self.parts) = (Pending::default(), Pending::default());
        (self.keeping, self.exiting) = (None, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Component;
    use crate::app::harness::{Harness, Part, Scene, Source, Step, scenario};
    use crate::editor::texts::msg::{On, ScrollAfter};
    use crate::layout::{Layout, msg::LayoutMsg};

    /// Срок записи: без действий его нет, действие ставит его через `KEEP`, запись его снимает.
    #[test]
    fn idle_window_sets_no_write_deadline() {
        let steps = |h: &mut Harness| {
            let due = |h: &Harness| h.view::<Session>().next_deadline().is_some();
            assert!(!due(h));
            h.key("F9");
            assert!(due(h));
            h.advance(KEEP);
            assert!(!due(h));
            assert!(h.jobs().iter().any(|job| job.name == "запись сеанса"));
        };
        scenario!(Session, scene: |s: Scene| s.project(&[("a.txt", "а")]), steps: steps);
    }

    /// Спрятанная панель файлов помнится сеансом и прячется снова при его чтении.
    #[test]
    fn hidden_panel_is_kept_in_the_session_and_comes_back() {
        let steps = |h: &mut Harness| {
            let hidden = |text: String| text.lines().any(|line| line == "hidden");
            h.send(Part::Mouse, LayoutMsg::FlipPanel);
            assert!(hidden(h.kept()));
            h.send(Part::Mouse, LayoutMsg::FlipPanel);
            assert!(!hidden(h.kept()));
        };
        scenario!(Session, scene: |s: Scene| s.project(&[("a.txt", "а")]), steps: steps);
        let read = |h: &mut Harness| assert_eq!(h.view::<Layout>().split().panel, 0.0);
        let scene = |s: Scene| s.project(&[("a.txt", "а")]).session("hidden\n");
        scenario!(Session, scene: scene, steps: read);
    }

    #[test]
    fn session_keeps_encodings_of_tabs_not_in_utf8() {
        let text = pepe_lib::files::disk::encodings::tests::SAMPLE;
        let marked = pepe_core::Encoding::named("UTF-8 BOM").unwrap();
        let cp1251 = pepe_core::Encoding::named("windows-1251").unwrap();
        let scene = |s: Scene| {
            s.project(&[("a b.txt", text), ("d.txt", text)])
                .open("a b.txt")
                .open("d.txt")
        };
        let steps = |h: &mut Harness| {
            let encode =
                |path: PathBuf, revision, encoding| crate::editor::texts::msg::TextsMsg::Apply {
                    on: On::At { path, revision },
                    command: pepe_core::Command::Encode(encoding),
                    scroll: ScrollAfter::Stay,
                };
            for (name, encoding) in [("a b.txt", marked), ("d.txt", cp1251)] {
                let path = h.path(name);
                let texts = h.view::<crate::editor::Texts>();
                let revision = texts[path.as_path()].buffer().revision();
                h.send(Part::Keymap, encode(path, revision, encoding));
            }
            let wanted = HashMap::from([(h.path("a b.txt"), marked), (h.path("d.txt"), cp1251)]);
            assert_eq!(encodings(h.kept().as_bytes()), wanted);
        };
        scenario!(Session, scene: scene, steps: steps);
    }

    #[test]
    fn toggled_wrap_is_kept_in_the_session_and_comes_back_with_it() {
        let scene = |s: Scene| s.project(&[("kept wrap.txt", "x")]).open("kept wrap.txt");
        let steps = |h: &mut Harness| {
            let path = h.path("kept wrap.txt");
            h.key("Alt+Z");
            assert_eq!(wraps(h.kept().as_bytes()), [(path.clone(), true)]);
            h.key("Alt+Z");
            assert_eq!(wraps(h.kept().as_bytes()), [(path, false)]);
        };
        scenario!(Session, scene: scene, steps: steps);
        // Перенос из сеанса: включённый - включён, выключенный не включает и настройка.
        for (kept, default, wrapped) in [("on", false, true), ("off", true, false)] {
            let session =
                format!("tab <проект>/kept wrap.txt\nwrap {kept} <проект>/kept wrap.txt\n");
            let scene = |s: Scene| s.project(&[("kept wrap.txt", "x")]).session(&session);
            let read = |h: &mut Harness| {
                let path = h.path("kept wrap.txt");
                assert_eq!(
                    h.view::<crate::editor::Texts>().wraps(&path, default),
                    wrapped
                );
            };
            scenario!(Session, scene: scene, steps: read);
        }
    }

    /// `Session` упал на прочитанном сеансе: вкладки прошлого сеанса не открылись, сеанс не
    /// прочитан - запись по сроку пишет только окно, файл прошлого сеанса цел; повтор
    /// `ProjectOpened` чтения заново не запускает.
    #[test]
    fn reset_after_panic_on_read_keeps_the_previous_session_file() {
        let scene =
            |s: Scene| (s.project(&[("a.txt", "а")]).unopened()).session("tab <проект>/a.txt\n");
        let fall = |h: &mut Harness| {
            let root = h.path("a.txt").parent().expect("корень").to_owned();
            h.send(Source::Loop, FilesMsg::OpenProject(root));
            h.panic_in(Part::Session, Step::Msg("Read"));
            h.run(Part::Session, "чтение сеанса");
            assert!(!h.jobs().iter().any(|job| job.name == "чтение сеанса"));
            h.key("F9");
            h.advance(KEEP);
            h.run(Part::Session, "запись сеанса");
        };
        let h = scenario!(Session, scene: scene, steps: fall);
        assert!(h.view::<crate::editor::Panes>().tabs().is_empty());
        assert!(h.state("window").is_file());
        let sessions = std::fs::read_dir(h.state("sessions")).expect("сеансы");
        let kept: Vec<String> = (sessions.flatten())
            .map(|file| std::fs::read_to_string(file.path()).expect("сеанс"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].starts_with("tab ") && kept[0].ends_with("/a.txt\n"));
        h.copies_agree();
    }

    #[test]
    fn session_name_keeps_short_paths_and_hashes_long_ones() {
        assert_eq!(session_name(Path::new("/home/a/p")), "%home%a%p");
        let deep = PathBuf::from(format!("/{}", "каталог/".repeat(40)));
        let name = session_name(&deep);
        assert!(name.len() <= 255, "{}", name.len());
        assert_ne!(name, session_name(&deep.join("x")));
    }
}
