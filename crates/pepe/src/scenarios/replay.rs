//! Записи (`tools/replay`): исполняет `replay/*.txt` и `replay/ошибки/*.txt` и сверяет наблюдаемое
//! после каждого шага и отмеченные кадры с принятыми итогами рядом с записями (`итоги/`).
//! `PEPE_ACCEPT=1` - принять итоги прогона. Шаг, который исполнить нечем, - паника.

use std::{fs, path::Path, time::Duration};

use pepe_lib::{
    config::settings,
    keymap::key_press::{KeyPress, press},
    lsp::registry,
    session::projects::session_name,
};
use pepe_replay::{DrawnEntry, FONTS, Frame, Outcome, RecordedButton, Recording, RunDir, Step};
use pepe_ui::draw::{FONT_SIZE, FontDatabase, draw_log};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    harness::{Harness, RecordedMachine, mods},
    probes::ObserverProbeMsg,
    windows,
};
use crate::{
    config::{msg::ConfigMsg, view::Style},
    exec::{
        ComponentId, WindowOp,
        input::{Button, Mods},
        view::{Point, Window, WindowView},
        work::{RunnableWork, WorkQueue},
    },
    panes::view::ShownFiles,
    popup::msg::PopupRequest,
    texts::view::{Caret, Text, search_preview_text},
    viewers::view::{ViewerContent, ViewerContentView},
};

/// Имена работ: места запросов и слово итога.
const JOBS: [(&str, &str); 7] = [
    ("dir", "чтение каталога"),
    ("open", "открытие файла"),
    ("check", "сверка с диском"),
    ("take", "перечитать файл"),
    ("reread", "перечитать файл"),
    ("place lines", "строки мест"),
    ("namespace", "пространство имён"),
];

/// То же у очереди работ поиска.
const SEARCHES: [(&str, &str); 5] = [
    ("find", "поиск в файле"),
    ("grep", "поиск по проекту"),
    ("walk", "индекс файлов"),
    ("rank", "ранжирование"),
    ("swap", "замена по проекту"),
];

/// Работы `Session`: место и слово итога.
pub const SESSION: &[(&str, &str)] = &[
    ("rescue", "поиск спасённого"),
    ("read", "чтение сеанса"),
    ("recent", "список недавних"),
    ("recent-kept", "недавние проекты"),
    ("kept", "запись сеанса"),
    ("forget", "восстановление"),
    ("choose", "фоновая работа"),
];

/// Слово итога у работы `Session` с местом `name`.
pub fn session_work(name: &str) -> Option<&'static str> {
    SESSION
        .iter()
        .find(|(own, _)| *own == name)
        .map(|(_, main)| *main)
}

/// Имя работы в итогах; уведомления серверам языков не показываются.
fn job(taken: &RunnableWork) -> Option<&'static str> {
    match (taken.queue(), taken.name()) {
        // Страницы PDF рисует поток его чтения: в итоге это не работа.
        (WorkQueue::Process(_) | WorkQueue::PdfPages, _) => None,
        (WorkQueue::Programs, Some("server")) => Some("сервер языка"),
        // Окно просмотра - не работа, а просьба окну.
        (WorkQueue::Programs, Some("launch")) => None,
        (WorkQueue::Programs, Some("checks")) => Some("проверки"),
        (WorkQueue::Programs, Some(name)) if session_work(name).is_some() => session_work(name),
        (WorkQueue::Programs, Some("connections")) => Some("подключения"),
        (WorkQueue::Programs, Some(_)) => Some("проверка окружения"),
        (WorkQueue::Programs, None) => Some("установка"),
        (WorkQueue::Writes, Some(name)) if session_work(name).is_some() => session_work(name),
        (WorkQueue::Writes, Some("settings")) => Some("запись настроек"),
        (WorkQueue::Writes, _) => Some("запись файлов"),
        (WorkQueue::Highlight, Some("preview")) => Some("предпросмотр"),
        (WorkQueue::Highlight, _) => Some("подсветка"),
        (WorkQueue::Clipboard, _) => Some("чтение буфера"),
        (WorkQueue::Search, name) => {
            let name = name.expect("у поиска есть место");
            let known = SEARCHES.iter().find(|(own, _)| *own == name);

            Some(known.unwrap_or_else(|| panic!("поиска `{name}` нет")).1)
        }
        (WorkQueue::FileOps, name) => Some(match name.expect("у работы с файлами есть место")
        {
            "create" => "создание",
            "places" => "проверка мест",
            "transfer" => "перенос",
            "trash" => "корзина",
            "undo" => "отмена",
            other => panic!("работы `{other}` нет"),
        }),
        (WorkQueue::Git, name) => Some(match name.expect("у git есть место") {
            "blame" => "авторы строк",
            "status" => "состояния файлов",
            "heads" => "текущая ветка",
            "reviewed" => "файлы просмотра",
            "diff" => "изменённые строки",
            "known" => "ветки",
            // Ветки с сервера - та же работа, что известные локально.
            "served" => return None,
            "switch" => "переход на ветку",
            "view" => "просмотр ветки",
            other => panic!("работы git `{other}` нет"),
        }),
        (WorkQueue::Reads, name) => {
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

fn to_button(button: RecordedButton) -> Button {
    match button {
        RecordedButton::Left => Button::Left,
        RecordedButton::Right => Button::Right,
        RecordedButton::Middle => Button::Middle,
        RecordedButton::Back => Button::Back,
        RecordedButton::Forward => Button::Forward,
    }
}

/// Просьба к окну словами итога.
fn words(op: WindowOp) -> String {
    match op {
        WindowOp::DragResize(side) => format!("протяжка края {side:?}"),
        WindowOp::DragMove => "перенос окна".into(),
        WindowOp::Minimize => "свернуть".into(),
        WindowOp::ToggleMaximize => "развернуть или вернуть".into(),
    }
}

/// Часть редактора, которая паникует на шаге `упал`.
fn component_id(name: &str) -> ComponentId {
    match name {
        "тексты" => ComponentId::Texts,
        "вкладки" => ComponentId::Panes,
        "история" => ComponentId::History,
        "закрытие" => ComponentId::UnsavedChanges,
        "раскладка" => ComponentId::Layout,
        "подсказки" => ComponentId::Hints,
        "серверы" => ComponentId::Servers,
        "проверки" => ComponentId::Diag,
        "настройки" => ComponentId::Config,
        "экран настроек" => ComponentId::SettingsScreen,
        "меню" => ComponentId::Popup,
        "разбор" => ComponentId::Highlighting,
        "диск" => ComponentId::Disk,
        "поиск" => ComponentId::Search,
        "дерево" => ComponentId::Files,
        "файлы" => ComponentId::FileOps,
        "чаты" => ComponentId::ClaudeChats,
        _ => panic!("части `{name}` нет"),
    }
}

/// Исполнение одной записи.
struct Player {
    harness: Harness,
    /// Взятые работы: ждут шага `работа`.
    jobs: Vec<RunnableWork>,
    /// Программы машины названы в записи.
    surveyed: bool,
    /// Корень проекта, как он пишется в JSON.
    address: String,
    /// Модификаторы шага `держать`.
    held_modifiers: Mods,
    /// Точка указателя; `None` - в окне его ещё не было.
    pointer: Option<(f64, f64)>,
    size: (usize, usize),
    /// Просьбы к окну на последнем шаге.
    asked: Vec<String>,
    /// Слова последнего списка строки ввода.
    listed: String,
}

/// Исполняет `record` в каталоге `place`; итог - в каталог `out`.
fn play(name: &str, record: &Recording, place: &Path, out: &Path) {
    let mut out = Outcome::new(out).expect("каталог итога");
    pepe_core::local_revisions(1);
    let mut player = Player::new(record, place);
    let mut views = player.seen();
    views.insert(0, ("шрифты".into(), pepe_replay::fonts()));
    out.step("начало", views);
    for (number, (line, step)) in record.steps.iter().enumerate() {
        // Вывод виден только у упавшего теста.
        println!("{name}, шаг {}: {line}", number + 1);
        assert!(
            !player.harness.exec.should_close(),
            "окно закрыто, а шаги есть"
        );
        if let Step::Frame(name) = step {
            out.frame(name, &player.picture()).expect("кадр записан");
            continue;
        }
        player.step(step);
        out.step(line, player.seen());
    }
    out.finish().expect("итог записан");
}

impl Player {
    fn new(record: &Recording, place: &Path) -> Player {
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
        let title = crate::system::title(&root);
        let session = record
            .session
            .replace("<проект>", root.to_str().expect("путь"));
        let state = root.with_extension("state").join("sessions");
        fs::create_dir_all(&state).expect("каталог сеансов");
        fs::write(state.join(session_name(&root)), session).expect("файл сеанса");
        let mut harness = Harness::with_project(root, window, false);
        let servers = record.servers.iter().map(|server| {
            let module = registry::module(&server.language).expect("модуль языка");
            let replies = server.replies.iter().map(|(method, said)| {
                let said = serde_json::from_str(&placed(said)).expect("ответ сервера - JSON");

                (method.clone(), said)
            });

            (module, replies.collect())
        });
        harness.answer_from_recording(RecordedMachine {
            programs: record.programs.clone().unwrap_or_default(),
            servers: servers.collect(),
        });
        if let Some(text) = &record.clipboard {
            harness.copy_from_outside(text);
        }
        harness.exec.start();
        let (settings, problems) = settings::parse(&record.settings);
        assert!(problems.is_empty(), "{problems:?}");
        harness.exec.send(ConfigMsg::Settings(Box::new(settings)));
        // Каталог настроек - рядом с проектом.
        let file = place.join("config/settings.conf");
        fs::create_dir_all(file.parent().expect("каталог настроек")).expect("каталог настроек");
        fs::write(&file, &record.settings).expect("файл настроек записи");
        // Путь файла на экране - файл настроек этого окружения, не сцены.
        let home = pepe_lib::platform::home().unwrap_or_default();
        let shown = settings::path().map_or_else(String::new, |path| {
            pepe_lib::infra::dirs::shorten_home(&path, &home)
        });
        harness.exec.send(ConfigMsg::SettingsPath {
            file: Some(file),
            home: None,
            shown,
        });
        let mut fonts = FontDatabase::new();
        for path in FONTS {
            fonts.load_font_file(path).expect("шрифт прочитан");
        }
        harness.exec.system_fonts(&fonts);
        let mut player = Player {
            harness,
            jobs: Vec::new(),
            surveyed: record.programs.is_some(),
            address,
            held_modifiers: Mods::NONE,
            pointer: None,
            size: (record.width as usize, record.height as usize),
            asked: vec![format!("заголовок {title:?}")],
            listed: String::new(),
        };
        // До первого движения указатель в углу окна.
        player.harness.exec.move_pointer(Point::default());
        player.take();
        player.work();
        player.harness.release();
        player.take();
        player.work();

        player
    }

    /// Взятые работы ждут шага; проверка окружения без программ в записи не кончается.
    fn take(&mut self) {
        loop {
            let taken = self.harness.exec.take_works();
            let idle = |work: &RunnableWork| work.name() == Some("survey") && !self.surveyed;
            // Уведомления и вопросы серверу языка уходят сразу, а не потоком.
            let (sent, jobs): (Vec<RunnableWork>, Vec<RunnableWork>) = (taken.into_iter())
                .filter(|work| !idle(work))
                .partition(|work| matches!(work.queue(), WorkQueue::Process(_)));
            self.jobs.extend(jobs);
            if sent.is_empty() {
                return;
            }
            for work in sent {
                let done = work.run(&*self.harness.system);
                self.harness.exec.work_finished(done);
            }
            while self.harness.exec.receive_background() {}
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
        if self.pointer.replace(at) != Some(at) {
            self.harness.exec.move_pointer(Point { x, y });
        }

        Point { x, y }
    }

    /// Событие `work` с зажатыми `names`: до него они нажаты, после - отпущены.
    fn with_modifiers(&mut self, names: &str, work: impl FnOnce(&mut Harness)) {
        let (held, all) = (self.held_modifiers, self.held_modifiers.with(mods(names)));
        if all != held {
            self.harness.exec.modifiers(all);
        }
        work(&mut self.harness);
        if all != held {
            self.harness.exec.modifiers(held);
        }
    }

    fn key(&mut self, mut press: KeyPress) {
        press.mods = press.mods.with(self.held_modifiers);
        self.harness.exec.modifiers(press.mods);
        self.harness.exec.key(&press);
        self.harness.exec.modifiers(self.held_modifiers);
    }

    fn scroll(
        &mut self,
        at: (f64, f64),
        (delta, phase): (MouseScrollDelta, TouchPhase),
        mods: &str,
    ) {
        let at = self.go(at);
        self.with_modifiers(mods, |h| h.exec.wheel(at, delta, phase));
    }

    /// Время идёт по срокам исполнителя, пока нет плавного движения; его кадр - один, в конце.
    fn wait(&mut self, time: Duration) {
        let h = &mut self.harness;
        let end = h.exec.now() + time;
        while let Some(at) = h.exec.next_deadline().filter(|at| *at <= end)
            && at > h.exec.now()
        {
            h.advance_and_wake(at - h.exec.now());
        }
        h.advance_and_wake(end - h.exec.now());
    }

    fn step(&mut self, step: &Step) {
        let h = &mut self.harness;
        match step {
            Step::Key { shortcut, russian } => self.key(match russian {
                true => press::pressed_ru(shortcut),
                false => press::pressed(shortcut),
            }),
            Step::Type(text) => {
                for sign in text.chars() {
                    match sign {
                        '\n' => self.key(press::pressed("Enter")),
                        '\t' => self.key(press::pressed("Tab")),
                        sign => self.harness.exec.key(&press::text(&sign.to_string())),
                    }
                    // Работа, начатая каждым символом, в списке своя.
                    self.take();
                }
            }
            Step::Move(at) => _ = self.go(*at),
            Step::Press { at, button, mods } => {
                let at = self.go(*at);
                self.with_modifiers(mods, |h| h.exec.press(at, to_button(*button)));
            }
            Step::Release { at, button } => {
                let at = self.go(*at);
                self.harness.exec.release(at, to_button(*button));
            }
            Step::HoldModifiers(names) => {
                self.held_modifiers = mods(names);
                self.harness.exec.modifiers(self.held_modifiers);
            }
            Step::Pinch { at, delta: by } => {
                self.go(*at);
                let phase = match by {
                    Some(_) => TouchPhase::Moved,
                    None => TouchPhase::Ended,
                };
                self.harness.exec.pinch(by.unwrap_or_default(), phase);
            }
            Step::Leave => {
                self.pointer = None;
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
                    self.with_modifiers(mods, |h| h.exec.press(at, to_button(*button)));
                    self.harness.exec.release(at, to_button(*button));
                }
            }
            Step::Wheel {
                at,
                across,
                along,
                mods,
            } => {
                let delta = MouseScrollDelta::LineDelta(*across, *along);
                self.scroll(*at, (delta, TouchPhase::Moved), mods);
            }
            Step::Touchpad {
                at,
                delta: by,
                mods,
            } => {
                let delta = MouseScrollDelta::PixelDelta(by.unwrap_or_default().into());
                let phase = match by {
                    Some(_) => TouchPhase::Moved,
                    None => TouchPhase::Ended,
                };
                self.scroll(*at, (delta, phase), mods);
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
            Step::Question(name) => {
                h.exec.panic_component(ComponentId::Popup);
                let question = windows::window(name, &h.path(""));
                h.exec.send(ObserverProbeMsg::AskPopup(Box::new(
                    PopupRequest::Question(question),
                )));
            }
            Step::Menu(name) => {
                h.exec.panic_component(ComponentId::Popup);
                let listing = windows::listing(name, &h.path(""));
                h.exec
                    .send(ObserverProbeMsg::AskPopup(Box::new(PopupRequest::Menu(
                        listing,
                    ))));
            }
            Step::ComponentPanics(name) => h.exec.panic_component(component_id(name)),
            Step::DeliverReplies => _ = h.release(),
            Step::ServerMessage(said) => {
                let said = said.replace("<проект>", &self.address);
                let said: serde_json::Value = serde_json::from_str(&said).expect("JSON");
                h.send_server_notification(&said);
                while h.exec.receive_background() {}
            }
            Step::Work(Some(name)) => self.work_on(name),
            Step::WorkPanics(_) => panic!("шаг исполнить нечем: {step:?}"),
            Step::Frame(_) => unreachable!("кадр берёт `play`"),
        }
        self.take();
        let asked = self.harness.exec.take_window_ops();
        self.asked = asked.into_iter().map(words).collect();
    }

    /// Слежка за диском сообщила о переменах; с каждой - сменилось ли само имя.
    fn changed(&mut self, names: &[(&str, bool)]) {
        self.harness.watched_as(names);
        while self.harness.exec.receive_background() {}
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
                let done = work.run(&*self.harness.system);
                self.harness.exec.work_finished(done);
            }
            let arrived = self.harness.exec.receive_background();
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
                let done = job.run(&*self.harness.system);
                self.harness.exec.work_finished(done);
            }
            let arrived = self.harness.exec.receive_background();
            self.take();
            if idle && !arrived && self.jobs.is_empty() {
                return;
            }
        }
    }

    fn picture(&mut self) -> Frame {
        let (width, height) = self.size;
        let mut points = vec![0; width * height];
        draw_log::clear();
        self.harness.exec.raster(&mut points, self.size);

        Frame {
            width,
            height,
            points,
            list: draw_log::list().into_iter().map(DrawnEntry::from).collect(),
        }
    }

    /// Наблюдаемое: поле и значение.
    fn seen(&mut self) -> Vec<(String, String)> {
        let h = &self.harness;
        let prompted = h.prompted(&self.listed);
        self.listed.clone_from(&prompted[1].1);
        let root = h.path("");
        let short = |path: &Path| {
            let path = path.strip_prefix(&root).unwrap_or(path);

            path.display().to_string()
        };
        let shown = h.see::<ShownFiles>(&()).expect("панели");
        let peeked = search_preview_text(&h.exec.views());
        let rows = h.exec.rows();
        let tab = |(side, path): (usize, &std::path::PathBuf)| {
            let text = h.see::<Text>(path).expect("текст вкладки");
            let on = match peeked.filter(|path| h.see::<Text>(path).is_some()) {
                // Показанная вкладка - файл предпросмотра.
                Some(peeked) => peeked == path,
                None => shown.shown[side].as_ref() == Some(path),
            };
            let active = usize::from(shown.right_active) == side;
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
            let at = |position: pepe_core::TextPosition| {
                format!("{}:{}", position.line, position.column)
            };
            let carets = h.see::<Caret>(path).expect("курсоры").carets.iter();
            let carets = carets.map(|range| match range.has_selection() {
                false => at(range.position),
                true => format!("{}-{}", at(range.position), at(range.anchor)),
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
        let screen = h
            .see::<crate::settings_screen::view::SettingsState>(&())
            .map(|it| it.selected);
        seen.push(("настройки".into(), format!("{screen:?}")));
        seen.push(("масштаб".into(), self.sizes()));
        seen.push(("перенос".into(), h.wrapped().to_string()));
        seen.push(("дерево".into(), h.tree_words()));
        seen.push(("панель".into(), h.panel_words()));
        seen.push(("подсказка".into(), h.signed()));
        seen.push(("работа".into(), h.indicator_word()));
        let copied = h.copied().unwrap_or_default();
        seen.push(("буфер".into(), format!("{copied:?}")));
        // Идёт ли распаковка показанного архива.
        let shown = h.see::<ShownFiles>(&()).and_then(|it| it.active()).cloned();
        let archive = shown.and_then(|path| match h.see::<ViewerContent>(&path) {
            Some(ViewerContentView::Archive { unpacking, .. }) => Some(*unpacking),
            _ => None,
        });
        seen.push(("распаковка".into(), format!("{archive:?}")));
        seen.push(("выход".into(), h.exec.should_close().to_string()));
        seen.push(("указатель".into(), h.exec.cursor_icon().name().into()));
        seen.push(("окно".into(), self.asked.join(", ")));
        let mut jobs: Vec<_> = self.jobs.iter().filter_map(job).collect();
        // Сколькими потоками читаются каталоги, снаружи не видно.
        jobs.dedup_by(|a, b| a == b && *a == "чтение каталога");
        seen.push(("работы".into(), jobs.join(", ")));
        seen.extend(pepe_replay::files(&root));
        // Корень проекта в наблюдаемом - `<проект>`, каталог настроек - `<настройки>`.
        let dir = root.display().to_string();
        let config = root.with_file_name("config").display().to_string();
        for (_, value) in &mut seen {
            *value = value.replace(dir.trim_end_matches('/'), "<проект>");
            *value = value.replace(&config, "<настройки>");
        }

        seen
    }
}

/// Записи найденных ошибок: их исполняют и сценарии `found_bugs`.
const FOUND_BUGS: &str = "ошибки";

/// Запись `replay/ошибки/<name>.txt` исполнена: наблюдаемое и кадр после последнего шага.
pub(super) fn played(name: &str) -> (std::collections::BTreeMap<String, String>, Frame) {
    let path = pepe_replay::recordings_dir().join(FOUND_BUGS);
    let text = fs::read_to_string(path.join(format!("{name}.txt"))).expect("запись");
    let record = pepe_replay::parse(&text).expect("запись разобрана");
    let place = RunDir::lock("pepe-seeded-s");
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

/// Исполняет записи каталога `records` в месте прогонов `place`, итоги - в каталог `out`.
fn play_all(place: &str, records: &Path, out: &Path) {
    let place = RunDir::lock(place);
    let records = pepe_replay::read(records).expect("записи прочитаны");
    assert!(!records.is_empty(), "записей нет");
    for (name, record) in &records {
        let _ = fs::remove_dir_all(&place.dir);
        play(name, record, &place.dir, &out.join(name));
    }
}

/// Прогон записей и записей ошибок в месте `place` совпал с принятыми итогами; с
/// `PEPE_ACCEPT` - становится ими.
fn against_accepted(place: &str, out: &Path) {
    let records = pepe_replay::recordings_dir();
    for dir in [records.clone(), records.join(FOUND_BUGS)] {
        let fresh = out.join(dir.file_name().expect("каталог записей"));
        play_all(place, &dir, &fresh);
        let accepted = dir.join("итоги");
        if std::env::var_os("PEPE_ACCEPT").is_some() {
            let _ = fs::remove_dir_all(&accepted);
            fs::rename(&fresh, &accepted)
                .or_else(|_| copy_dir(&fresh, &accepted))
                .expect("итоги приняты");
        } else {
            pepe_replay::assert_same(&accepted, &fresh);
        }
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let path = entry?.path();
        let target = to.join(path.file_name().unwrap_or_default());
        match path.is_dir() {
            true => copy_dir(&path, &target)?,
            false => _ = fs::copy(&path, &target)?,
        }
    }

    Ok(())
}

#[test]
fn replay() {
    let out = std::env::temp_dir().join(format!("pepe-replay-out-{}", std::process::id()));
    against_accepted(RunDir::SHARED_DIR_NAME, &out);
    let _ = fs::remove_dir_all(out);
}

/// В другом каталоге прогон даёт те же байты.
#[test]
fn replay_elsewhere() {
    if std::env::var_os("PEPE_ACCEPT").is_some() {
        return;
    }
    let out = std::env::temp_dir().join(format!("pepe-replay-far-{}", std::process::id()));
    against_accepted("pepe-replay-in-a-longer-place", &out);
    let _ = fs::remove_dir_all(out);
}
