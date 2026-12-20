//! Двойной прогон (`tools/replay`): исполняет записи `replay/*.txt` и пишет наблюдаемое теми же
//! словами, что `crates/pepe/src/app/replay.rs`. `PEPE_REPLAY=<каталог итогов>` - для сравнения
//! `frame-diff`. Чего у редактора ещё нет - в `WAITS`; шаг, который исполнить нечем, - паника.

use std::{collections::BTreeSet, fs, path::Path, time::Duration};

use pepe_lib::{
    config::settings,
    keymap::pressed::{Pressed, press},
    lsp::registry,
    session::projects::session_name,
};
use pepe_replay::{
    Button as Finger, Entry, FONTS, Frame, Outcome, Place, Record, Step, Wait,
    What::{self, Field, Job},
};
use pepe_ui::paint::{FONT_SIZE, FontBase, drawn};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    harness::{Harness, Recorded, mods},
    probes::WitnessMsg,
    windows,
};
use crate::{
    config::{msg::ConfigMsg, view::Style},
    exec::{
        Part, WindowOp,
        input::{Button, Mods},
        view::{Point, Window, WindowView},
        work::{Lane, Taken},
    },
    panes::view::Shown,
    popup::msg::Ask,
    texts::view::{Caret, Text, peeked},
    viewers::view::{Viewed, ViewedView},
};

/// Все записи.
const ALL: &str = "*";

/// Чего нет: запись, что именно, задача плана, причина. Задача, которая это делает, убирает
/// свои строки.
const WAITS: &[(&str, What<&str>, &str, &str)] = &[
    (
        ALL,
        Field("авторы"),
        "П18",
        "навсегда: у main это флаг колонки и без git, next публикует колонку только у текста с авторами",
    ),
    (
        ALL,
        Job("состояния файлов"),
        "П18",
        "навсегда: main спрашивает git о состояниях и у каталога без репозитория, next - только у репозитория (decisions.md, p18)",
    ),
    (
        "git-ветки",
        Field("список"),
        "П18",
        "навсегда: строки окошка веток - внутри `Vcs`, не публикуются; сверяются точками кадров, они совпали во всех кадрах записи",
    ),
    (
        "подсказка-у-слова",
        Job("подсказка"),
        "П16",
        "навсегда: строки подсказки раскладываются в ответе - ответ из памяти виден сразу, у main это поток",
    ),
    (
        "указатель-ползунок",
        Job("запись настроек"),
        "П23",
        "навсегда: запись сеанса и запись настроек - одна полоса записи по порядку, у main - два потока; настройки пишутся следом за сеансом",
    ),
    (
        "подсказка-сервера",
        Job("подсказка"),
        "П16",
        "навсегда: строки подсказки раскладываются в ответе - ответ из памяти виден сразу, у main это поток",
    ),
    (
        "диск-закрыть-окно",
        What::At("статус", "клавиша Enter"),
        "П13",
        "навсегда: у main строка \"закроется после записи\" - у Guard, вне Notice, которое пишет запись; на экране то же, кадры совпали",
    ),
    (
        "диск-кодировка",
        What::At("статус", "работа"),
        "П13",
        "навсегда: у main отказ записи - у Guard, вне Notice, которое пишет запись; на экране то же, кадры совпали",
    ),
    (
        "поиск-мышью",
        What::At("вкладки", "клавиша Esc"),
        "П8",
        "навсегда: design.md 6.2 - правка снимает метку временного текста, правленый в предпросмотре и отменённый остаётся вкладкой; у main без правок закрывается",
    ),
    (
        "поиск-мышью",
        What::At("текст src/b.txt", "клавиша Esc"),
        "П8",
        "то же: временный текст остаётся",
    ),
    (
        "поиск-мышью",
        What::At("курсоры src/b.txt", "клавиша Esc"),
        "П8",
        "то же: временный текст остаётся",
    ),
];

/// Имена работ: места запросов и то, что пишет main.
const JOBS: [(&str, &str); 7] = [
    ("dir", "чтение каталога"),
    ("open", "открытие файла"),
    ("check", "сверка с диском"),
    ("take", "перечитать файл"),
    ("reread", "перечитать файл"),
    ("place lines", "строки мест"),
    ("namespace", "пространство имён"),
];

/// То же у полосы поиска.
const SEARCHES: [(&str, &str); 5] = [
    ("find", "поиск в файле"),
    ("grep", "поиск по проекту"),
    ("walk", "индекс файлов"),
    ("rank", "ранжирование"),
    ("swap", "замена по проекту"),
];

/// Работы `Session`: место и имя потока main.
pub const SESSION: &[(&str, &str)] = &[
    ("rescue", "поиск спасённого"),
    ("read", "чтение сеанса"),
    ("recent", "список недавних"),
    ("recent-kept", "недавние проекты"),
    ("kept", "запись сеанса"),
    ("forget", "восстановление"),
    ("choose", "фоновая работа"),
];

/// Имя потока main у работы `Session` с местом `name`.
pub fn session_work(name: &str) -> Option<&'static str> {
    SESSION
        .iter()
        .find(|(own, _)| *own == name)
        .map(|(_, main)| *main)
}

/// Имя работы в итогах; уведомления серверам языков не показываются.
fn job(taken: &Taken) -> Option<&'static str> {
    match (taken.lane(), taken.name()) {
        // Страницы PDF рисует поток его чтения: у main это не работа.
        (Lane::Server(_) | Lane::Pages, _) => None,
        (Lane::Tools, Some("server")) => Some("сервер языка"),
        // Окно просмотра в main - не работа, а просьба окну.
        (Lane::Tools, Some("launch")) => None,
        (Lane::Tools, Some("checks")) => Some("проверки"),
        (Lane::Tools, Some(name)) if session_work(name).is_some() => session_work(name),
        (Lane::Tools, Some("connections")) => Some("подключения"),
        (Lane::Tools, Some(_)) => Some("проверка окружения"),
        (Lane::Tools, None) => Some("установка"),
        (Lane::Writes, Some(name)) if session_work(name).is_some() => session_work(name),
        (Lane::Writes, Some("settings")) => Some("запись настроек"),
        (Lane::Writes, _) => Some("запись файлов"),
        (Lane::Highlight, Some("preview")) => Some("предпросмотр"),
        (Lane::Highlight, _) => Some("подсветка"),
        (Lane::Clipboard, _) => Some("чтение буфера"),
        (Lane::Search, name) => {
            let name = name.expect("у поиска есть место");
            let known = SEARCHES.iter().find(|(own, _)| *own == name);

            Some(known.unwrap_or_else(|| panic!("поиска `{name}` нет")).1)
        }
        (Lane::Files, name) => Some(match name.expect("у работы с файлами есть место")
        {
            "create" => "создание",
            "places" => "проверка мест",
            "transfer" => "перенос",
            "trash" => "корзина",
            "undo" => "отмена",
            other => panic!("работы `{other}` нет"),
        }),
        (Lane::Git, name) => Some(match name.expect("у git есть место") {
            "blame" => "авторы строк",
            "status" => "состояния файлов",
            "heads" => "текущая ветка",
            "reviewed" => "файлы просмотра",
            "diff" => "изменённые строки",
            "known" => "ветки",
            // Ветки с сервера в main - та же работа, что известные локально.
            "served" => return None,
            "switch" => "переход на ветку",
            "view" => "просмотр ветки",
            other => panic!("работы git `{other}` нет"),
        }),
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

fn finger(button: Finger) -> Button {
    match button {
        Finger::Left => Button::Left,
        Finger::Right => Button::Right,
        Finger::Middle => Button::Middle,
        Finger::Back => Button::Back,
        Finger::Forward => Button::Forward,
    }
}

/// Просьба к окну словами main.
fn words(op: WindowOp) -> String {
    match op {
        WindowOp::DragResize(side) => format!("протяжка края {side:?}"),
        WindowOp::DragMove => "перенос окна".into(),
        WindowOp::Minimize => "свернуть".into(),
        WindowOp::ToggleMaximize => "развернуть или вернуть".into(),
    }
}

/// Часть редактора, которая падает на шаге `упал`.
fn part(name: &str) -> Part {
    match name {
        "тексты" => Part::Texts,
        "вкладки" => Part::Panes,
        "история" => Part::History,
        "закрытие" => Part::Guard,
        "раскладка" => Part::Layout,
        "подсказки" => Part::Hints,
        "серверы" => Part::Servers,
        "проверки" => Part::Diag,
        "настройки" => Part::Config,
        "экран настроек" => Part::Setup,
        "меню" => Part::Popup,
        "разбор" => Part::Parse,
        "диск" => Part::Disk,
        "поиск" => Part::Search,
        "дерево" => Part::Files,
        "файлы" => Part::FileOps,
        "чаты" => Part::Talk,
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
    /// Модификаторы шага `держать`.
    held: Mods,
    /// Точка указателя; `None` - в окне его ещё не было.
    at: Option<(f64, f64)>,
    size: (usize, usize),
    /// Просьбы к окну на последнем шаге.
    asked: Vec<String>,
    /// Слова последнего списка строки ввода.
    listed: String,
}

/// Исполняет `record` в каталоге `place` до шага, который ждёт; итог - в каталог `out`.
fn play(name: &str, record: &Record, place: &Path, out: &Path) {
    let mut out = Outcome::new(out).expect("каталог итога");
    let waits = waits(name);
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
        let root = place.join("scene");
        fs::create_dir_all(&root).expect("каталог проекта");
        for (name, text) in &record.files {
            let file = root.join(name);
            fs::create_dir_all(file.parent().expect("каталог")).expect("каталог");
            fs::write(file, text).expect("файл проекта");
        }
        if record.git {
            pepe_replay::init_git(&root);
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
        let title = crate::world::title(&root);
        let session = record
            .session
            .replace("<проект>", root.to_str().expect("путь"));
        let state = root.with_extension("state").join("sessions");
        fs::create_dir_all(&state).expect("каталог сеансов");
        fs::write(state.join(session_name(&root)), session).expect("файл сеанса");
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
        if let Some(text) = &record.clipboard {
            harness.foreign(text);
        }
        harness.exec.start();
        let (settings, problems) = settings::parse(&record.settings);
        assert!(problems.is_empty(), "{problems:?}");
        harness.exec.send(ConfigMsg::Settings(Box::new(settings)));
        // Каталог настроек - рядом с проектом, как у обвязки main.
        let file = place.join("config/settings.conf");
        fs::create_dir_all(file.parent().expect("каталог настроек")).expect("каталог настроек");
        fs::write(&file, &record.settings).expect("файл настроек записи");
        // Путь файла на экране - как у main: файл настроек этого окружения, не сцены.
        let home = pepe_lib::platform::home().unwrap_or_default();
        let shown = settings::path().map_or_else(String::new, |path| {
            pepe_lib::infra::dirs::shorten_home(&path, &home)
        });
        harness.exec.send(ConfigMsg::File {
            file: Some(file),
            home: None,
            shown,
        });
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
            held: Mods::NONE,
            at: None,
            size: (record.width as usize, record.height as usize),
            asked: vec![format!("заголовок {title:?}")],
            listed: String::new(),
        };
        // До первого движения main считает указатель в углу окна.
        player.harness.exec.pointer(Point::default());
        player.take();
        player.work();
        player.harness.release();
        player.take();
        player.work();

        player
    }

    /// Взятые работы ждут шага; проверка окружения без программ в записи не кончается, как у
    /// main.
    fn take(&mut self) {
        loop {
            let taken = self.harness.exec.take_works();
            let idle = |work: &Taken| work.name() == Some("survey") && !self.surveyed;
            // Уведомления и вопросы серверу языка у main уходят сразу, а не потоком.
            let (sent, jobs): (Vec<Taken>, Vec<Taken>) = (taken.into_iter())
                .filter(|work| !idle(work))
                .partition(|work| matches!(work.lane(), Lane::Server(_)));
            self.jobs.extend(jobs);
            if sent.is_empty() {
                return;
            }
            for work in sent {
                let done = work.run(&*self.harness.world);
                self.harness.exec.done(done);
            }
            while self.harness.exec.arrive() {}
        }
    }

    fn window(&self) -> WindowView {
        *self.harness.see::<Window>(&()).expect("окно")
    }

    /// Масштаб интерфейса и размер кода в пунктах; масштаба картинки нет.
    fn sizes(&self) -> String {
        let style = self.harness.see::<Style>(&()).expect("вид");
        let zoom = style.scale.ui / self.window().scale as f32;
        let code = (style.scale.code * zoom * FONT_SIZE * 10.0).round() / 10.0;

        format!("{:?}", (zoom, code, None::<f32>))
    }

    fn go(&mut self, at: (f64, f64)) -> Point {
        let (x, y) = at;
        if self.at.replace(at) != Some(at) {
            self.harness.exec.pointer(Point { x, y });
        }

        Point { x, y }
    }

    /// Событие `work` с зажатыми `names`: до него они нажаты, после - отпущены.
    fn held(&mut self, names: &str, work: impl FnOnce(&mut Harness)) {
        let (held, all) = (self.held, self.held.with(mods(names)));
        if all != held {
            self.harness.exec.modifiers(all);
        }
        work(&mut self.harness);
        if all != held {
            self.harness.exec.modifiers(held);
        }
    }

    fn key(&mut self, mut press: Pressed) {
        press.mods = press.mods.with(self.held);
        self.harness.exec.modifiers(press.mods);
        self.harness.exec.key(&press);
        self.harness.exec.modifiers(self.held);
    }

    fn roll(&mut self, at: (f64, f64), (delta, phase): (MouseScrollDelta, TouchPhase), mods: &str) {
        let at = self.go(at);
        self.held(mods, |h| h.exec.wheel(at, delta, phase));
    }

    /// Время идёт по срокам исполнителя, пока ничего не едет; кадр доезда - один, в конце.
    fn wait(&mut self, time: Duration) {
        let h = &mut self.harness;
        let end = h.exec.now() + time;
        while let Some(at) = h.exec.next_due().filter(|at| *at <= end)
            && at > h.exec.now()
        {
            h.pass(at - h.exec.now());
        }
        h.pass(end - h.exec.now());
    }

    fn step(&mut self, step: &Step) {
        let h = &mut self.harness;
        match step {
            Step::Key { stroke, russian } => self.key(match russian {
                true => press::pressed_ru(stroke),
                false => press::pressed(stroke),
            }),
            Step::Type(text) => {
                for sign in text.chars() {
                    match sign {
                        '\n' => self.key(press::pressed("Enter")),
                        '\t' => self.key(press::pressed("Tab")),
                        sign => self.harness.exec.key(&press::text(&sign.to_string())),
                    }
                    // Работа, начатая каждым знаком, в списке своя, как у main.
                    self.take();
                }
            }
            Step::Move(at) => _ = self.go(*at),
            Step::Press { at, button, mods } => {
                let at = self.go(*at);
                self.held(mods, |h| h.exec.press(at, finger(*button)));
            }
            Step::Release { at, button } => {
                let at = self.go(*at);
                self.harness.exec.release(at, finger(*button));
            }
            Step::Hold(names) => {
                self.held = mods(names);
                self.harness.exec.modifiers(self.held);
            }
            Step::Pinch { at, by } => {
                self.go(*at);
                let phase = match by {
                    Some(_) => TouchPhase::Moved,
                    None => TouchPhase::Ended,
                };
                self.harness.exec.pinch(by.unwrap_or_default(), phase);
            }
            Step::Leave => {
                self.at = None;
                h.exec.pointer_left();
            }
            Step::Resize(width, height) => {
                self.size = (*width as usize, *height as usize);
                let window = WindowView {
                    width: (*width).into(),
                    height: (*height).into(),
                    ..self.window()
                };
                self.harness.exec.window(window);
            }
            Step::Click {
                at,
                button,
                mods,
                times,
            } => {
                let at = self.go(*at);
                for _ in 0..*times {
                    self.held(mods, |h| h.exec.press(at, finger(*button)));
                    self.harness.exec.release(at, finger(*button));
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
            Step::Time(millis) => self.wait(Duration::from_millis(*millis)),
            Step::Work(None) => self.work(),
            Step::Write { path, text } => {
                let file = h.path(path);
                let appeared = !file.exists();
                fs::create_dir_all(file.parent().expect("каталог")).expect("каталог");
                fs::write(file, text).expect("файл записан");
                self.changed(&[(path, appeared)]);
            }
            Step::Remove(path) => {
                let file = h.path(path);
                let removed = match file.is_dir() {
                    true => fs::remove_dir_all(file),
                    false => fs::remove_file(file),
                };
                removed.expect("удалено");
                self.changed(&[(path, true)]);
            }
            Step::Rename(from, to) => {
                fs::rename(h.path(from), h.path(to)).expect("перенесено");
                self.changed(&[(from, true), (to, true)]);
            }
            Step::Focus(focused) => {
                let focused = *focused;
                let window = self.window();
                self.harness.exec.window(WindowView { focused, ..window });
            }
            Step::Close => h.exec.close_requested(),
            Step::Window(name) => {
                h.exec.fell(Part::Popup);
                let question = windows::window(name, &h.path(""));
                h.exec
                    .send(WitnessMsg::Pop(Box::new(Ask::Question(question))));
            }
            Step::Menu(name) => {
                h.exec.fell(Part::Popup);
                let listing = windows::listing(name, &h.path(""));
                h.exec.send(WitnessMsg::Pop(Box::new(Ask::Menu(listing))));
            }
            Step::Fall(name) => h.exec.fell(part(name)),
            Step::Replies => _ = h.release(),
            Step::Said(said) => {
                let said = said.replace("<проект>", &self.address);
                let said: serde_json::Value = serde_json::from_str(&said).expect("JSON");
                h.said(&said);
                while h.exec.arrive() {}
            }
            Step::Work(Some(name)) => self.work_on(name),
            Step::Lost(_) => panic!("шаг исполнить нечем: {step:?}"),
            Step::Frame(_) => unreachable!("кадр берёт `play`"),
        }
        self.take();
        let asked = self.harness.exec.take_window();
        self.asked = asked.into_iter().map(words).collect();
    }

    /// Слежка за диском сообщила о переменах; с каждой - сменилось ли само имя.
    fn changed(&mut self, names: &[(&str, bool)]) {
        self.harness.watched_as(names);
        while self.harness.exec.arrive() {}
    }

    /// Работа с именем `name` по порядку, пока её не станет; прочая ждёт.
    fn work_on(&mut self, name: &str) {
        loop {
            let (named, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.jobs)
                .into_iter()
                .partition(|work| job(work) == Some(name));
            self.jobs = rest;
            let idle = named.is_empty();
            for work in named {
                let done = work.run(&*self.harness.world);
                self.harness.exec.done(done);
            }
            let arrived = self.harness.exec.arrive();
            self.take();
            if idle && !arrived {
                return;
            }
        }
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
    fn seen(&mut self) -> Vec<(String, String)> {
        let h = &self.harness;
        let prompted = h.prompted(&self.listed);
        self.listed.clone_from(&prompted[1].1);
        let root = h.path("");
        let short = |path: &Path| {
            let path = path.strip_prefix(&root).unwrap_or(path);

            path.display().to_string()
        };
        let shown = h.see::<Shown>(&()).expect("панели");
        let peeked = peeked(&h.exec.seen());
        let rows = h.exec.rows();
        let tab = |(side, path): (usize, &std::path::PathBuf)| {
            let text = h.see::<Text>(path).expect("текст вкладки");
            let on = match peeked.filter(|path| h.see::<Text>(path).is_some()) {
                // Показанной вкладкой main делает файл предпросмотра (4.6).
                Some(peeked) => peeked == path,
                None => shown.shown[side].as_ref() == Some(path),
            };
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
        let popups = h.popups().into_iter().chain(prompted);
        seen.extend(popups.map(|(name, words)| (name.to_owned(), words)));
        let notice = h
            .notice()
            .map_or(String::new(), |(text, _)| text.to_owned());
        seen.push(("статус".into(), notice));
        let screen = h.see::<crate::setup::view::Screen>(&()).map(|it| it.at);
        seen.push(("настройки".into(), format!("{screen:?}")));
        seen.push(("масштаб".into(), self.sizes()));
        seen.push(("перенос".into(), h.wrapped().to_string()));
        seen.push(("дерево".into(), h.tree_words()));
        seen.push(("панель".into(), h.panel_words()));
        seen.push(("подсказка".into(), h.signed()));
        seen.push(("работа".into(), h.sign()));
        let copied = h.copied().unwrap_or_default();
        seen.push(("буфер".into(), format!("{copied:?}")));
        // Идёт ли распаковка показанного архива, как `Option<bool>` main.
        let shown = h.see::<Shown>(&()).and_then(|it| it.active()).cloned();
        let archive = shown.and_then(|path| match h.see::<Viewed>(&path) {
            Some(ViewedView::Archive { unpacking, .. }) => Some(*unpacking),
            _ => None,
        });
        seen.push(("распаковка".into(), format!("{archive:?}")));
        seen.push(("выход".into(), h.exec.closed().to_string()));
        seen.push(("указатель".into(), h.exec.cursor().name().into()));
        seen.push(("окно".into(), self.asked.join(", ")));
        let mut jobs: Vec<_> = self.jobs.iter().filter_map(job).collect();
        // Сколькими потоками читаются каталоги, снаружи не видно.
        jobs.dedup_by(|a, b| a == b && *a == "чтение каталога");
        seen.push(("работы".into(), jobs.join(", ")));
        seen.extend(pepe_replay::files(&root));
        // Корень проекта в сказанном - `<проект>`, каталог настроек - `<настройки>`, как у main.
        let dir = root.display().to_string();
        let config = root.with_file_name("config").display().to_string();
        for (_, value) in &mut seen {
            *value = value.replace(dir.trim_end_matches('/'), "<проект>");
            *value = value.replace(&config, "<настройки>");
        }

        seen
    }
}

/// Записи расхождений, найденных случайными прогонами: ждут починки, в сверку не входят.
const FOUND: &str = "../../replay/ошибки";

/// Запись `replay/ошибки/<name>.txt` исполнена: наблюдаемое и кадр после последнего шага. Место -
/// той же длины, что у случайных прогонов: путь проекта бывает виден в окне.
pub(super) fn played(name: &str) -> (std::collections::BTreeMap<String, String>, Frame) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(FOUND);
    let text = fs::read_to_string(path.join(format!("{name}.txt"))).expect("запись");
    let record = pepe_replay::parse(&text).expect("запись разобрана");
    let place = Place::take("pepe-random-s");
    let _ = fs::remove_dir_all(&place.dir);
    pepe_core::local_revisions(1);
    let mut player = Player::new(&record, &place.dir);
    for (_, step) in &record.steps {
        if !matches!(step, Step::Frame(_)) {
            player.step(step);
        }
    }

    (player.seen().into_iter().collect(), player.picture())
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
    let own = WAITS.iter().filter(|_| pepe_replay::own_records());
    for (record, ..) in own {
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
