//! Двойной прогон (`tools/replay`): исполняет записи `replay/*.txt` и пишет наблюдаемое теми же
//! словами, что `crates/pepe/src/app/replay.rs`. `PEPE_REPLAY=<каталог итогов>` - для сравнения
//! `frame-diff`. Чего у редактора ещё нет - в `WAITS`; шаг, который исполнить нечем, - паника.

use std::{collections::BTreeSet, fs, path::Path, time::Duration};

use pepe_lib::{config::settings, lsp::registry};
use pepe_replay::{
    Button as Finger, Entry, FONTS, Frame, Outcome, Place, Record, Step, Wait,
    What::{self, At, Field, Job, Shot, Step as Till},
};
use pepe_ui::paint::{FontBase, drawn};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::harness::{Harness, Recorded};
use crate::{
    config::msg::ConfigMsg,
    exec::{
        Part,
        input::{Button, Cursor},
        place_of,
        view::{AreaId, Point, Rect, Stack, Standing, Window, WindowView, Working},
        work::{Lane, Taken},
    },
    panes::view::{Shown, text_area},
    popup::view::Dialog,
    texts::view::{Caret, Text},
};

/// Все записи.
const ALL: &str = "*";

/// Чего нет: запись, что именно, задача плана, причина. Задача, которая это делает, убирает
/// свои строки.
const WAITS: &[(&str, What<&str>, &str, &str)] = &[
    (ALL, Field("строка"), "П14", "строка поиска - упрощённая"),
    (ALL, Field("список"), "П14", "найденного списком нет"),
    (ALL, Field("меню"), "П6", "меню - упрощённое"),
    (ALL, Field("окошко"), "П6", "окошки - упрощённые"),
    (ALL, Field("настройки"), "П21", "экрана настроек нет"),
    (ALL, Field("дерево"), "П8", "дерева нет"),
    (ALL, Field("перенос"), "П11", "переключателя переноса нет"),
    (ALL, Field("масштаб"), "П11", "размер кода не меняется"),
    (ALL, Field("подсказка"), "П16", "подписи вызова нет"),
    (ALL, Field("панель"), "П8", "панели файлов нет"),
    (ALL, Field("авторы"), "П18", "git нет"),
    (ALL, Field("распаковка"), "П19", "архивов нет"),
    (ALL, Field("буфер"), "П11", "буфера обмена нет"),
    (ALL, Field("окно"), "П23", "заголовка окна нет"),
    (ALL, At("указатель", "начало"), "П4", "краёв окна нет"),
    (ALL, Job("состояния файлов"), "П18", "git нет"),
    (ALL, Job("запись сеанса"), "П23", "сеанса нет"),
    (
        "вкладки-две-панели",
        Till("начало"),
        "П12",
        "вкладки не тянутся, панели не делятся",
    ),
    ("вопрос-о-диске", Shot("*"), "П6", "окошко другого размера"),
    (
        "вопрос-о-диске",
        Field("вопрос"),
        "П6",
        "имя файла - в заголовке",
    ),
    (
        "вопрос-о-диске",
        Till("указатель 600 240"),
        "П6",
        "окошко другого размера",
    ),
    ("дерево-протяжка", Till("начало"), "П8", "дерева нет"),
    (
        "меню",
        Till("начало"),
        "П23",
        "меню проекта, дерева и вкладок нет",
    ),
    (
        "подсказка-сервера",
        Till("клавиша End"),
        "П4",
        "клавиши нет",
    ),
    ("поиск-файла", Till("начало"), "П14", "поиска файла нет"),
    ("текст-правка", Till("клавиша End"), "П4", "клавиши нет"),
    (
        "текст-прокрутка",
        Till("клавиша Ctrl+End"),
        "П4",
        "клавиши нет",
    ),
    (
        "текст-прокрутка-с-переносом",
        Till("начало"),
        "П20",
        "предпросмотра справа нет",
    ),
    (
        "язык-markdown",
        Job("предпросмотр"),
        "П20",
        "предпросмотра справа нет",
    ),
    (
        "язык-markdown",
        What::Place([577, 74, 900, 576]),
        "П20",
        "предпросмотра справа нет",
    ),
    (
        "текст-свёртки",
        Till("указатель 722 220"),
        "П4",
        "знак свёртки не нажимается",
    ),
    (
        "текст-широкие-знаки",
        Till("клавиша Shift+Right"),
        "П4",
        "сочетания нет",
    ),
    (
        "текст-широкие-знаки-x2",
        Till("клавиша Ctrl+Alt+Down"),
        "П4",
        "сочетания нет",
    ),
];

/// Чужие места вокруг текста: панель файлов, вкладки.
fn around(text: Rect, window: WindowView) -> [Wait; 2] {
    let head = 38.0 * window.scale;
    let below = text.y + text.height;
    let places = [
        ((0.0, head, text.x, below), "П8", "панели файлов нет"),
        ((text.x, head, window.width, text.y), "П12", "вкладок нет"),
    ];

    places.map(|((left, top, right, bottom), task, reason)| Wait {
        what: What::Place([left, top, right, bottom].map(|side| side as usize)),
        task: task.into(),
        reason: reason.into(),
    })
}

/// Имена работ: места запросов и то, что пишет main.
const JOBS: [(&str, &str); 3] = [
    ("open", "открытие файла"),
    ("check", "сверка с диском"),
    ("take", "перечитать файл"),
];

/// Имя работы в итогах; уведомления серверам языков не показываются.
fn job(taken: &Taken) -> Option<&'static str> {
    match (taken.lane(), taken.name()) {
        (Lane::Server(_), _) => None,
        (Lane::Tools, Some("server")) => Some("сервер языка"),
        (Lane::Tools, Some(_)) => Some("проверка окружения"),
        (Lane::Tools, None) => Some("установка"),
        (Lane::Board, _) => Some("буфер обмена"),
        (Lane::Writes, _) => Some("запись файлов"),
        (Lane::Highlight, _) => Some("подсветка"),
        (Lane::Reads, name) => {
            let name = name.expect("у чтения есть место");
            let known = JOBS.iter().find(|(own, _)| *own == name);

            Some(
                known
                    .unwrap_or_else(|| panic!("работы `{name}` нет в JOBS"))
                    .1,
            )
        }
    }
}

/// Часть редактора, которая падает на шаге `упал`.
fn part(name: &str) -> Part {
    match name {
        "тексты" => Part::Texts,
        "вкладки" => Part::Panes,
        "закрытие" => Part::Guard,
        "раскладка" => Part::Layout,
        "подсказки" => Part::Hints,
        "серверы" => Part::Servers,
        "настройки" => Part::Config,
        "меню" => Part::Popup,
        "разбор" => Part::Parse,
        "диск" => Part::Disk,
        "поиск" => Part::Search,
        _ => panic!("части `{name}` нет"),
    }
}

fn waits(name: &str) -> Vec<Wait> {
    let own = WAITS
        .iter()
        .filter(|(record, ..)| [ALL, name].contains(record));

    own.map(|(_, what, task, reason)| Wait {
        what: what.owned(),
        task: (*task).into(),
        reason: (*reason).into(),
    })
    .collect()
}

/// Исполнение одной записи.
struct Player {
    harness: Harness,
    /// Взятые работы: ждут шага `работа`.
    jobs: Vec<Taken>,
    /// Программы машины названы в записи.
    surveyed: bool,
    /// Корень проекта, как он пишется в JSON.
    address: String,
    /// Точка указателя; `None` - в окне его ещё не было.
    at: Option<(f64, f64)>,
    size: (usize, usize),
}

/// Исполняет `record` в каталоге `place` до шага, который ждёт; итог - в каталог `out`.
fn play(name: &str, record: &Record, place: &Path, out: &Path) {
    let mut out = Outcome::new(out).expect("каталог итога");
    let mut waits = waits(name);
    let stop = waits.iter().find_map(|wait| match &wait.what {
        What::Step(step) => Some(step.clone()),
        _ => None,
    });
    let stop = stop.as_deref();
    if stop != Some("начало") {
        let steps = record.steps.iter();
        let ready = steps.take_while(|(line, _)| Some(line.as_str()) != stop);
        let ready: Vec<_> = ready.collect();
        assert!(
            stop.is_none() || ready.len() < record.steps.len(),
            "{name}: шага `{}` нет",
            stop.unwrap_or_default()
        );
        pepe_core::local_revisions(1);
        let mut player = Player::new(record, place);
        waits.extend(around(player.text(), player.window()));
        let mut seen = player.seen();
        seen.insert(0, ("шрифты".into(), pepe_replay::fonts()));
        out.step("начало", seen);
        for (number, (line, step)) in ready.into_iter().enumerate() {
            // Вывод виден только у упавшего теста.
            println!("{name}, шаг {}: {line}", number + 1);
            assert!(!player.harness.exec.closed(), "окно закрыто, а шаги есть");
            if let Step::Frame(name) = step {
                out.frame(name, &player.picture()).expect("кадр записан");
                continue;
            }
            player.step(step);
            out.step(line, player.seen());
        }
    }
    out.waits(&waits).expect("ждущее записано");
    out.finish().expect("итог записан");
}

impl Player {
    fn new(record: &Record, place: &Path) -> Player {
        let none = !record.git && record.clipboard.is_none();
        assert!(none, "git и буфера нет");
        let root = place.join("scene");
        fs::create_dir_all(&root).expect("каталог проекта");
        for (name, text) in &record.files {
            let file = root.join(name);
            fs::create_dir_all(file.parent().expect("каталог")).expect("каталог");
            fs::write(file, text).expect("файл проекта");
        }
        let window = WindowView {
            width: record.width.into(),
            height: record.height.into(),
            scale: record.scale,
            maximized: false,
            focused: true,
        };
        let address = serde_json::to_string(&root.display().to_string()).expect("строка");
        let address = address.trim_matches('"').to_owned();
        let placed = |said: &str| said.replace("<проект>", &address);
        let mut harness = Harness::of(root, window, false);
        let servers = record.servers.iter().map(|server| {
            let module = registry::module(&server.language).expect("модуль языка");
            let replies = server.replies.iter().map(|(method, said)| {
                let said = serde_json::from_str(&placed(said)).expect("ответ сервера - JSON");

                (method.clone(), said)
            });

            (module, replies.collect())
        });
        harness.record(Recorded {
            programs: record.programs.clone().unwrap_or_default(),
            servers: servers.collect(),
        });
        harness.exec.start();
        let (settings, problems) = settings::parse(&record.settings);
        assert!(problems.is_empty(), "{problems:?}");
        harness.exec.send(ConfigMsg::Settings(Box::new(settings)));
        let mut fonts = FontBase::new();
        for path in FONTS {
            fonts.load_font_file(path).expect("шрифт прочитан");
        }
        harness.exec.system_fonts(&fonts);
        let mut player = Player {
            harness,
            jobs: Vec::new(),
            surveyed: record.programs.is_some(),
            address,
            at: None,
            size: (record.width as usize, record.height as usize),
        };
        player.take();
        player.open(&record.session);
        player.work();
        player.harness.release();
        player.take();
        player.work();

        player
    }

    /// Файлы прошлого сеанса.
    fn open(&mut self, session: &str) {
        for line in session.lines() {
            match line.split_once(" <проект>/") {
                Some(("tab" | "shown", name)) => self.harness.ask_open(name, false),
                _ => panic!("строки сеанса `{line}` исполнить нечем"),
            }
            self.take();
            self.work();
        }
    }

    /// Взятые работы ждут шага; проверка окружения без программ в записи не кончается, как у
    /// main.
    fn take(&mut self) {
        let taken = self.harness.exec.take_works().into_iter();
        let idle = |work: &Taken| work.name() == Some("survey") && !self.surveyed;

        self.jobs.extend(taken.filter(|work| !idle(work)));
    }

    /// Место показанного текста.
    fn text(&self) -> Rect {
        let h = &self.harness;
        let shown = h.see::<Shown>(&()).and_then(|shown| shown.active());

        place_of(&h.exec, &text_area(shown.expect("текст показан").clone())).expect("место")
    }

    fn window(&self) -> WindowView {
        *self.harness.see::<Window>(&()).expect("окно")
    }

    fn go(&mut self, at: (f64, f64)) -> Point {
        let (x, y) = at;
        if self.at.replace(at) != Some(at) {
            self.harness.exec.pointer(Point { x, y });
        }

        Point { x, y }
    }

    fn press(&mut self, at: (f64, f64), button: Finger, mods: &str) {
        assert!(mods.is_empty(), "нажатия с {mods} нет");
        let at = self.go(at);
        let button = match button {
            Finger::Left => Button::Left,
            Finger::Right => Button::Right,
            _ => panic!("кнопки {button:?} нет"),
        };
        self.harness.exec.press(at, button);
    }

    fn roll(&mut self, at: (f64, f64), (delta, phase): (MouseScrollDelta, TouchPhase), mods: &str) {
        assert!(mods.is_empty(), "колеса с {mods} нет");
        let at = self.go(at);
        self.harness.exec.wheel(at, delta, phase);
    }

    fn step(&mut self, step: &Step) {
        let h = &mut self.harness;
        match step {
            Step::Key { stroke, russian } => {
                assert!(!russian, "русской раскладки нет");
                h.key(stroke);
            }
            Step::Type(text) => {
                for sign in text.chars() {
                    match sign {
                        '\n' => h.key("Enter"),
                        '\t' => h.key("Tab"),
                        sign => h.key(&sign.to_string()),
                    }
                }
            }
            Step::Move(at) => _ = self.go(*at),
            Step::Press { at, button, mods } => self.press(*at, *button, mods),
            Step::Click {
                at,
                button,
                mods,
                times,
            } => {
                for _ in 0..*times {
                    self.press(*at, *button, mods);
                }
            }
            Step::Wheel {
                at,
                across,
                along,
                mods,
            } => {
                let delta = MouseScrollDelta::LineDelta(*across, *along);
                self.roll(*at, (delta, TouchPhase::Moved), mods);
            }
            Step::Touch { at, by, mods } => {
                let delta = MouseScrollDelta::PixelDelta(by.unwrap_or_default().into());
                let phase = match by {
                    Some(_) => TouchPhase::Moved,
                    None => TouchPhase::Ended,
                };
                self.roll(*at, (delta, phase), mods);
            }
            Step::Time(millis) => h.pass(Duration::from_millis(*millis)),
            Step::Work(None) => self.work(),
            Step::Write { path, text } => {
                let file = h.path(path);
                fs::create_dir_all(file.parent().expect("каталог")).expect("каталог");
                fs::write(file, text).expect("файл записан");
                self.changed(&[path]);
            }
            Step::Remove(path) => {
                let file = h.path(path);
                let removed = match file.is_dir() {
                    true => fs::remove_dir_all(file),
                    false => fs::remove_file(file),
                };
                removed.expect("удалено");
                self.changed(&[path]);
            }
            Step::Rename(from, to) => {
                fs::rename(h.path(from), h.path(to)).expect("перенесено");
                self.changed(&[from, to]);
            }
            Step::Focus(focused) => {
                let focused = *focused;
                let window = self.window();
                self.harness.exec.window(WindowView { focused, ..window });
            }
            Step::Close => h.exec.close_requested(),
            Step::Fall(name) => h.exec.fell(part(name)),
            Step::Replies => _ = h.release(),
            Step::Said(said) => {
                let said = said.replace("<проект>", &self.address);
                let said: serde_json::Value = serde_json::from_str(&said).expect("JSON");
                h.said(&said);
                while h.exec.arrive() {}
            }
            Step::Hold(_) | Step::Release { .. } | Step::Work(Some(_)) | Step::Lost(_) => {
                panic!("шаг исполнить нечем: {step:?}")
            }
            Step::Frame(_) => unreachable!("кадр берёт `play`"),
        }
        self.take();
    }

    /// Слежка за диском сообщила о переменах.
    fn changed(&mut self, names: &[&str]) {
        self.harness.watched(names);
        while self.harness.exec.arrive() {}
    }

    /// Вся работа по порядку, пока не кончится.
    fn work(&mut self) {
        loop {
            let jobs = std::mem::take(&mut self.jobs);
            let idle = jobs.is_empty();
            for job in jobs {
                let done = job.run(&*self.harness.world);
                self.harness.exec.done(done);
            }
            let arrived = self.harness.exec.arrive();
            self.take();
            if idle && !arrived && self.jobs.is_empty() {
                return;
            }
        }
    }

    fn picture(&mut self) -> Frame {
        let (width, height) = self.size;
        let mut points = vec![0; width * height];
        drawn::clear();
        self.harness.exec.raster(&mut points, self.size);

        Frame {
            width,
            height,
            points,
            list: drawn::list().into_iter().map(Entry::from).collect(),
        }
    }

    /// Наблюдаемое: имена полей - как у main.
    fn seen(&self) -> Vec<(String, String)> {
        let h = &self.harness;
        let root = h.path("");
        let short = |path: &Path| {
            let path = path.strip_prefix(&root).unwrap_or(path);

            path.display().to_string()
        };
        let shown = h.see::<Shown>(&()).expect("панели");
        let rows = h.exec.rows();
        let tab = |(side, path): (usize, &std::path::PathBuf)| {
            let text = h.see::<Text>(path).expect("текст вкладки");
            let on = shown.shown[side].as_ref() == Some(path);
            let active = usize::from(shown.right) == side;
            let signs = [(text.dirty, "+"), (on && active, "*"), (on && !active, "'")];
            let signs = signs
                .into_iter()
                .filter_map(|(on, sign)| on.then_some(sign));

            short(path) + &signs.collect::<String>()
        };
        let row = |side: usize| {
            let tabs = rows[side].iter().map(|path| tab((side, path)));

            tabs.collect::<Vec<_>>().join(" ")
        };
        let mut seen = vec![("вкладки".to_owned(), row(0))];
        if !rows[1].is_empty() {
            seen.push(("вкладки справа".into(), row(1)));
        }
        for path in rows.iter().flatten() {
            let (name, text) = (short(path), &h.see::<Text>(path).expect("текст").snapshot);
            let lines: Vec<_> = (0..text.line_count()).map(|at| text.line(at)).collect();
            seen.push((format!("текст {name}"), format!("{:?}", lines.join("\n"))));
            let at = |cursor: pepe_core::Cursor| format!("{}:{}", cursor.line, cursor.column);
            let carets = h.see::<Caret>(path).expect("курсоры").carets.iter();
            let carets = carets.map(|&(from, to)| match from == to {
                true => at(from),
                false => format!("{}-{}", at(from), at(to)),
            });
            let carets = carets.collect::<Vec<_>>().join(" ");
            seen.push((format!("курсоры {name}"), carets));
        }
        seen.push(("вопрос".into(), self.question()));
        let notice = h
            .notice()
            .map_or(String::new(), |(text, _)| text.to_owned());
        seen.push(("статус".into(), notice));
        let sign = h.see::<Working>(&()).and_then(|signs| signs.first());
        let sign = sign.map_or(String::new(), |(sign, _)| format!("{sign:?}"));
        seen.push(("работа".into(), sign));
        seen.push(("выход".into(), h.exec.closed().to_string()));
        let cursor = match h.exec.cursor() {
            Cursor::Arrow => "default",
            Cursor::Text => "text",
            Cursor::Hand => "pointer",
        };
        seen.push(("указатель".into(), cursor.into()));
        let jobs: Vec<_> = self.jobs.iter().filter_map(job).collect();
        seen.push(("работы".into(), jobs.join(", ")));
        seen.extend(pepe_replay::files(&root));

        seen
    }

    /// Видимый вопрос о диске и его выбранная кнопка.
    fn question(&self) -> String {
        let h = &self.harness;
        let order = &h.see::<Stack>(&()).expect("области").order;
        let shown = order.iter().find_map(|area| match &area.area {
            AreaId::Standing(key) => {
                h.see::<Standing>(key)?;
                h.see::<Dialog>(&area.area)
            }
            _ => None,
        });

        shown.map_or(String::new(), |it| {
            format!("{:?} кнопка {}", it.title, it.chosen)
        })
    }
}

/// Исполняет все записи в месте прогонов `place`, итоги - в каталог `out`.
fn play_all(place: &str, out: &Path) {
    let place = Place::take(place);
    let records = pepe_replay::read(&pepe_replay::records()).expect("записи прочитаны");
    for (name, record) in &records {
        let _ = fs::remove_dir_all(&place.dir);
        play(name, record, &place.dir, &out.join(name));
    }
    let known: BTreeSet<&str> = records.iter().map(|(name, _)| name.as_str()).collect();
    for (record, ..) in WAITS {
        assert!(
            *record == ALL || known.contains(record),
            "записи {record} нет"
        );
    }
}

/// Итоги записей для сравнения; без `PEPE_REPLAY` - пропускается.
#[test]
fn replay() {
    if let Some(out) = std::env::var_os("PEPE_REPLAY") {
        play_all(Place::COMMON, Path::new(&out));
    }
}

/// Два прогона подряд и прогон в другом каталоге дают одни и те же байты.
#[test]
fn replay_is_the_same_twice_and_elsewhere() {
    let out = std::env::temp_dir().join(format!("pepe-next-replay-{}", std::process::id()));
    let places = [
        ("первый", Place::COMMON),
        ("второй", Place::COMMON),
        ("другой каталог", "pepe-next-replay-in-a-longer-place"),
    ];
    for (name, place) in places {
        play_all(place, &out.join(name));
    }
    let frame = Frame::read(&out.join("первый/текст-прокрутка"), "доезд-1").expect("кадр");
    assert!(frame.points.len() == 900 * 500 && frame.list.len() > 20);
    for (name, _) in &places[1..] {
        pepe_replay::assert_same(&out.join("первый"), &out.join(name));
    }
    let _ = fs::remove_dir_all(out);
}
