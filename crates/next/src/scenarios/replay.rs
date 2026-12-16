//! Двойной прогон (`tools/replay`): исполняет записи `replay/*.txt` и пишет наблюдаемое теми же
//! словами, что `crates/pepe/src/app/replay.rs`. `PEPE_REPLAY=<каталог итогов>` - для сравнения
//! `frame-diff`. Чего у редактора ещё нет - в `WAITS`; шаг, который исполнить нечем, - паника.

use std::{collections::BTreeSet, fs, path::Path, time::Duration};

use pepe_lib::{
    config::settings,
    keymap::pressed::{Pressed, press},
};
use pepe_replay::{
    Button as Finger, Entry, FONTS, Frame, Outcome, Place, Record, Step, Wait,
    What::{self, Field, Job, Step as Till},
};
use pepe_ui::paint::{FONT_SIZE, FontBase, Status, drawn};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    harness::{Harness, mods},
    probes::WitnessMsg,
    windows,
};
use crate::{
    config::{msg::ConfigMsg, view::Style},
    exec::{
        Part, WindowOp,
        input::{Button, Mods},
        place_of,
        view::{EDITOR, Point, Rect, Window, WindowView, Working},
        work::{Lane, Taken},
    },
    panes::view::Shown,
    popup::msg::Ask,
    status::view::STATUS,
    texts::{
        msg::{Cause, How, TextsMsg},
        view::{Caret, Text},
    },
};

/// Все записи.
const ALL: &str = "*";

/// Чего нет: запись, что именно, задача плана, причина. Задача, которая это делает, убирает
/// свои строки.
const WAITS: &[(&str, What<&str>, &str, &str)] = &[
    (ALL, Field("строка"), "П14", "строка поиска - упрощённая"),
    (ALL, Field("список"), "П14", "найденного списком нет"),
    (ALL, Field("настройки"), "П21", "экрана настроек нет"),
    (ALL, Field("дерево"), "П8", "дерева нет"),
    (ALL, Field("работа"), "П9", "окружение не проверяется"),
    (ALL, Field("подсказка"), "П16", "подписи вызова нет"),
    (ALL, Field("панель"), "П8", "панели файлов нет"),
    (ALL, Field("авторы"), "П18", "git нет"),
    (ALL, Field("распаковка"), "П19", "архивов нет"),
    (ALL, Job("состояния файлов"), "П18", "git нет"),
    (
        ALL,
        Job("запись настроек"),
        "П21",
        "файл настроек не пишется",
    ),
    (ALL, Job("запись сеанса"), "П23", "сеанса нет"),
    (
        "текст-буфер",
        What::Place([410, 576, 510, 600]),
        "П9",
        "окружение не проверяется",
    ),
    (
        "текст-переключение-переноса",
        What::Place([190, 576, 290, 600]),
        "П9",
        "окружение не проверяется",
    ),
    (
        "текст-свёртки",
        What::Place([174, 852, 310, 900]),
        "П9",
        "окружение не проверяется",
    ),
    (
        "текст-меню",
        What::Place([412, 109, 530, 168]),
        "П18",
        "git нет",
    ),
    (
        "текст-меню",
        What::Place([632, 109, 760, 168]),
        "П18",
        "git нет",
    ),
    ("дерево-протяжка", Till("начало"), "П8", "дерева нет"),
    (
        "текст-правка",
        Field("буфер"),
        "П11",
        "текст в буфер не копируется",
    ),
    (
        "вкладки-пусто",
        What::Place([12, 100, 100, 120]),
        "П9",
        "окружение не проверяется: окно ниже",
    ),
    (
        "вкладки-меню",
        What::Place([139, 580, 280, 600]),
        "П9",
        "окружение не проверяется: знак за сообщением",
    ),
    (
        "меню",
        Till("начало"),
        "П23",
        "меню проекта, дерева и вкладок нет",
    ),
    (
        "меню-с-данными",
        What::Place([340, 476, 440, 500]),
        "П9",
        "окружение не проверяется",
    ),
    (
        "меню-с-данными-x1.5",
        What::Place([510, 714, 660, 750]),
        "П9",
        "окружение не проверяется",
    ),
    (
        "окошки",
        What::Place([340, 476, 440, 500]),
        "П9",
        "окружение не проверяется",
    ),
    (
        "окошки-x1.5",
        What::Place([510, 714, 660, 750]),
        "П9",
        "окружение не проверяется",
    ),
    (
        "подсказка-сервера",
        Till("начало"),
        "П10",
        "ответов сервера из записи нет",
    ),
    ("поиск-файла", Till("начало"), "П14", "поиска файла нет"),
    (
        "текст-прокрутка-с-переносом",
        Till("начало"),
        "П20",
        "предпросмотра справа нет",
    ),
    (
        "указатель-ползунок",
        What::Place([210, 476, 310, 500]),
        "П21",
        "знака записи настроек нет",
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
];

/// Чужие места вокруг текста: панель файлов и знак проверки окружения; его левый край в кадрах
/// записи - в `signs`, по длине пути.
fn around(editor: Rect, signs: (f64, f64), window: WindowView) -> [Wait; 2] {
    let head = 38.0 * window.scale;
    let below = editor.y + editor.height;
    let places = [
        ((0.0, head, editor.x, below), "П8", "панели файлов нет"),
        (
            (signs.0, below, signs.1 + 90.0 * window.scale, window.height),
            "П9",
            "окружение не проверяется",
        ),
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
        (Lane::Writes, _) => Some("запись файлов"),
        (Lane::Highlight, _) => Some("подсветка"),
        (Lane::Clipboard, _) => Some("чтение буфера"),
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
    /// Модификаторы шага `держать`.
    held: Mods,
    /// Точка указателя; `None` - в окне его ещё не было.
    at: Option<(f64, f64)>,
    size: (usize, usize),
    /// Просьбы к окну на последнем шаге.
    asked: Vec<String>,
}

/// Вкладка прошлого сеанса: ухода в истории нет.
fn resume(h: &mut Harness, name: &str) {
    let how = How {
        show: true,
        cause: Cause::Quiet,
        ..How::default()
    };
    let (path, at) = (h.path(name), None);
    h.exec.send(TextsMsg::Open { path, at, how });
    h.settle();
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
        let (editor, window) = (player.editor(), player.window());
        let mut signs = (f64::MAX, 0.0_f64);
        let mut seen = player.seen();
        seen.insert(0, ("шрифты".into(), pepe_replay::fonts()));
        out.step("начало", seen);
        for (number, (line, step)) in ready.into_iter().enumerate() {
            // Вывод виден только у упавшего теста.
            println!("{name}, шаг {}: {line}", number + 1);
            assert!(!player.harness.exec.closed(), "окно закрыто, а шаги есть");
            if let Step::Frame(name) = step {
                let sign = player.sign();
                signs = (signs.0.min(sign), signs.1.max(sign));
                out.frame(name, &player.picture()).expect("кадр записан");
                continue;
            }
            player.step(step);
            out.step(line, player.seen());
        }
        waits.extend(around(editor, signs, window));
    }
    out.waits(&waits).expect("ждущее записано");
    out.finish().expect("итог записан");
}

impl Player {
    fn new(record: &Record, place: &Path) -> Player {
        let none = !record.git && record.programs.is_none() && record.servers.is_empty();
        assert!(none, "git, программ и ответов серверов нет");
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
        let title = crate::world::title(&root);
        let mut harness = Harness::of(root, window, false);
        if let Some(text) = &record.clipboard {
            harness.foreign(text);
        }
        harness.exec.start();
        let (settings, problems) = settings::parse(&record.settings);
        assert!(problems.is_empty(), "{problems:?}");
        harness.exec.send(ConfigMsg::Settings(Box::new(settings)));
        let mut fonts = FontBase::new();
        for path in FONTS {
            fonts.load_font_file(path).expect("шрифт прочитан");
        }
        harness.exec.system_fonts(&fonts);
        // До первого движения main считает указатель в углу окна.
        harness.exec.pointer(Point::default());
        for line in record.session.lines() {
            match line.split_once(" <проект>/") {
                Some(("tab" | "shown", name)) => resume(&mut harness, name),
                _ => panic!("строки сеанса `{line}` исполнить нечем"),
            }
        }

        Player {
            harness,
            jobs: Vec::new(),
            held: Mods::NONE,
            at: None,
            size: (record.width as usize, record.height as usize),
            asked: vec![format!("заголовок {title:?}")],
        }
    }

    /// Место редактора.
    fn editor(&self) -> Rect {
        place_of(&self.harness.exec, &EDITOR).expect("место")
    }

    /// Левый край знака работы: за путём, а без него - у края.
    fn sign(&self) -> f64 {
        let shown = self.harness.see::<Shown>(&());
        if shown.is_none_or(|shown| shown.active().is_none()) {
            return 12.0 * self.window().scale;
        }
        let mut line = self.harness.exec.drawn(&STATUS);
        let texts = line.next().expect("строка статуса").texts();
        let gap = Status::GAP * self.window().scale as f32;

        f64::from(texts[0].left + texts[0].width + gap)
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
        while let Some(at) = h.exec.sleep_until().filter(|at| *at <= end)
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
            Step::Work(Some(_)) | Step::Lost(_) | Step::Replies | Step::Said(_) => {
                panic!("шаг исполнить нечем: {step:?}")
            }
            Step::Frame(_) => unreachable!("кадр берёт `play`"),
        }
        let taken = self.harness.exec.take_works();
        self.jobs.extend(taken);
        let asked = self.harness.exec.take_window();
        self.asked = asked.into_iter().map(words).collect();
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
            self.jobs.extend(self.harness.exec.take_works());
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
        seen.extend(h.popups().map(|(name, words)| (name.to_owned(), words)));
        let notice = h
            .notice()
            .map_or(String::new(), |(text, _)| text.to_owned());
        seen.push(("статус".into(), notice));
        seen.push(("масштаб".into(), self.sizes()));
        seen.push(("перенос".into(), h.wrapped().to_string()));
        let sign = h.see::<Working>(&()).and_then(|signs| signs.first());
        let sign = sign.map_or(String::new(), |(sign, _)| format!("{sign:?}"));
        seen.push(("работа".into(), sign));
        let copied = h.copied().unwrap_or_default();
        seen.push(("буфер".into(), format!("{copied:?}")));
        seen.push(("выход".into(), h.exec.closed().to_string()));
        seen.push(("указатель".into(), h.exec.cursor().name().into()));
        seen.push(("окно".into(), self.asked.join(", ")));
        let jobs: Vec<_> = self.jobs.iter().filter_map(job).collect();
        seen.push(("работы".into(), jobs.join(", ")));
        seen.extend(pepe_replay::files(&root));

        seen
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
