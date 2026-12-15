//! Обвязка: настоящий исполнитель, подложный край, сырой ввод.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Snapshot};

use crate::{
    config::view::Language,
    exec::{
        At, Exec, Part, Stored,
        input::{Button, KeyName, Stroke},
        view::{AreaId, AreaRef, Point, Stack, Standing},
        work::{Feed, Finished, SubId},
    },
    hints::view::Hover,
    panes::{msg::PanesMsg, text_area},
    servers::msg::ServerSignal,
    texts::view::Text,
    world::{DiskStamp, Fonts, Note, World},
};

pub const CELL: f64 = 10.0;
pub const LINE: f64 = 20.0;
pub const WIDTH: f64 = 800.0;
pub const HEIGHT: f64 = 400.0;

struct Service {
    language: Language,
    docs: BTreeMap<PathBuf, Snapshot>,
    feed: Feed<ServerSignal>,
}

struct State {
    now: Instant,
    watches: Vec<Feed<Vec<PathBuf>>>,
    services: BTreeMap<SubId, Service>,
    started: usize,
    asked: usize,
    /// Метка ответов сервера: сменилась - свежий ответ другой при тех же фактах.
    mark: &'static str,
}

pub struct Fake {
    dir: PathBuf,
    fonts: Fonts,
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

impl World for Fake {
    fn now(&self) -> Instant {
        self.state().now
    }

    fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    fn stamp(&self, path: &Path) -> Option<DiskStamp> {
        let file = fs::metadata(path).ok()?;

        Some((file.modified().ok(), file.len()))
    }

    fn read(&self, path: &Path) -> io::Result<(Buffer, Option<DiskStamp>)> {
        let stamp = self.stamp(path);

        Ok((Buffer::open(path)?, stamp))
    }

    fn write(&self, snapshot: &Snapshot) -> io::Result<Option<DiskStamp>> {
        snapshot.write_to(fs::File::create(snapshot.path())?)?;

        Ok(self.stamp(snapshot.path()))
    }

    fn watch(&self, _: PathBuf, feed: Feed<Vec<PathBuf>>) {
        self.state().watches.push(feed);
    }

    fn serve(&self, language: Language, feed: Feed<ServerSignal>) {
        let mut state = self.state();
        state.started += 1;
        state.services.insert(
            feed.id(),
            Service {
                language,
                docs: BTreeMap::new(),
                feed,
            },
        );
    }

    fn note(&self, server: SubId, note: Note) {
        let mut state = self.state();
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
                assert!(
                    service.docs.insert(path, doc).is_some(),
                    "didChange закрытого"
                );
            }
            Note::Close(path) => {
                assert!(service.docs.remove(&path).is_some(), "didClose закрытого");
            }
            Note::Files => {}
        }
    }

    fn hover(&self, server: SubId, path: &Path, at: (usize, usize)) -> Option<String> {
        let known = self.known(server);
        let mut state = self.state();
        state.asked += 1;
        let doc = state.services.get(&server)?.docs.get(path)?;
        let (start, end) = doc.word_at(at.0, at.1)?;
        let word: String = doc
            .line(at.0)
            .chars()
            .skip(start)
            .take(end - start)
            .collect();

        Some(format!("{word}{} {known}", state.mark))
    }

    fn outline(&self, server: SubId, path: &Path) -> Option<String> {
        let state = self.state();
        let doc = state.services.get(&server)?.docs.get(path)?;

        Some(format!("{} байт{}", doc.len_bytes(), state.mark))
    }

    fn stop(&self, id: SubId) {
        self.state().services.remove(&id);
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub struct Harness {
    pub exec: Exec,
    pub world: Arc<Fake>,
    reversed: bool,
}

/// Сценарий в двух порядках получателей и итогов работы.
pub fn both(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::new(files, reversed);
        scenario(&mut h);
    }
}

impl Harness {
    pub fn new(files: &[(&str, &str)], reversed: bool) -> Self {
        let mut h = Harness::unstarted(files, reversed);
        h.exec.start();
        h.work();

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
            fs::write(dir.join(name), text).unwrap();
        }
        let state = State {
            now: Instant::now(),
            watches: Vec::new(),
            services: BTreeMap::new(),
            started: 0,
            asked: 0,
            mark: "",
        };
        let fonts = Fonts {
            cell: CELL,
            line: LINE,
        };
        let world = Arc::new(Fake {
            dir: dir.clone(),
            fonts,
            state: Mutex::new(state),
        });
        let exec = Exec::new(world.clone(), dir, (WIDTH, HEIGHT), reversed);

        Harness {
            exec,
            world,
            reversed,
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.world.dir.join(name)
    }

    pub fn text_area(&self, name: &str) -> AreaRef {
        text_area(self.path(name))
    }

    /// Работа полос и подписок до тишины.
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

    /// Файл в левой панели, в правой - с `right`.
    pub fn open(&mut self, name: &str, right: bool) {
        let path = self.path(name);
        self.exec.send(PanesMsg::Open { path, right });
        self.work();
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

    /// Нажатие: "Ctrl+Z", "Esc", "x".
    pub fn key(&mut self, name: &str) {
        let (mut ctrl, mut shift, mut rest) = (false, false, name);
        while let Some((before, after)) = rest.split_once('+').filter(|(it, _)| !it.is_empty()) {
            ctrl |= before == "Ctrl";
            shift |= before == "Shift";
            rest = after;
        }
        let sign = rest.chars().next().unwrap().to_ascii_lowercase();
        let key = match rest {
            "Enter" => KeyName::Enter,
            "Tab" => KeyName::Tab,
            "Esc" => KeyName::Esc,
            "Backspace" => KeyName::Backspace,
            "Left" => KeyName::Left,
            "Right" => KeyName::Right,
            "Up" => KeyName::Up,
            "Down" => KeyName::Down,
            "PageDown" => KeyName::PageDown,
            _ => sign
                .to_digit(10)
                .map_or(KeyName::Letter(sign), |it| KeyName::Digit(it as u8)),
        };
        let typed = (rest.chars().count() == 1 && !ctrl).then_some(rest);
        self.exec.key(Stroke { ctrl, shift, key }, typed);
        self.work();
    }

    /// Точка области: ряд и ячейка.
    pub fn at(&self, area: &AreaRef, row: usize, cell: usize) -> Point {
        let place = crate::exec::place_of(&self.exec, area).unwrap();
        assert!(!place.is_empty(), "область {area:?} скрыта");

        Point {
            x: place.x + (cell as f64 + 0.5) * CELL,
            y: place.y + (row as f64 + 0.5) * LINE,
        }
    }

    pub fn click(&mut self, area: &AreaRef, row: usize, cell: usize) {
        let at = self.at(area, row, cell);
        self.press(at, Button::Left);
    }

    pub fn press(&mut self, at: Point, button: Button) {
        // Нажатия сценария - не двойные.
        self.pass(Duration::from_secs(1));
        self.exec.press(at, button);
        self.work();
    }

    /// Указатель над местом текста.
    pub fn point(&mut self, name: &str, row: usize, cell: usize) {
        let at = self.at(&self.text_area(name), row, cell);
        self.exec.pointer(at);
    }

    pub fn close_button(&mut self) {
        self.press(
            Point {
                x: WIDTH - 5.0,
                y: 5.0,
            },
            Button::Left,
        );
    }

    pub fn menu_button(&mut self) {
        self.press(Point { x: 5.0, y: 5.0 }, Button::Left);
    }

    pub fn pass(&mut self, time: Duration) {
        self.world.state().now += time;
        self.exec.wake();
        self.work();
    }

    /// Файл сменили снаружи, слежка ещё молчит.
    pub fn rewrite(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    /// Слежка сказала о переменах.
    pub fn watched(&mut self, names: &[&str]) {
        let paths: Vec<PathBuf> = names.iter().map(|name| self.path(name)).collect();
        let feeds = self.world.state().watches.clone();
        feeds.iter().for_each(|feed| feed.send(paths.clone()));
    }

    pub fn change_on_disk(&mut self, name: &str, text: &str) {
        self.rewrite(name, text);
        self.watched(&[name]);
        self.work();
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

    pub fn panic_in(&mut self, part: Part, at: At) {
        self.exec.bomb = Some((part, at));
    }
}
