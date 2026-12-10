//! Сеанс: запись размера окна и сеанса проекта, чтение прошлого сеанса и раскрытие его каталогов
//! и вкладок.

use crate::app::ProjectEvent;
use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use winit::{dpi::PhysicalSize, window::WindowAttributes};

use crate::app::{App, Event};
use crate::infra::util::{STATE, read_regular};
use crate::project::places::Placement;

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

impl App {
    /// Файл прошлого сеанса проекта в каталоге состояния: по файлу на корень проекта.
    pub(crate) fn session(&self) -> Option<PathBuf> {
        Some(
            crate::platform::state()?
                .join("sessions")
                .join(session_name(self.files.tree().root())),
        )
    }

    /// Файл сеанса проекта и его текст: раскрытые каталоги, вкладки левой (`tab`) и правой
    /// (`side`) панели, кодировки вкладок не в UTF-8 (`encoding`), перенос строк вкладок, у которых
    /// его переключали (`wrap`), показанная вкладка, показанная
    /// в другой панели, доля левой, спрятана ли панель файлов (`hidden`), места вкладок и
    /// закрытых файлов (`place`). Сеанса
    /// нет у окна просмотра ветки и пока прошлый сеанс не прочитан: его бы затёрло пустым.
    pub(crate) fn session_state(&self) -> Option<(PathBuf, Vec<u8>)> {
        let ready =
            self.files.has_project() && self.review.base().is_none() && self.session.session_read;
        let session = self.session().filter(|_| ready)?;
        let dirs = self
            .files
            .tree()
            .nodes()
            .iter()
            .filter(|node| node.dir && node.open);
        let dirs = dirs
            .map(|node| node.path.as_path())
            .chain(self.files.tree().open_inside_collapsed());
        let mut text: Vec<u8> = dirs.flat_map(|dir| entry("dir", dir)).collect();
        let len = self.tabs.len();
        for (kind, right) in [("tab", false), ("side", true)] {
            let span = self.tabs.panes().span(right, len);
            let paths = self.tabs[span].iter().map(|editor| editor.buffer().path());
            text.extend(paths.flat_map(|path| entry(kind, path)));
        }
        let encoded = (self.tabs.iter())
            .map(|editor| (editor.buffer().encoding(), editor.buffer().path()))
            .filter(|(encoding, _)| *encoding != pepe_core::Encoding::UTF8);
        for (encoding, path) in encoded {
            let kind = format!("encoding {}", encoding.name().replace(' ', "_"));
            text.extend(entry(&kind, path));
        }
        for (path, on) in self.tabs.wrap_states() {
            text.extend(entry(if on { "wrap on" } else { "wrap off" }, path));
        }
        let shown = [
            ("shown", Some(self.tabs.active())),
            ("other", self.tabs.panes().shown_other()),
        ];
        for (kind, index) in shown {
            let editor = index.and_then(|index| self.tabs.get(index));
            text.extend(
                editor
                    .into_iter()
                    .flat_map(|editor| entry(kind, editor.buffer().path())),
            );
        }
        if self.tabs.panes().cut.is_some() {
            text.extend(format!("share {}\n", self.tabs.panes().share).into_bytes());
        }
        if self.split.panel == 0.0 {
            text.extend(b"hidden\n");
        }
        text.extend(crate::project::places::places_text(
            &self.session,
            &self.tabs,
        ));

        Some((session, text))
    }

    /// Запоминает, развёрнуто ли окно и какого оно размера, и сеанс проекта, если они изменились:
    /// следующий запуск начнёт с них. Пишет фоновый поток; в работе - не чаще раза в две
    /// секунды, при смене проекта - сразу, при выходе - сразу и с ожиданием записи: иначе
    /// процесс завершился бы раньше потока. Без событий с прошлой проверки (мигание курсора)
    /// отложенная проверка не ставится.
    pub(crate) fn keep(&mut self, when: SaveTiming) {
        let now = when != SaveTiming::Later;
        self.session.keep_due =
            !now && self.session.touched && self.session.checked_at.elapsed() < KEEP;
        if self.session.keep_due || (!now && !self.session.touched) {
            return;
        }
        (self.session.checked_at, self.session.touched) = (Instant::now(), false);
        let window = self
            .surface
            .as_ref()
            .zip(crate::platform::state())
            .map(|(surface, state)| {
                let (window, size) = (surface.window(), surface.window().inner_size());
                let kept = match window.is_maximized() {
                    true => b"maximized".to_vec(),
                    false => format!("{} {}", size.width, size.height).into_bytes(),
                };

                (state.join("window"), kept)
            });
        let files: Vec<(PathBuf, Vec<u8>)> =
            window.into_iter().chain(self.session_state()).collect();
        if files != self.session.written {
            self.session.written.clone_from(&files);
            // Записи идут друг за другом: каждая ждёт прежнюю.
            let previous = self.session.writer.take();
            self.session.writer = Some(crate::infra::guard::spawn(
                "запись сеанса",
                move || {
                    if let Some(previous) = previous {
                        let _ = previous.join();
                    }
                    for (file, text) in files {
                        // Ошибка записи работе не мешает: окно и проект откроются как впервые.
                        let _ = file
                            .parent()
                            .map_or(Ok(()), fs::create_dir_all)
                            .and_then(|()| {
                                crate::files::save::replace(&file, |writer| writer.write_all(&text))
                            });
                    }
                },
            ));
        }
        if when == SaveTiming::Exit
            && let Some(writer) = self.session.writer.take()
        {
            let _ = writer.join();
        }
    }

    /// Читает прошлый сеанс проекта в фоновом потоке; он приходит событием `SessionRead`.
    pub(crate) fn recall_session(&self) {
        let Some(session) = self.session().filter(|_| self.review.base().is_none()) else {
            return;
        };
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let text = crate::infra::util::read_regular(&session, crate::infra::util::STATE);
            let text = text.unwrap_or_default();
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
            let encodings = encodings(&text);
            let wraps = wraps(&text);
            let places = crate::project::places::places(&text);
            Event::Project(ProjectEvent::SessionRead(Resume {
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
            }))
        });
    }

    /// Прошлый сеанс проекта прочитан: каталоги раскрываются по мере появления в дереве,
    /// вкладки открываются. Файл, открытый при запуске, остаётся показанным.
    pub(crate) fn resume(&mut self, resume: Resume) {
        let Resume {
            dirs,
            mut tabs,
            sides,
            shown,
            other,
            share,
            hidden,
            encodings,
            wraps,
            places,
        } = resume;
        self.session.session_read = true;
        self.session.resume_places(places);
        if hidden && self.split.panel != 0.0 {
            self.flip_panel();
        }
        self.files.unfold_later(dirs);
        self.unfold();
        let fresh = self.tabs.is_empty() && !self.busy.opening();
        // Раскладка панелей прошлого сеанса - только если окно ещё пустое.
        let cut = (fresh && !sides.is_empty() && !tabs.is_empty()).then_some(tabs.len());
        tabs.extend(sides);
        let layout = crate::editor::SavedTabLayout {
            shown: shown.filter(|_| fresh),
            cut,
            other: other.filter(|_| fresh),
            share: share.filter(|_| fresh),
            encodings,
        };
        self.tabs.resume(tabs.clone(), layout);
        self.tabs.resume_wraps(wraps);
        let how = crate::editor::jump::JumpOptions {
            skip_history: true,
            ..Default::default()
        };
        for path in tabs {
            self.go_to(path, None, how);
        }
    }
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

/// Сеанс: чтение и запись сохранённого, недавние проекты и выбор проекта.
pub(crate) struct Session {
    /// Прошлый сеанс проекта прочитан: нынешний можно записывать поверх.
    pub(super) session_read: bool,
    /// Последнее записанное состояние окна и сеанса (файл и текст) и время проверки.
    pub(super) written: Vec<(PathBuf, Vec<u8>)>,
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
    /// Каталог восстановления всех проектов: аварийное сохранение.
    pub(super) rescue_home: Option<PathBuf>,
    /// Восстановленный текст файлов, ждущих своей вкладки.
    pub(super) rescued: HashMap<PathBuf, String>,
    /// Места закрытых файлов проекта, давние - первыми.
    pub(super) places: Vec<(PathBuf, Placement)>,
    /// Корень открытого проекта; пустой - проекта нет.
    pub(super) root: PathBuf,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            session_read: false,
            written: Vec::new(),
            checked_at: Instant::now(),
            keep_due: false,
            touched: false,
            recent: Vec::new(),
            picked: 0,
            choosing: false,
            writer: None,
            rescue_home: crate::platform::state().map(|state| state.join("recovery")),
            rescued: HashMap::new(),
            places: Vec::new(),
            root: PathBuf::new(),
        }
    }
}

impl Session {
    /// Были события, кроме кадра: окно или сеанс могли измениться.
    pub(crate) fn touch(&mut self) {
        self.touched = true;
    }

    /// Срок отложенной проверки состояния окна и сеанса.
    pub(crate) fn keep_due(&self) -> Option<Instant> {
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

    pub(crate) fn pick(&mut self, row: usize) {
        self.picked = row;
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

impl crate::app::Component for Session {
    fn name(&self) -> &'static str {
        "session"
    }

    /// Отложенная проверка состояния окна и сеанса.
    fn next_deadline(&self) -> Option<Instant> {
        self.keep_due()
    }

    fn on_deadline(&mut self, _: Instant, fx: &mut crate::app::Effects) {
        self.keep_due = false;
        fx.push(crate::app::Effect::Keep);
    }

    fn reset_after_panic(&mut self, _: &mut crate::app::Effects) {
        self.keep_due = false;
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::paint;

    #[test]
    fn idle_window_sets_no_delayed_session_check() {
        let (mut app, _events) = crate::app::tests::headless();
        app.session.checked_at = Instant::now();
        app.keep(SaveTiming::Later);
        assert!(!app.session.keep_due);
        app.session.touched = true;
        app.keep(SaveTiming::Later);
        assert!(app.session.keep_due && app.session.touched);
        app.session.checked_at -= KEEP;
        app.keep(SaveTiming::Later);
        assert!(!app.session.keep_due && !app.session.touched);
    }

    #[test]
    fn hidden_panel_comes_back_from_the_rail_and_the_session_keeps_it_hidden() {
        let (mut app, _events) = crate::app::tests::headless();
        app.files.open_project(PathBuf::from("/p"));
        (app.split.panel, app.split.project) = (200.0, true);
        app.session.session_read = true;
        let hidden = |app: &App| {
            let (_, text) = app.session_state().expect("сеанс проекта");
            text.split(|&byte| byte == b'\n')
                .any(|line| line == b"hidden")
        };
        assert!(!hidden(&app));
        // "−" в шапке прячет панель, кнопка на полоске возвращает её прежней ширины.
        app.mouse
            .set_hot(paint::Target::Head(paint::HeadSpot::Hide));
        app.toggling(App::pick);
        assert_eq!((app.split.panel, app.files.hidden_width()), (0.0, 200.0));
        assert!(hidden(&app) && !app.files.browsing());
        app.mouse.set_hot(paint::Target::Rail);
        app.toggling(App::pick);
        assert_eq!(app.split.panel, 200.0);
        assert!(!hidden(&app) && app.files.browsing());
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
        assert_eq!((app.split.panel, app.files.hidden_width()), (0.0, 200.0));
    }

    #[test]
    fn session_keeps_encodings_of_tabs_not_in_utf8() {
        let text = crate::files::encodings::tests::SAMPLE;
        let marked = pepe_core::Encoding::named("UTF-8 BOM").unwrap();
        let cp1251 = pepe_core::Encoding::named("windows-1251").unwrap();
        let (mut app, _events) = crate::app::tests::with_tab("a b.txt", text);
        app.tabs[0].apply(pepe_core::Command::Encode(marked));
        let other = crate::files::encodings::tests::encoded(text, cp1251);
        let dir = crate::infra::util::TempDir::new("session-encodings");
        std::fs::write(dir.join("d.txt"), other).unwrap();
        let opened = pepe_core::Buffer::open(&dir.join("d.txt")).unwrap();
        app.tabs.push(pepe_core::Editor::new(opened));
        app.files.open_project(PathBuf::from("/p"));
        app.split.project = true;
        app.session.session_read = true;
        let (_, kept) = app.session_state().expect("сеанс проекта");
        let paths = |index: usize| app.tabs[index].buffer().path().to_owned();
        let read = encodings(&kept);
        let wanted = HashMap::from([(paths(0), marked), (paths(1), cp1251)]);
        assert_eq!(read, wanted);
    }

    #[test]
    fn toggled_wrap_is_kept_in_the_session_and_comes_back_with_it() {
        let (mut app, _events) = crate::app::tests::with_tab("kept wrap.txt", "x");
        app.files.open_project(PathBuf::from("/p"));
        app.split.project = true;
        app.session.session_read = true;
        app.toggle_wrap();
        let (_, kept) = app.session_state().expect("сеанс проекта");
        let path = app.tabs[0].buffer().path().to_owned();
        let read = wraps(&kept);
        assert_eq!(read, [(path.clone(), true)]);
        app.toggle_wrap();
        app.tabs.resume_wraps(read);
        assert!(app.shown_wraps());
        // Выключенный у вкладки перенос не включает и настройка.
        app.toggle_wrap();
        app.chrome.settings_mut().wrap = true;
        assert!(!app.shown_wraps());
        let (_, kept) = app.session_state().expect("сеанс проекта");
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
