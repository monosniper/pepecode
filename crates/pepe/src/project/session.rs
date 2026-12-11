//! Сеанс: запись размера окна и сеанса проекта, чтение прошлого сеанса и раскрытие его каталогов
//! и вкладок.

use crate::app::ask::{Never, Pending};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use winit::{dpi::PhysicalSize, window::WindowAttributes};

use pepe_ui::keys::Act;

use crate::app::{Cx, Fx};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::texts::msg::TextsMsg;
use crate::files::msg::FilesMsg;
use crate::infra::util::{STATE, read_regular};
use crate::project::places::Placement;
use crate::text::Phrase;

/// Как часто редактор записывает размер окна и сеанс проекта, если они менялись.
pub(crate) const KEEP: Duration = Duration::from_secs(2);

/// Когда записать окно и сеанс.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SaveTiming {
    /// Не чаще раза в `KEEP`.
    Later,
    /// Сразу: сменился проект.
    Now,
    /// Сразу и дождаться записи: выход.
    Exit,
}

/// Строка сеанса `<kind> <путь>`; путь пишется байтами, путь с переводом строки разбил бы файл
/// и не пишется.
pub(crate) fn entry(kind: &str, path: &Path) -> Vec<u8> {
    let bytes = crate::platform::bytes(path.as_os_str());
    let mut line = Vec::new();
    if !bytes.contains(&b'\n') {
        line.extend(kind.as_bytes());
        line.push(b' ');
        line.extend(bytes);
        line.push(b'\n');
    }

    line
}

/// Кодировки вкладок из текста сеанса `text`: строки `encoding <имя с _ вместо пробела> <путь>`.
pub(crate) fn encodings(text: &[u8]) -> HashMap<PathBuf, pepe_core::Encoding> {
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
pub(crate) fn wraps(text: &[u8]) -> Vec<(PathBuf, bool)> {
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

/// Прочитанный сеанс проекта.
pub struct Resume {
    /// Раскрытые каталоги.
    pub(crate) dirs: Vec<PathBuf>,
    /// Вкладки левой (при одной панели - единственной) и правой панели.
    pub(crate) tabs: Vec<PathBuf>,
    pub(crate) sides: Vec<PathBuf>,
    /// Показанная вкладка и показанная в другой панели.
    pub(crate) shown: Option<PathBuf>,
    pub(crate) other: Option<PathBuf>,
    /// Доля левой панели.
    pub(crate) share: Option<f32>,
    /// Панель файлов спрятана в полоску.
    pub(crate) hidden: bool,
    /// Кодировки вкладок.
    pub(crate) encodings: HashMap<PathBuf, pepe_core::Encoding>,
    /// Перенос строк вкладок, у которых его переключали.
    pub(crate) wraps: Vec<(PathBuf, bool)>,
    /// Места вкладок и закрытых файлов, давние - первыми.
    pub(crate) places: Vec<(PathBuf, Placement)>,
}

/// Прошлый сеанс проекта из текста его файла; файлы, которых с прошлого сеанса не стало, не
/// открываются.
pub(crate) fn resume(text: &[u8]) -> Resume {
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
    let places = crate::project::places::places(text);

    Resume {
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
    /// Прошлый сеанс проекта прочитан: нынешний можно записывать поверх.
    pub(super) session_read: bool,
    /// Последнее записанное состояние окна и сеанса (файл и текст) и время проверки.
    written: Written,
    pub(super) checked_at: Instant,
    /// Проверка состояния отложена: с прошлой прошло слишком мало времени.
    pub(super) keep_due: bool,
    /// С прошлой проверки были события, кроме кадра: окно или сеанс могли измениться.
    pub(super) touched: bool,
    /// Недавние проекты на стартовом экране: каталог и его подпись.
    pub(super) recent: Vec<(PathBuf, String)>,
    /// Выбранная строка стартового экрана: ноль - "Открыть папку", дальше недавние проекты.
    pub(super) picked: usize,
    /// Показан диалог выбора папки: второй не открывается.
    pub(super) choosing: bool,
    /// Поток последней записи окна, сеанса и недавних проектов.
    pub(super) writer: Option<thread::JoinHandle<()>>,
    /// Каталог состояния: окно, сеансы, недавние проекты, аварийное сохранение.
    pub(super) state: Option<PathBuf>,
    /// Места закрытых файлов проекта, давние - первыми.
    pub(super) places: Vec<(PathBuf, Placement)>,
    /// Корень открытого проекта; пустой - проекта нет.
    pub(super) root: PathBuf,
    /// Проект закрывается: места закрытых файлов не пишутся до открытия следующего.
    leaving: bool,
    /// Открытые тексты и есть ли в них правки (копия фактов `Texts`).
    dirty: HashMap<PathBuf, bool>,
    /// Открытые меню проекта и недавнего по билету.
    pub(super) asked: Pending<crate::project::menu::Asked>,
}

impl Session {
    /// Сеанс с каталогом состояния `state` (`None` - состояние не пишется и не читается).
    pub(crate) fn new(state: Option<PathBuf>) -> Self {
        Self {
            session_read: false,
            written: Written::default(),
            checked_at: Instant::now(),
            keep_due: false,
            touched: false,
            recent: Vec::new(),
            picked: 0,
            choosing: false,
            writer: None,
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
        keep(SaveTiming::Now, fx);
        fx.to(FilesMsg::OpenProject(root));
    }
}

impl Session {
    /// Прошлый сеанс проекта прочитан (`read`) или его ещё ждут.
    pub(crate) fn set_read(&mut self, read: bool) {
        self.session_read = read;
    }

    /// Прошлый сеанс проекта прочитан: нынешний можно записывать.
    pub(crate) fn is_read(&self) -> bool {
        self.session_read
    }

    /// Пора ли записать окно и сеанс: сразу (`now`) или не чаще раза в `KEEP`, и только после
    /// событий; иначе проверка откладывается.
    pub(crate) fn keep_now(&mut self, now: bool) -> bool {
        self.keep_due = !now && self.touched && self.checked_at.elapsed() < KEEP;
        if self.keep_due || (!now && !self.touched) {
            return false;
        }
        (self.checked_at, self.touched) = (std::time::Instant::now(), false);

        true
    }

    /// Пишет в каталог состояния окно `window` и сеанс проекта `session` фоновым потоком, если
    /// они изменились; записи идут друг за другом. `wait` - дождаться записи (выход).
    pub(crate) fn write(&mut self, window: Option<Vec<u8>>, session: Option<Vec<u8>>, wait: bool) {
        let Some(state) = self.state.clone() else {
            return;
        };
        let file = state.join("sessions").join(session_name(&self.root));
        let session = session.map(|text| (file, text));
        let window = window.map(|text| (state.join("window"), text));
        let files: Vec<(PathBuf, Vec<u8>)> = window.into_iter().chain(session).collect();
        if files != self.written.0 {
            self.written.0.clone_from(&files);
            let previous = self.writer.take();
            self.writer = Some(crate::infra::guard::spawn(KEEP_DEADLINE, move || {
                if let Some(previous) = previous {
                    let _ = previous.join();
                }
                for (file, text) in files {
                    // Ошибка записи работе не мешает: окно и проект откроются как впервые.
                    let _ = file
                        .parent()
                        .map_or(Ok(()), std::fs::create_dir_all)
                        .and_then(|()| {
                            crate::files::disk::save::replace(&file, |writer| {
                                std::io::Write::write_all(writer, &text)
                            })
                        });
                }
            }));
        }
        if wait && let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }

    /// Были события, кроме кадра: окно или сеанс могли измениться.
    pub(crate) fn touch(&mut self) {
        self.touched = true;
    }

    /// Срок отложенной проверки состояния окна и сеанса.
    fn keep_due(&self) -> Option<Instant> {
        self.keep_due.then(|| self.checked_at + KEEP)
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

/// Имя срока в трассе.
const KEEP_DEADLINE: &str = "запись сеанса";

/// Окно и сеанс пишутся сразу: `Now` - смена проекта, `Exit` - выход, окно закрывается.
fn keep(when: SaveTiming, fx: &mut Fx<Session>) {
    // мост: Т14б
    fx.legacy("запись сеанса", move |app| app.keep(when));
}

impl crate::app::Component for Session {
    const PART: crate::app::Part = crate::app::Part::Session;
    type Msg = crate::project::welcome::Project;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, cx: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        use crate::project::welcome::Project;
        match msg {
            Project::Menu { at } => self.project_menu(at, cx, fx),
            Project::RecentMenu { index, at } => self.recent_menu(index, at, cx, fx),
            Project::Answered(ticket, answer) => self.answered(ticket, answer, cx, fx),
            Project::Exit => keep(SaveTiming::Exit, fx),
            msg => self.receive(msg, cx, fx),
        }
    }

    /// Место закрытого текста помнится и встаёт при его следующем открытии; правки открытых
    /// текстов - для отказа сменить проект; проект закрыт - корня и мест нет, сеанс не прочитан;
    /// открыт - недавние, сохранённое после сбоя, прошлый сеанс.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        fx: &mut crate::app::Fx<Self>,
    ) {
        use crate::app::Fact;
        match fact {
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
            Fact::ProjectClosing => {
                (self.root, self.leaving, self.session_read) = (PathBuf::new(), true, false);
                self.forget_places();
            }
            Fact::ProjectOpened(root) => {
                self.leaving = false;
                self.opened(root, fx);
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
                let saved = crate::project::rescue::Rescue::Saved(vec![path.clone()]);
                self.rescued(saved, fx);
            }
            Fact::Reset(part) => self.asked.forget(*part),
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part)
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Отложенная проверка состояния окна и сеанса.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.keep_due().map(|at| (at, KEEP_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.keep_due = false;
        fx.push(crate::app::Effect::Keep);
    }

    fn reset_after_panic(&mut self) {
        self.keep_due = false;
        self.asked = Pending::default();
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::app::App;
    use crate::layout::{msg::LayoutMsg, view::PANEL_WIDTH};
    use crate::paint;

    #[test]
    fn idle_window_sets_no_delayed_session_check() {
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.session.checked_at = Instant::now();
        app.keep(SaveTiming::Later);
        assert!(!app.parts.session.keep_due);
        app.parts.session.touched = true;
        app.keep(SaveTiming::Later);
        assert!(app.parts.session.keep_due && app.parts.session.touched);
        app.parts.session.checked_at -= KEEP;
        app.keep(SaveTiming::Later);
        assert!(!app.parts.session.keep_due && !app.parts.session.touched);
    }

    #[test]
    fn hidden_panel_comes_back_from_the_rail_and_the_session_keeps_it_hidden() {
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.files.open_project(PathBuf::from("/p"));
        app.send(LayoutMsg::ShowPanel);
        app.parts.session.session_read = true;
        let hidden = |app: &App| {
            let text = app.session_state().expect("сеанс проекта");
            text.split(|&byte| byte == b'\n')
                .any(|line| line == b"hidden")
        };
        assert!(!hidden(&app));
        // "−" в шапке прячет панель, кнопка на полоске возвращает её прежней ширины.
        app.parts
            .mouse
            .set_hot(paint::Target::Head(paint::HeadSpot::Hide));
        app.toggling(App::pick);
        let panel = |app: &App| (app.parts.layout.split().panel, app.parts.layout.restore());
        assert_eq!(panel(&app), (0.0, PANEL_WIDTH));
        assert!(hidden(&app) && !app.parts.panes.browsing());
        app.parts.mouse.set_hot(paint::Target::Rail);
        app.toggling(App::pick);
        assert_eq!(panel(&app).0, PANEL_WIDTH);
        assert!(!hidden(&app) && app.parts.panes.browsing());
        // Сеанс, где панель была спрятана, прячет её снова.
        app.resume(Resume {
            dirs: Vec::new(),
            tabs: Vec::new(),
            sides: Vec::new(),
            shown: None,
            other: None,
            share: None,
            hidden: true,
            encodings: Default::default(),
            wraps: Vec::new(),
            places: Vec::new(),
        });
        assert_eq!(panel(&app), (0.0, PANEL_WIDTH));
    }

    #[test]
    fn session_keeps_encodings_of_tabs_not_in_utf8() {
        let text = crate::files::disk::encodings::tests::SAMPLE;
        let marked = pepe_core::Encoding::named("UTF-8 BOM").unwrap();
        let cp1251 = pepe_core::Encoding::named("windows-1251").unwrap();
        let (mut app, _events) = crate::app::tests::with_tab("a b.txt", text);
        app.parts
            .texts
            .apply(app.parts.panes.get(0), pepe_core::Command::Encode(marked));
        let other = crate::files::disk::encodings::tests::encoded(text, cp1251);
        let dir = crate::infra::util::TempDir::new("session-encodings");
        std::fs::write(dir.join("d.txt"), other).unwrap();
        let opened = pepe_core::Buffer::open(&dir.join("d.txt")).unwrap();
        crate::app::tests::add_tab(&mut app, pepe_core::Editor::new(opened));
        app.parts.files.open_project(PathBuf::from("/p"));
        app.parts.session.session_read = true;
        let kept = app.session_state().expect("сеанс проекта");
        let paths = |index: usize| app.parts.panes[index].to_owned();
        let read = encodings(&kept);
        let wanted = HashMap::from([(paths(0), marked), (paths(1), cp1251)]);
        assert_eq!(read, wanted);
    }

    #[test]
    fn toggled_wrap_is_kept_in_the_session_and_comes_back_with_it() {
        let (mut app, _events) = crate::app::tests::with_tab("kept wrap.txt", "x");
        app.parts.files.open_project(PathBuf::from("/p"));
        app.parts.session.session_read = true;
        crate::app::tests::press(&mut app, "Alt+Z");
        let kept = app.session_state().expect("сеанс проекта");
        let path = app.parts.panes[0].to_owned();
        let read = wraps(&kept);
        assert_eq!(read, [(path.clone(), true)]);
        crate::app::tests::press(&mut app, "Alt+Z");
        app.parts.texts.resume_wraps(read);
        assert!(crate::frame::derive::wrapped(&app.parts));
        // Выключенный у вкладки перенос не включает и настройка.
        crate::app::tests::press(&mut app, "Alt+Z");
        app.parts.config.tune(|settings| settings.wrap = true);
        assert!(!crate::frame::derive::wrapped(&app.parts));
        let kept = app.session_state().expect("сеанс проекта");
        assert_eq!(wraps(&kept), [(path, false)]);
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
