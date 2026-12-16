//! Обвязка: настоящий исполнитель, подложный край, сырой ввод.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Encoding, Snapshot};
use pepe_lib::{
    config::settings::Settings,
    keymap::pressed::{Pressed, press},
};
use pepe_ui::{
    draw::{Display, Raster},
    keys::{Act, KeyName, Mods, Stroke},
    paint::{Focus, Tone},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::probes::WitnessMsg;
use crate::{
    config::{
        msg::ConfigMsg,
        view::{Language, Wraps},
    },
    disk::view::Writing,
    exec::{
        At, Exec, Part, Stored,
        fuse::{self, Bomb},
        input::Button,
        view::{
            AreaId, AreaRef, EDITOR, Place, PlaceId, Point, Project, Rect, Stack, Standing,
            WindowView,
        },
        work::{Feed, Finished, Later, RequestId, SubId},
    },
    hints::view::Hover,
    panes::view::{Shown, Tabs, strip, text_area},
    popup::view::{Dialog, Listed},
    status::view::Notice,
    texts::{
        msg::{How, TextsMsg},
        view::{Text, Viewport},
    },
    world::{
        Board, Clip, DiskStamp, Highlighting, Note, ParseResult, Pasting, Request, ServerReply,
        ServerSignal, Watched, World,
    },
};

pub const LINE: f64 = 20.0;
/// Высота середины заголовка: в ней его кнопки.
pub const HEAD: f64 = 19.0;
pub const WIDTH: f64 = 800.0;
pub const HEIGHT: f64 = 400.0;

struct Server {
    language: Language,
    since: Instant,
    docs: BTreeMap<PathBuf, Snapshot>,
    feed: Feed<ServerSignal>,
}

/// Ответ сервера, посчитанный и ещё не посланный.
struct Held {
    id: RequestId,
    send: Box<dyn FnOnce() + Send>,
}

struct State {
    now: Instant,
    watches: BTreeMap<SubId, (PathBuf, Feed<Watched>)>,
    services: BTreeMap<SubId, Server>,
    held: Vec<Held>,
    /// Снятые вопросы, ответ на которые ещё держался.
    withdrawn: usize,
    /// Уведомления серверам: "open a.rs", "change a.rs", "close a.rs".
    notes: Vec<String>,
    started: usize,
    /// Языки, чей сервер упал при запуске: его не поднимает ничто.
    deferred: BTreeSet<Language>,
    /// Сколько слежек открыто за всё время.
    watched: usize,
    asked: usize,
    reads: usize,
    /// Записи отказывают.
    no_writes: bool,
    /// Чтения отказывают.
    no_reads: bool,
    /// Файл исчезнет перед следующим чтением.
    vanish: bool,
    /// Язык, чьей грамматики нет, и установка, с которой её не нашли.
    missing: Option<(Language, Option<u64>)>,
    /// Разобранные тексты по порядку.
    parsed: Vec<String>,
    /// Метка ответов сервера: сменилась - свежий ответ другой при том же вопросе.
    mark: &'static str,
    board: Board,
    /// Отказ буфера обмена.
    broken_board: Option<String>,
}

pub struct Fake {
    dir: PathBuf,
    /// Каталог состояния: спасённое.
    saved: PathBuf,
    state: Mutex<State>,
}

impl Fake {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
    }

    /// Байт во всём, что знает сервер: открытые им тексты и остальное с диска.
    fn known(&self, server: SubId) -> u64 {
        let state = self.state();
        let docs = state.services.get(&server).map(|service| &service.docs);
        let size = |path: &PathBuf| match docs.and_then(|docs| docs.get(path)) {
            Some(doc) => doc.len_bytes() as u64,
            None => fs::metadata(path).map_or(0, |file| file.len()),
        };

        files(&self.dir).iter().map(size).sum()
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|file| file.path())
        .collect()
}

fn stamp(file: &fs::Metadata) -> DiskStamp {
    (file.modified().ok(), file.len())
}

impl World for Fake {
    fn now(&self) -> Instant {
        self.state().now
    }

    fn stamp(&self, path: &Path) -> io::Result<Option<DiskStamp>> {
        match fs::metadata(path) {
            Ok(file) => Ok(Some(stamp(&file))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read(&self, path: &Path, wanted: Option<Encoding>) -> io::Result<(Buffer, DiskStamp)> {
        assert!(!path.ends_with("упадёт.txt"), "чтение упало");
        let mut state = self.state();
        state.reads += 1;
        if std::mem::take(&mut state.vanish) {
            fs::remove_file(path)?;
        }
        if state.no_reads {
            return Err(io::Error::other("нет прав"));
        }
        drop(state);
        let stamp = stamp(&fs::metadata(path)?);

        Ok((Buffer::open_in(path, wanted)?, stamp))
    }

    fn rescue(&self, root: &Path, text: &Snapshot) {
        let dir = self.saved.join(root.file_name().unwrap());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(text.path().file_name().unwrap()), text.text()).unwrap();
    }

    fn write(&self, snapshot: &Snapshot) -> io::Result<DiskStamp> {
        assert!(!snapshot.text().contains('§'), "запись упала");
        if self.state().no_writes {
            return Err(io::Error::other("нет прав"));
        }
        let file = fs::File::create(snapshot.path())?;
        snapshot.write_to(&file)?;

        Ok(stamp(&file.metadata()?))
    }

    /// Грамматики общие у всех сценариев: готовить их долго.
    fn highlight(&self, request: &Request, installed: u64) -> Result<ParseResult, String> {
        static HIGHLIGHTING: LazyLock<Highlighting> = LazyLock::new(Highlighting::default);
        let name = request.text.path().file_name().unwrap().to_string_lossy();
        assert!(!request.text.text().contains('¶'), "разбор упал");
        let mut state = self.state();
        state.parsed.push(name.into_owned());
        if let Some((language, tried)) = &mut state.missing
            && *language == request.language
            && *tried.get_or_insert(installed) == installed
        {
            return Err("грамматики нет".into());
        }
        drop(state);

        HIGHLIGHTING.parse(request, 0)
    }

    fn copy(&self, clip: Clip) {
        self.state().board.copy(clip);
    }

    fn paste(&self) -> Pasting {
        let state = self.state();
        match state.broken_board.clone() {
            Some(error) if error.is_empty() => Box::new(|| panic!("чтение буфера упало")),
            Some(error) => Box::new(|| Err(error)),
            None => state.board.paste(),
        }
    }

    fn watch(&self, root: PathBuf, feed: Feed<Watched>) {
        let mut state = self.state();
        state.watched += 1;
        state.watches.insert(feed.id(), (root, feed));
    }

    fn serve(&self, _: &Path, language: Language, feed: Feed<ServerSignal>) {
        let mut state = self.state();
        state.started += 1;
        let docs = BTreeMap::new();
        let server = Server {
            language,
            since: state.now,
            docs,
            feed: feed.clone(),
        };
        state.services.insert(feed.id(), server);
    }

    fn note(&self, server: SubId, note: Note) {
        let mut state = self.state();
        let (what, path) = match &note {
            Note::Open(doc) => ("open", doc.path()),
            Note::Change(doc) => ("change", doc.path()),
            Note::Close(path) => ("close", &**path),
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        state.notes.push(format!("{what} {name}"));
        let Some(service) = state.services.get_mut(&server) else {
            return;
        };
        match note {
            Note::Open(doc) => {
                let path = doc.path().to_owned();
                assert!(service.docs.insert(path, doc).is_none(), "второй didOpen");
            }
            Note::Change(doc) => {
                let path = doc.path().to_owned();
                let known = service.docs.insert(path, doc);
                assert!(known.is_some(), "didChange закрытого");
            }
            Note::Close(path) => {
                assert!(service.docs.remove(&path).is_some(), "didClose закрытого");
            }
        }
    }

    /// Слово и сколько байт во всём проекте видит сервер.
    fn hover(&self, server: SubId, path: &Path, at: (usize, usize), answer: Later<ServerReply>) {
        let known = self.known(server);
        let mut state = self.state();
        state.asked += 1;
        let mark = state.mark;
        let doc = state.services.get(&server).and_then(|it| it.docs.get(path));
        let text = doc.and_then(|doc| {
            let (start, end) = doc.word_at(at.0, at.1)?;
            let line = doc.line(at.0);
            let word: String = line.chars().skip(start).take(end - start).collect();

            Some(format!("{word}{mark} {known}"))
        });
        state.hold(answer, text);
    }

    fn outline(&self, server: SubId, path: &Path, answer: Later<ServerReply>) {
        let mut state = self.state();
        let mark = state.mark;
        let doc = state.services.get(&server).and_then(|it| it.docs.get(path));
        let text = doc.map(|doc| format!("{} байт{mark}", doc.len_bytes()));
        state.hold(answer, text);
    }

    fn withdraw(&self, _: SubId, request: RequestId) {
        let mut state = self.state();
        let before = state.held.len();
        state.held.retain(|held| held.id != request);
        state.withdrawn += before - state.held.len();
    }

    fn stop(&self, id: SubId) {
        let mut state = self.state();
        assert!(
            state.services.remove(&id).is_some() | state.watches.remove(&id).is_some(),
            "погашено неоткрытое"
        );
    }
}

impl State {
    fn hold(&mut self, answer: Later<ServerReply>, text: Option<String>) {
        self.held.push(Held {
            id: answer.id(),
            send: Box::new(move || answer.send(ServerReply(text))),
        });
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
        let _ = fs::remove_dir_all(&self.saved);
    }
}

pub struct Harness {
    pub exec: Exec,
    pub world: Arc<Fake>,
    reversed: bool,
    /// Точка прошлого нажатия.
    pressed: Option<Point>,
}

/// Окно без фокуса при масштабе 1.
pub fn window(width: f64, height: f64) -> WindowView {
    WindowView {
        width,
        height,
        scale: 1.0,
        maximized: false,
        focused: false,
    }
}

/// Строки списка: прямоугольник и текст.
pub fn lines(list: &Display) -> Vec<(Rect, String)> {
    let texts = list.texts().into_iter();
    // Номер строки рисуется тем же начертанием, что и код, но приглушённым или цветом курсора.
    let numbers = [
        pepe_ui::draw::USUAL.theme.dim,
        pepe_ui::draw::USUAL.theme.accent,
    ];

    texts
        .filter(|it| !numbers.contains(&it.color) || !it.text.chars().all(|it| it.is_ascii_digit()))
        .map(|it| {
            let rect = Rect::new(it.left.into(), it.top.into(), it.width.into(), LINE);

            (rect, it.text.to_owned())
        })
        .collect()
}

/// Компоненты редактора, без пробных.
pub fn owners() -> impl Iterator<Item = Part> {
    let probe = |part: &Part| [Part::Echo, Part::Witness].contains(part);

    Part::ALL.iter().copied().filter(move |part| !probe(part))
}

/// Сценарий в двух порядках получателей и итогов работы; после него - общая сверка.
pub fn both(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::new(files, reversed);
        scenario(&mut h);
        h.check();
    }
}

/// Кнопка закрытия окна в списке действий.
pub const CLOSE: &str = "закрыть";

/// Нажатие по имени: знак набирается, остальное - сочетание на раскладке US.
pub fn pressed(name: &str) -> Pressed {
    match name.chars().count() {
        1 => press::text(name),
        _ => press::pressed(name),
    }
}

/// Модификаторы по именам через плюс.
pub fn mods(names: &str) -> Mods {
    let held = Mods::NAMES
        .iter()
        .filter(|(_, name)| names.split('+').any(|it| it == *name));

    held.fold(Mods::NONE, |all, (one, _)| all.with(*one))
}

/// Точка области: ряд и ячейка.
pub fn spot(exec: &Exec, area: &AreaRef, row: usize, cell: usize) -> Point {
    let place = crate::exec::place_of(exec, area).unwrap();
    assert!(!place.is_empty(), "область {area:?} скрыта");

    let seen = exec.seen();
    let width = f64::from(seen.fonts().cell(seen.look().scale));
    let left = match &area.area {
        AreaId::Text(path) => seen
            .see::<Viewport>(path)
            .map_or(0.0, |it| it.grid.gutter.into()),
        _ => 0.0,
    };

    Point {
        x: place.x + left + (cell as f64 + 0.25) * width,
        y: place.y + (row as f64 + 0.5) * seen.look().line() as f64,
    }
}

impl Harness {
    pub fn new(files: &[(&str, &str)], reversed: bool) -> Self {
        let mut h = Harness::unstarted(files, reversed);
        h.exec.start();
        h.settle();

        h
    }

    /// Окно ещё не открыто.
    pub fn unstarted(files: &[(&str, &str)], reversed: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("pepe-next-{}-{number}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        Harness::of(dir, window(WIDTH, HEIGHT), reversed)
    }

    /// Окно `window` проекта `dir`, ещё не открытое.
    pub fn of(dir: PathBuf, window: WindowView, reversed: bool) -> Self {
        fuse::arm(None);
        let state = State {
            now: Instant::now(),
            watches: BTreeMap::new(),
            services: BTreeMap::new(),
            held: Vec::new(),
            withdrawn: 0,
            notes: Vec::new(),
            started: 0,
            deferred: BTreeSet::new(),
            watched: 0,
            asked: 0,
            reads: 0,
            no_writes: false,
            no_reads: false,
            vanish: false,
            missing: None,
            parsed: Vec::new(),
            mark: "",
            board: Board::default(),
            broken_board: None,
        };
        let world = Arc::new(Fake {
            dir: dir.clone(),
            saved: dir.with_extension("state"),
            state: Mutex::new(state),
        });
        let exec = Exec::new(world.clone(), dir, window, reversed);

        Harness {
            exec,
            world,
            reversed,
            pressed: None,
        }
    }

    /// Правда одна у всех: вкладки и тексты, вопросы и тексты, подписки у исполнителя и у края;
    /// `changed` повторяем.
    pub fn check(&mut self) {
        self.settle();
        if self.exec.closed() {
            return;
        }
        let parts: Vec<Part> = owners().collect();
        assert!(
            self.exec.repeats(&parts),
            "повтор changed сменил опубликованное"
        );
        self.settle();

        let seen = self.exec.seen();
        let texts: BTreeSet<&PathBuf> = seen.ids::<Text>().collect();
        let tab = |id: &PlaceId| match &id.area.area {
            AreaId::Text(path) if id.by == EDITOR => Some(path.clone()),
            _ => None,
        };
        let tabs: BTreeSet<PathBuf> = seen.ids::<Place>().filter_map(tab).collect();
        assert!(tabs.iter().eq(texts.iter().copied()), "{tabs:?} {texts:?}");
        for (path, opened) in self.exec.tabs() {
            assert_eq!(seen.see::<Text>(&path).unwrap().opened, opened, "{path:?}");
        }
        let peeked = |path: &PathBuf| {
            let mut places = seen.ids::<Place>();
            let over = |id: &&PlaceId| seen.see::<Place>(id).is_some_and(|it| it.over);

            places.any(|id| id.area == text_area(path.clone()) && over(&id))
        };
        for path in &texts {
            let temporary = seen.see::<Text>(path).unwrap().temporary;
            assert!(
                !temporary || peeked(path),
                "временный без предпросмотра {path:?}"
            );
        }
        let shown = seen.see::<Shown>(&()).unwrap().shown.iter().flatten();
        for path in shown {
            assert!(texts.contains(path), "показан закрытый {path:?}");
        }
        for (_, path) in seen.ids::<Standing>() {
            assert!(texts.contains(path), "вопрос о закрытом {path:?}");
        }
        assert!(
            seen.ids::<Writing>().next().is_none(),
            "запись не кончилась"
        );

        let state = self.world.state();
        let opened: BTreeSet<SubId> = state
            .watches
            .keys()
            .chain(state.services.keys())
            .copied()
            .collect();
        assert!(opened.iter().eq(self.exec.subs().iter()), "подписки");
        let roots: Vec<&PathBuf> = state.watches.values().map(|(root, _)| root).collect();
        assert_eq!(roots, [seen.see::<Project>(&()).unwrap()], "слежка");
        let mut languages: Vec<Language> = state.services.values().map(|it| it.language).collect();
        languages.sort();
        let count = languages.len();
        languages.dedup();
        assert_eq!(languages.len(), count, "серверов языка больше одного");
        for path in texts {
            let language = seen.see::<Text>(path).and_then(|text| text.language);
            assert!(
                language.is_none_or(|it| languages.contains(&it) != state.deferred.contains(&it)),
                "нет сервера {path:?}"
            );
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.world.dir.join(name)
    }

    /// Настройки по умолчанию с правкой `change`.
    pub fn configure(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = Box::new(Settings::default());
        change(&mut settings);
        self.exec.send(ConfigMsg::Settings(settings));
        self.settle();
    }

    /// Сочетание Ctrl+Alt+K - действию `act`.
    pub fn bind(&mut self, act: Act) {
        let stroke = Stroke::new(Mods::CTRL.with(Mods::ALT), KeyName::Letter(b'K'));
        self.configure(|settings| settings.keymap.set(act, vec![stroke]).unwrap());
    }

    /// Размер окна.
    pub fn resize(&mut self, width: f64, height: f64) {
        self.exec.window(window(width, height));
    }

    /// Точка внутри вкладки файла `name`: на её имени.
    pub fn tab(&self, name: &str) -> Point {
        let names = [false, true].map(|right| self.rows(&strip(right)));
        let found = names.iter().flatten().find(|(_, text)| text == name);
        let (rect, _) = found.unwrap_or_else(|| panic!("вкладки {name} не видно: {names:?}"));

        Point {
            x: rect.x + 2.0,
            y: rect.y + 5.0,
        }
    }

    /// Вкладки панелей: "a *b|c" - показанные со звёздочкой, активная панель с "!".
    pub fn tabs(&self) -> String {
        let (tabs, shown) = self.see::<Tabs>(&()).zip(self.see::<Shown>(&())).unwrap();
        let row = |side: usize| {
            let names = tabs.rows[side].iter().map(|path| {
                let star = if shown.shown[side].as_ref() == Some(path) {
                    "*"
                } else {
                    ""
                };

                format!("{star}{}", path.file_name().unwrap().to_string_lossy())
            });
            let own = if usize::from(shown.right) == side {
                "!"
            } else {
                ""
            };

            format!("{own}{}", names.collect::<Vec<_>>().join(" "))
        };

        [row(0), row(1)].join("|")
    }

    /// Строки, нарисованные в первом месте области: прямоугольник ряда и текст.
    pub fn rows(&self, area: &AreaRef) -> Vec<(Rect, String)> {
        self.exec.drawn(area).next().map(lines).unwrap_or_default()
    }

    pub fn text_area(&self, name: &str) -> AreaRef {
        text_area(self.path(name))
    }

    /// Работа полос и пришедшее до тишины; ответы сервера держатся до `reply`.
    pub fn work(&mut self) {
        loop {
            let finished = self.start();
            let idle = finished.is_empty();
            self.finish(finished);
            if !self.exec.arrive() && idle {
                return;
            }
        }
    }

    /// Сервер отдаёт все ответы, что держал, и они доставлены; `false` - держать было нечего.
    pub fn reply(&mut self) -> bool {
        let any = self.release();
        self.work();

        any
    }

    /// Ответы сервера доставлены, полосы стоят.
    pub fn release(&mut self) -> bool {
        let mut held = std::mem::take(&mut self.world.state().held);
        if self.reversed {
            held.reverse();
        }
        let any = !held.is_empty();
        held.into_iter().for_each(|held| (held.send)());
        while self.exec.arrive() {}

        any
    }

    /// Всё начатое до тишины.
    pub fn settle(&mut self) {
        self.work();
        while self.reply() {}
    }

    /// Работы полос исполнены, итоги ещё не доставлены.
    pub fn start(&mut self) -> Vec<Finished> {
        self.exec
            .take_works()
            .into_iter()
            .map(|work| work.run(&*self.world))
            .collect()
    }

    pub fn finish(&mut self, mut finished: Vec<Finished>) {
        if self.reversed {
            finished.reverse();
        }
        for done in finished {
            self.exec.done(done);
        }
    }

    /// Просьба открыть файл в панели клавиш, в соседней - с `aside`.
    pub fn ask_open(&mut self, name: &str, aside: bool) {
        let (path, at) = (self.path(name), None);
        let how = How {
            aside,
            show: true,
            ..How::default()
        };
        self.exec.send(TextsMsg::Open { path, at, how });
    }

    /// Файл или папка переехали: на диске, затем событием.
    pub fn rename(&mut self, old: &str, new: &str) {
        let (old, new) = (self.path(old), self.path(new));
        fs::rename(&old, &new).unwrap();
        self.exec.send(WitnessMsg::Moved { old, new });
    }

    /// Файл открыт, всё начатое кончено.
    pub fn open(&mut self, name: &str, aside: bool) {
        self.ask_open(name, aside);
        self.settle();
    }

    /// Файл открыт строкой "открыть файл".
    pub fn open_typed(&mut self, name: &str) {
        self.key("Ctrl+Shift+N");
        for letter in name.chars() {
            self.key(&letter.to_string());
        }
        self.key("Enter");
    }

    pub fn close(&mut self, name: &str) {
        let paths = vec![self.path(name)];
        self.exec.send(TextsMsg::Close { paths });
    }

    pub fn see<K: Stored>(&self, id: &K::Id) -> Option<&K::Value> {
        self.exec.see::<K>(id)
    }

    pub fn text(&self, name: &str) -> String {
        self.see::<Text>(&self.path(name))
            .map_or("<закрыт>".into(), |it| it.snapshot.text())
    }

    pub fn dirty(&self, name: &str) -> bool {
        self.see::<Text>(&self.path(name))
            .is_some_and(|text| text.dirty)
    }

    /// Нажатие: "Ctrl+Z", "Alt+Enter", "F3", "x". Начатая им работа ждёт `work`.
    pub fn key(&mut self, name: &str) {
        self.exec.key(&pressed(name));
    }

    /// Нажатие, которое повторяет удержание клавиши.
    pub fn repeat(&mut self, name: &str) {
        let mut press = pressed(name);
        press.repeat = true;
        self.exec.key(&press);
    }

    /// Зажатые модификаторы: "Ctrl+Shift"; пусто - отпущены.
    pub fn hold(&mut self, names: &str) {
        self.exec.modifiers(mods(names));
    }

    /// Верх области текста `name`.
    pub fn top(&self, name: &str) -> f64 {
        crate::exec::place_of(&self.exec, &self.text_area(name)).map_or(0.0, |place| place.y)
    }

    /// Точка области: ряд и ячейка.
    pub fn at(&self, area: &AreaRef, row: usize, cell: usize) -> Point {
        spot(&self.exec, area, row, cell)
    }

    /// Середина подписи `text`, нарисованной в области.
    pub fn label(&self, area: &AreaRef, text: &str) -> Point {
        let rows = self.rows(area);
        let found = rows.iter().find(|(_, label)| label == text);
        let (
            Rect {
                x,
                y,
                width,
                height,
            },
            _,
        ) = found.unwrap_or_else(|| panic!("{text}: {rows:?}"));

        Point {
            x: x + width / 2.0,
            y: y + height / 2.0,
        }
    }

    /// Щелчок по подписи `text` области.
    pub fn click_label(&mut self, area: &AreaRef, text: &str) {
        let at = self.label(area, text);
        self.press(at, Button::Left);
    }

    pub fn click(&mut self, area: &AreaRef, row: usize, cell: usize) {
        let at = self.at(area, row, cell);
        self.press(at, Button::Left);
    }

    /// Щелчок; повторный в той же точке - не двойной: между ними проходит время.
    pub fn press(&mut self, at: Point, button: Button) {
        if self.pressed == Some(at) {
            self.pass(Duration::from_secs(1));
        }
        self.pressed = Some(at);
        self.tap(at, button, 1);
    }

    /// `times` щелчков подряд.
    pub fn tap(&mut self, at: Point, button: Button, times: usize) {
        for _ in 0..times {
            self.exec.press(at, button);
            self.exec.release(at, button);
        }
    }

    /// Клавиша или кнопка окна `CLOSE`.
    pub fn act(&mut self, name: &str) {
        match name {
            CLOSE => self.quit(),
            key => self.key(key),
        }
    }

    /// Просьба закрыть окно.
    pub fn quit(&mut self) {
        self.exec.close_requested();
    }

    /// Щелчки колеса в точке `at`, по три ряда вниз каждый.
    pub fn wheel(&mut self, at: Point, clicks: f32) {
        let delta = MouseScrollDelta::LineDelta(0.0, -clicks);
        self.exec.wheel(at, delta, TouchPhase::Moved);
    }

    /// Щелчки колеса вбок, по три ячейки вправо каждый.
    pub fn sideways(&mut self, at: Point, clicks: f32) {
        let delta = MouseScrollDelta::LineDelta(-clicks, 0.0);
        self.exec.wheel(at, delta, TouchPhase::Moved);
    }

    /// Пальцы на тачпаде прошли `by` точек; `None` - оторваны.
    pub fn touch(&mut self, at: Point, by: Option<(f64, f64)>) {
        let phase = match by {
            Some(_) => TouchPhase::Moved,
            None => TouchPhase::Ended,
        };
        let delta = MouseScrollDelta::PixelDelta(by.unwrap_or_default().into());
        self.exec.wheel(at, delta, phase);
    }

    /// Указатель над местом текста.
    pub fn point(&mut self, name: &str, row: usize, cell: usize) {
        let at = self.at(&self.text_area(name), row, cell);
        self.exec.pointer(at);
    }

    pub fn close_button(&mut self) {
        self.press(
            Point {
                x: WIDTH - 16.0,
                y: HEAD,
            },
            Button::Left,
        );
    }

    pub fn menu_button(&mut self) {
        self.press(Point { x: 5.0, y: HEAD }, Button::Left);
    }

    /// Часы края ушли вперёд, исполнителя не будят.
    pub fn tick(&self, time: Duration) {
        self.world.state().now += time;
    }

    pub fn pass(&mut self, time: Duration) {
        self.tick(time);
        self.exec.wake();
    }

    /// Прошло `ms` миллисекунд.
    pub fn wait(&mut self, ms: u64) {
        self.pass(Duration::from_millis(ms));
    }

    /// Файл сменили снаружи, слежка ещё молчит.
    pub fn rewrite(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    /// Слежка сказала о переменах.
    pub fn watched(&mut self, names: &[&str]) {
        let paths = names.iter().map(|name| self.path(name)).collect();
        self.watch_says(Watched::Paths(paths));
    }

    /// Слежка потеряла часть событий.
    pub fn watch_lost(&mut self) {
        self.watch_says(Watched::Lost);
    }

    fn watch_says(&mut self, what: Watched) {
        let watches = self
            .world
            .state()
            .watches
            .values()
            .map(|(_, feed)| feed.clone())
            .collect::<Vec<_>>();
        watches.iter().for_each(|feed| feed.send(what.clone()));
    }

    /// Следующее чтение файла не застанет: он исчез после взятия отметки.
    pub fn vanish_on_read(&mut self) {
        self.world.state().vanish = true;
    }

    /// Запись файлов отказывает (`off`) или удаётся.
    pub fn no_writes(&self, off: bool) {
        self.world.state().no_writes = off;
    }

    /// Чтение файлов отказывает (`off`) или удаётся; отметки видны.
    pub fn no_reads(&self, off: bool) {
        self.world.state().no_reads = off;
    }

    pub fn change_on_disk(&mut self, name: &str, text: &str) {
        self.rewrite(name, text);
        self.watched(&[name]);
        self.settle();
    }

    /// Текст файла в каталоге восстановления.
    pub fn rescued(&self, name: &str) -> Option<String> {
        let root = self.see::<Project>(&())?;
        let dir = self.world.saved.join(root.file_name()?);

        fs::read_to_string(dir.join(name)).ok()
    }

    pub fn on_disk(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Уведомления серверам с прошлого вызова.
    pub fn notes(&self) -> Vec<String> {
        std::mem::take(&mut self.world.state().notes)
    }

    /// Сколько вопросов снято, пока сервер держал ответ.
    pub fn withdrawn(&self) -> usize {
        self.world.state().withdrawn
    }

    /// Текст в буфере обмена.
    pub fn copied(&self) -> Option<String> {
        self.world.state().board.text().map(str::to_owned)
    }

    /// Переносятся ли строки показанного текста.
    pub fn wrapped(&self) -> bool {
        let path = self.see::<Shown>(&()).and_then(|shown| shown.active());
        let text = path.and_then(|path| self.see::<Text>(path));
        let usual = self.see::<Wraps>(&()).is_some_and(|wraps| *wraps);

        text.is_some_and(|text| text.wraps.unwrap_or(usual))
    }

    /// Другая программа положила в буфер обмена `text`.
    pub fn foreign(&self, text: &str) {
        self.world.state().board.foreign(text);
    }

    /// Буфер обмена отказывает словами `error`; пусто - чтение падает.
    pub fn break_board(&self, error: &str) {
        self.world.state().broken_board = Some(error.into());
    }

    /// Сколько раз прочитаны файлы.
    pub fn reads(&self) -> usize {
        self.world.state().reads
    }

    /// Грамматики языка нет, пока её не поставят.
    pub fn no_grammar(&self, language: Language) {
        self.world.state().missing = Some((language, None));
    }

    /// Тексты, разобранные с прошлого вызова, по порядку.
    pub fn parsed(&self) -> Vec<String> {
        std::mem::take(&mut self.world.state().parsed)
    }

    pub fn mark(&self, mark: &'static str) {
        self.world.state().mark = mark;
    }

    /// Сколько раз серверы спрошены о слове.
    pub fn asked(&self) -> usize {
        self.world.state().asked
    }

    pub fn servers(&self) -> Vec<Language> {
        self.world
            .state()
            .services
            .values()
            .map(|it| it.language)
            .collect()
    }

    /// Сколько слежек открыто за всё время.
    pub fn watches(&self) -> usize {
        self.world.state().watched
    }

    pub fn started(&self) -> usize {
        self.world.state().started
    }

    pub fn problems(&self, name: &str, lines: &[usize]) {
        let path = self.path(name);
        let revision = self.see::<Text>(&path).unwrap().revision();
        let lines = lines
            .iter()
            .map(|line| (*line, format!("замечание {line}")))
            .collect();
        let signal = ServerSignal::Problems {
            path,
            revision,
            lines,
        };
        self.world
            .state()
            .services
            .values()
            .next()
            .unwrap()
            .feed
            .send(signal);
    }

    /// Все серверы готовы и зовутся `name`.
    pub fn servers_ready(&self, name: &str) {
        for server in self.world.state().services.values() {
            server.feed.send(ServerSignal::Ready(name.into()));
        }
    }

    /// Процессы всех серверов кончились сами.
    pub fn servers_die(&self) {
        let state = &mut *self.world.state();
        for server in state.services.values() {
            if state.now - server.since < Duration::from_secs(60) {
                state.deferred.insert(server.language);
            }
            server.feed.send(ServerSignal::Lost);
        }
    }

    /// Сообщение строки статуса.
    pub fn notice(&self) -> Option<(&str, Tone)> {
        let notice = self.see::<Notice>(&()).unwrap().as_ref()?;

        Some((&notice.text, notice.tone))
    }

    pub fn hint(&self) -> Option<String> {
        self.see::<Hover>(&()).map(|hover| hover.text.clone())
    }

    pub fn focus(&self) -> AreaRef {
        self.see::<Stack>(&()).unwrap().focus.clone()
    }

    pub fn visible(&self, area: &AreaRef) -> bool {
        self.see::<Stack>(&()).unwrap().order.contains(area)
    }

    pub fn popup(&self, area: AreaId) -> bool {
        self.visible(&AreaRef::new(Part::Popup, area))
    }

    /// Окошко вопроса о диске у файла `name`.
    pub fn question(&self, name: &str) -> AreaRef {
        AreaRef::new(Part::Popup, AreaId::Standing((Part::Disk, self.path(name))))
    }

    pub fn questions(&self) -> usize {
        self.exec.seen().ids::<Standing>().count()
    }

    /// Заголовок открытого окошка вопроса.
    pub fn title(&self) -> Option<String> {
        self.see::<Dialog>(&AreaId::Modal)
            .map(|dialog| dialog.title.clone())
    }

    /// Меню, окошко и видимый вопрос о диске словами эталонов main; чего нет - пусто.
    pub fn popups(&self) -> [(&'static str, String); 3] {
        let menu = self.see::<Listed>(&()).map(|menu| {
            let first = menu.items.first().map_or("", |item| &item.text);
            let (count, at, typed) = (menu.shown.len(), menu.picked, &menu.typed);

            format!("{first:?} из {count} строк, выбрана {at}, фильтр {typed:?}")
        });
        let modal = self.see::<Dialog>(&AreaId::Modal).map(|dialog| {
            let checks: Vec<bool> = dialog.checks.iter().map(|(.., on)| *on).collect();

            format!("{:?} {:?} {checks:?}", dialog.title, dialog.focus)
        });
        let order = &self.see::<Stack>(&()).expect("области").order;
        let question = order.iter().find_map(|area| match &area.area {
            AreaId::Standing(key) => {
                self.see::<Standing>(key)?;
                self.see::<Dialog>(&area.area)
            }
            _ => None,
        });
        let question = question.map(|it| match it.focus {
            Focus::Button(at) => format!("{:?} кнопка {at}", it.title),
            Focus::Row(_) => panic!("строк у вопроса о файле нет"),
        });

        [("меню", menu), ("окошко", modal), ("вопрос", question)]
            .map(|(name, words)| (name, words.unwrap_or_default()))
    }

    /// Кадр в точках.
    pub fn pixels(&self) -> Vec<u32> {
        let size = (WIDTH as usize, HEIGHT as usize);
        let (mut pixels, mut raster) = (vec![0; size.0 * size.1], Raster::default());
        for list in self.exec.frame() {
            let by = (&pepe_ui::draw::USUAL, self.exec.seen().fonts());
            raster.draw(list, by, &mut pixels, size);
        }

        pixels
    }

    /// Паника в первом же вызове `at` компонента перед `step`-м обращением; 0 - до его кода.
    pub fn panic_at(&mut self, part: Part, at: At, step: usize) {
        fuse::arm(Some(Bomb {
            part,
            at,
            call: 0,
            step,
            times: 1,
        }));
    }

    pub fn assert_fell(&self) {
        assert_eq!(fuse::armed(), None, "паника не случилась");
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.assert_fell();
        }
    }
}
