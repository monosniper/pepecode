//! Исполняет записи `replay/*.txt` и `replay/ошибки/*.txt` (`tools/replay`) и сравнивает с
//! принятыми итогами, которые лежат рядом в `итоги/`, что видно после каждого шага и какими вышли
//! отмеченные кадры. С `PEPE_ACCEPT=1` принимает итоги прогона. Паникует, если шаг исполнить нечем.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use pepe_lib::{
    config::settings,
    infra::util::TempDir,
    keymap::key_press::{KeyPress, press},
    lsp::registry,
    session::projects::{self, session_name},
    updates::UpdateError,
};
use pepe_replay::{
    DrawnEntry, FONTS, Frame, Label, Outcome, Place, RecordedButton, Recording, Release, RunDir,
    Step, Target,
};
use pepe_ui::draw::{FONT_SIZE, FontDatabase, draw_log};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    harness::{Harness, MAX_WORK_ROUNDS, RecordedMachine, mods},
    probes::ObserverProbeMsg,
    updates::description,
    vcs::{head, open_review},
    windows,
};
use crate::{
    config::{msg::ConfigMsg, view::Style},
    exec::{
        ComponentId, WindowOp,
        input::{Button, Mods, Preedit, TextInput},
        place_of,
        view::{AreaId, AreaKey, FileQuestion, Point, Rect, Window, WindowView},
        work::{RunnableWork, WorkQueue},
    },
    layout::msg::LayoutMsg,
    panes::view::ShownFiles,
    panes::view::search_preview_text,
    popup::msg::PopupRequest,
    texts::view::{Caret, Text},
    updates::msg::UpdatesMsg,
    viewers::view::{ViewerContent, ViewerContentView},
};

/// Работы чтения: место запроса и слово, которым работа названа в итогах.
const JOBS: [(&str, &str); 8] = [
    ("dir", pepe_replay::DIRECTORY_READING),
    ("open", "открытие файла"),
    ("check", "сверка с диском"),
    ("take", "перечитать файл"),
    ("reread", "перечитать файл"),
    ("place lines", "строки мест"),
    ("namespace", "пространство имён"),
    ("scope-dir", "проверка директории"),
];

/// То же для работ поиска.
const SEARCH_WORKS: [(&str, &str); 6] = [
    ("find", "поиск в файле"),
    ("grep", "поиск по проекту"),
    ("walk", "индекс файлов"),
    ("rank", "ранжирование"),
    ("swap", "замена по проекту"),
    ("scope-dirs", "директории проекта"),
];

/// То же для работ `Session`.
pub const SESSION_WORKS: &[(&str, &str)] = &[
    ("rescue", "поиск спасённого"),
    ("read", "чтение сеанса"),
    ("recent", "список недавних"),
    ("recent-kept", "недавние проекты"),
    ("kept", "запись сеанса"),
    ("choose", "фоновая работа"),
];

/// Каким словом названа в итогах работа `Session` с местом запроса `name`.
pub fn session_work(name: &str) -> Option<&'static str> {
    SESSION_WORKS
        .iter()
        .find(|(slot, _)| *slot == name)
        .map(|(_, word)| *word)
}

/// Каким словом работа названа в итогах; `None` - её там нет: уведомления серверам языков не
/// показываются.
fn work_label(work: &RunnableWork) -> Option<&'static str> {
    match (work.queue(), work.name()) {
        // Страницы PDF рисует тот же поток, который его читает: для итогов это не отдельная работа.
        (WorkQueue::Process(_) | WorkQueue::PdfPages, _) => None,
        // Файл настроек проекта читается при каждом запуске: о записи это ничего не говорит.
        (WorkQueue::Reads, Some("reread project settings")) => None,
        (WorkQueue::Programs, Some("server")) => Some("сервер языка"),
        // Новое окно открывает система: для итогов это не работа.
        (WorkQueue::Windows, _) => None,
        (WorkQueue::Keyring, _) => Some("связка ключей"),
        (WorkQueue::Programs, Some("code fonts")) => Some("поиск шрифтов"),
        (WorkQueue::Programs, Some("format")) => Some("форматирование"),
        (WorkQueue::Programs, Some("checks")) => Some("проверки"),
        (WorkQueue::Programs, Some("save dialog")) => Some("окно сохранения"),
        (WorkQueue::Programs, Some(name)) if session_work(name).is_some() => session_work(name),
        (WorkQueue::Programs, Some("gitlab remote" | "gitlab status" | "github status")) => {
            Some("подключения")
        }
        (WorkQueue::Programs, Some(name)) if name.contains("update") => Some("обновление"),
        (WorkQueue::Programs, Some("linked version")) => Some("обновление"),
        (WorkQueue::Programs, Some("prepared request")) => Some("загрузка запроса"),
        (WorkQueue::Programs, Some(_)) => Some("проверка окружения"),
        (WorkQueue::Programs, None) | (WorkQueue::Installs, _) => Some("установка"),
        (WorkQueue::Writes, Some(name)) if session_work(name).is_some() => session_work(name),
        (WorkQueue::Writes, Some("settings")) => Some("запись настроек"),
        (WorkQueue::Writes, _) => Some("запись файлов"),
        (WorkQueue::Rescue, Some("copy")) => Some("аварийная копия"),
        (WorkQueue::Rescue, _) => Some("восстановление"),
        (WorkQueue::GitWrites, _) => Some("запись в git"),
        (WorkQueue::Highlight, Some("comparison")) => None,
        (WorkQueue::Highlight, Some("preview")) => Some("предпросмотр"),
        (WorkQueue::Highlight, _) => Some("подсветка"),
        (WorkQueue::Clipboard, _) => Some("чтение буфера"),
        (WorkQueue::Search, name) => {
            let name = name.expect("у поиска есть место");
            let entry = SEARCH_WORKS.iter().find(|(slot, _)| *slot == name);

            Some(entry.unwrap_or_else(|| panic!("поиска `{name}` нет")).1)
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
            "reviewed" => "изменения запроса",
            "known" => "ветки",
            // Спросить ветки у сервера и прочитать известные локально - для итогов одна работа.
            "served" => return None,
            // Прежний текст для полосы изменений читается сам: для итогов это не работа.
            "old text" => return None,
            // И список точек тоже.
            "points" => return None,
            // Указатели LFS для меток дерева ищутся сами.
            "lfs-pointers" => return None,
            "switch" => "переход на ветку",
            "prepared request" | "laid out request" => "загрузка запроса",
            other => panic!("работы git `{other}` нет"),
        }),
        // Свою ли запись заметила слежка: для итогов это не работа.
        (WorkQueue::Reads, Some("recent write")) => None,
        // Недавние запросы на слияние читаются вместе с открытием их окошка.
        (WorkQueue::Reads, Some("recent requests")) => None,
        (WorkQueue::Reads, name) => {
            let name = name.expect("у чтения есть место");
            let entry = JOBS.iter().find(|(slot, _)| *slot == name);

            Some(
                entry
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

/// Просьба к окну словами для итогов.
fn window_op_words(op: WindowOp) -> String {
    match op {
        WindowOp::DragResize(side) => format!("протяжка края {side:?}"),
        WindowOp::DragMove => "перенос окна".into(),
        WindowOp::Minimize => "свернуть".into(),
        WindowOp::ToggleMaximize => "развернуть или вернуть".into(),
    }
}

/// Компонент, который паникует на шаге `упал`.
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
        _ => panic!("части `{name}` нет"),
    }
}

/// Середина прямоугольника: левый, верхний, правый и нижний край.
fn middle([left, top, right, bottom]: [f32; 4]) -> Point {
    Point {
        x: f64::from((left + right) / 2.0),
        y: f64::from((top + bottom) / 2.0),
    }
}

/// Исполнение одной записи.
pub(super) struct Player {
    harness: Harness,
    /// Взятые работы: они ждут шага `работа`.
    taken_works: Vec<RunnableWork>,
    /// Названо ли в записи, какие программы есть на машине.
    has_programs: bool,
    /// Корень проекта, каким он пишется внутри строки JSON.
    json_root: String,
    /// Модификаторы, зажатые шагом `держать`.
    held_modifiers: Mods,
    /// Точка указателя; `None` - его в окне ещё не было или он из него ушёл.
    pointer: Option<(f64, f64)>,
    size: (usize, usize),
    /// Просьбы к окну на последнем шаге, словами.
    window_ops: Vec<String>,
    /// Последний показанный список строки ввода, словами.
    last_list: String,
}

/// Исполняет запись `recording` в каталоге `run_dir`, а итог пишет в каталог `outcome_dir`.
fn play(name: &str, recording: &Recording, run_dir: &Path, outcome_dir: &Path) {
    let mut outcome = Outcome::new(outcome_dir, recording.checks_points).expect("каталог итога");
    pepe_core::local_revisions(1);
    let mut player = Player::new(recording, run_dir);
    let mut observation = player.observe();
    if recording.checks_points {
        observation.insert(0, ("шрифты".into(), pepe_replay::fonts()));
    }
    outcome.step("начало", observation);
    for (number, (line, step)) in recording.steps.iter().enumerate() {
        // Этот вывод виден только у упавшего теста: по нему понятно, на каком шаге он упал.
        println!("{name}, шаг {}: {line}", number + 1);
        assert!(
            !player.harness.exec.should_close(),
            "окно закрыто, а шаги есть"
        );
        if let Step::Frame(frame_name) = step {
            outcome
                .frame(frame_name, &player.picture())
                .expect("кадр записан");
            continue;
        }
        player.step(step);
        outcome.step(line, player.observe());
    }
    outcome.finish().expect("итог записан");
}

/// Записывает `files` вторым коммитом проекта и открывает его как запрос на слияние.
fn open_request(harness: &mut Harness, files: &[(String, String)]) {
    let (root, base) = (harness.path(""), head(harness));
    for (name, text) in files {
        let file = root.join(name);
        fs::create_dir_all(file.parent().expect("каталог")).expect("каталог");
        fs::write(file, text).expect("файл запроса");
    }
    pepe_replay::commit(&root, "запрос");
    open_review(harness, &base);
}

impl Player {
    pub(super) fn new(recording: &Recording, run_dir: &Path) -> Player {
        let root = run_dir.join("scene");
        fs::create_dir_all(&root).expect("каталог проекта");
        for (name, text) in &recording.files {
            let file = root.join(name);
            fs::create_dir_all(file.parent().expect("каталог")).expect("каталог");
            fs::write(file, text).expect("файл проекта");
        }
        if recording.git {
            pepe_replay::init_git(&root);
        }
        let window = WindowView {
            width: recording.width.into(),
            height: recording.height.into(),
            scale: recording.scale,
            maximized: false,
            focused: true,
        };
        let json_root = serde_json::to_string(&root.display().to_string()).expect("строка");
        let json_root = json_root.trim_matches('"').to_owned();
        let with_root = |text: &str| text.replace("<проект>", &json_root);
        let title = crate::system::title(&root);
        let session = recording
            .session
            .replace("<проект>", root.to_str().expect("путь"));
        let sessions_dir = root.with_extension("state").join("sessions");
        fs::create_dir_all(&sessions_dir).expect("каталог сеансов");
        fs::write(sessions_dir.join(session_name(&root)), session).expect("файл сеанса");
        let opened_root = match recording.has_project {
            true => root.clone(),
            false => {
                let recent_file = projects::recent_file(&root.with_extension("state"));
                let recent_list = projects::promote(&root, b"");
                fs::write(recent_file, recent_list).expect("файл недавних");

                PathBuf::new()
            }
        };
        let mut harness = Harness::with_root(root, opened_root, window, false);
        let servers = recording.servers.iter().map(|server| {
            let module = registry::module(&server.language).expect("модуль языка");
            let replies = server.replies.iter().map(|(method, reply)| {
                let reply = serde_json::from_str(&with_root(reply)).expect("ответ сервера - JSON");

                (method.clone(), reply)
            });

            (module, replies.collect())
        });
        harness.answer_from_recording(RecordedMachine {
            programs: recording.programs.clone().unwrap_or_default(),
            servers: servers.collect(),
        });
        if let Some(text) = &recording.clipboard {
            harness.copy_from_outside(text);
        }
        harness.exec.start();
        let (settings, problems) = settings::parse(&recording.settings);
        assert!(problems.is_empty(), "{problems:?}");
        harness.exec.send(ConfigMsg::Settings(Box::new(settings)));
        // Каталог настроек лежит рядом с проектом, а не внутри.
        let file = run_dir.join("config/settings.conf");
        fs::create_dir_all(file.parent().expect("каталог настроек")).expect("каталог настроек");
        fs::write(&file, &recording.settings).expect("файл настроек записи");
        // На экране виден путь файла настроек этой машины, а не файла из записи.
        let home = pepe_lib::platform::home().unwrap_or_default();
        let shown_path = settings::path().map_or_else(String::new, |path| {
            pepe_lib::infra::dirs::shorten_home(&path, &home)
        });
        harness.exec.send(ConfigMsg::SettingsPath {
            file: Some(file),
            home: None,
            display_path: shown_path,
        });
        if let Some(release) = &recording.release {
            match release {
                Release::Published(number, changes) => {
                    let changes: Vec<&str> = changes.iter().map(String::as_str).collect();
                    harness.install_running(&description(number, &changes));
                }
                Release::NoConnection => harness.install_running(""),
                Release::Sources => {
                    harness.updates(|updates| updates.setup.is_configured = true);
                }
            }
            harness.exec.send(UpdatesMsg::Start);
        }
        // Значок редактора рисуют стартовый экран и раздел "О программе".
        if recording.release.is_some() {
            let icon = include_bytes!("../../../../assets/icons/pepe-256.png");
            let icon = pepe_lib::viewers::picture::png(icon).expect("значок");
            harness.exec.send(LayoutMsg::Favicon(icon));
        }
        let mut fonts = FontDatabase::new();
        for path in FONTS {
            fonts.load_font_file(path).expect("шрифт прочитан");
        }
        harness.exec.system_fonts(&fonts);
        let mut player = Player {
            harness,
            taken_works: Vec::new(),
            has_programs: recording.programs.is_some(),
            json_root,
            held_modifiers: Mods::NONE,
            pointer: None,
            size: (recording.width as usize, recording.height as usize),
            window_ops: vec![format!("заголовок {title:?}")],
            last_list: String::new(),
        };
        // Пока указателем не двигали, он стоит в углу окна.
        player.harness.exec.move_pointer(Point::default());
        player.take_works();
        player.work();
        player.harness.deliver_replies();
        player.take_works();
        player.work();
        if !recording.request_files.is_empty() {
            open_request(&mut player.harness, &recording.request_files);
            player.take_works();
            player.work();
        }

        player
    }

    /// Забирает у исполнителя новые работы: они ждут своего шага. Проверку окружения отбрасывает,
    /// если программы в записи не названы: она никогда не кончится.
    fn take_works(&mut self) {
        loop {
            let new_works = self.harness.exec.take_works();
            let is_endless =
                |work: &RunnableWork| work.name() == Some("survey") && !self.has_programs;
            // Уведомления и вопросы серверам языка уходят сразу, а не через поток.
            let (server_works, other_works): (Vec<RunnableWork>, Vec<RunnableWork>) = (new_works
                .into_iter())
            .filter(|work| !is_endless(work))
            .partition(|work| matches!(work.queue(), WorkQueue::Process(_)));
            self.taken_works.extend(other_works);
            if server_works.is_empty() {
                return;
            }
            for work in server_works {
                let finished_work = work.run(&*self.harness.system);
                self.harness.exec.work_finished(finished_work);
            }
            self.harness.receive_all();
        }
    }

    fn window(&self) -> WindowView {
        *self.harness.see::<Window>(&()).expect("окно")
    }

    /// Масштаб интерфейса, размер кода в пунктах и `None` вместо масштаба картинки.
    fn sizes(&self) -> String {
        let style = self.harness.see::<Style>(&()).expect("вид");
        let zoom = style.scale.ui / self.window().scale as f32;
        let code_size = (style.scale.code * zoom * FONT_SIZE * 10.0).round() / 10.0;

        format!("{:?}", (zoom, code_size, None::<f32>))
    }

    fn move_pointer(&mut self, place: &Place) -> Point {
        let at = self.point_of(place);
        if self.pointer.replace((at.x, at.y)) != Some((at.x, at.y)) {
            self.harness.exec.move_pointer(at);
        }

        at
    }

    /// Точка места в нынешнем кадре.
    fn point_of(&mut self, place: &Place) -> Point {
        let window = self.window();
        let whole_window = Rect::new(0.0, 0.0, window.width, window.height);
        let h = &self.harness;
        let popup = |area| AreaKey::new(ComponentId::Popup, area);
        let target = match &place.target {
            Target::Point((x, y)) => {
                let (x, y) = (x + place.shift.0, y + place.shift.1);

                return Point { x, y };
            }
            Target::Tab(name) => h.tab(name),
            Target::TreeRow(path) => h.row(path),
            Target::Code { file, line, column } => h.code(file, (*line, *column)),
            Target::MenuItem(label) => {
                let menu = place_of(&h.exec, &popup(AreaId::Menu));

                self.label("текст", label, &[menu.expect("меню открыто")])
            }
            Target::Button(label) => {
                let views = h.exec.views();
                let questions = views.ids::<FileQuestion>().cloned();
                let dialogs = questions.map(AreaId::FileQuestion).chain([AreaId::Modal]);
                let places: Vec<Rect> = dialogs
                    .filter_map(|area| place_of(&h.exec, &popup(area)))
                    .collect();

                self.label("текст", label, &places)
            }
            Target::Label(label) => self.label("текст", label, &[whole_window]),
            Target::Icon(label) => self.label("значок", label, &[whole_window]),
        };

        Point {
            x: target.x.floor() + place.shift.0,
            y: target.y.floor() + place.shift.1,
        }
    }

    /// Середина надписи или значка (`kind`) в нынешнем кадре внутри одного из мест `places`.
    fn label(&mut self, kind: &str, label: &Label, places: &[Rect]) -> Point {
        let description = match kind {
            "текст" => format!("текст {:?} ", label.text),
            _ => format!("{kind} {} ", label.text),
        };
        let drawn_entries = self.picture().list;
        let mut label_places: Vec<[f32; 4]> = (drawn_entries.iter())
            .filter(|entry| format!("{} ", entry.what).starts_with(&description))
            .filter_map(|entry| entry.place)
            .filter(|place| places.iter().any(|it| it.contains(middle(*place))))
            .collect();
        label_places.sort_by(|a, b| (a[1], a[0]).partial_cmp(&(b[1], b[0])).expect("числа"));
        label_places.dedup();
        let index = match (label.number, label_places.len()) {
            (Some(number), count) if (1..=count).contains(&number) => number - 1,
            (None, 1) => 0,
            (_, count) => {
                let drawn_labels: Vec<&str> =
                    drawn_entries.iter().map(|entry| &*entry.what).collect();
                panic!(
                    "{description}№{:?}: в кадре их {count}: {drawn_labels:#?}",
                    label.number
                )
            }
        };

        middle(label_places[index])
    }

    /// Зовёт `action` с зажатыми `names`: до него они нажимаются, после - отпускаются.
    fn with_modifiers(&mut self, names: &str, action: impl FnOnce(&mut Harness)) {
        let (held_modifiers, all_modifiers) =
            (self.held_modifiers, self.held_modifiers.with(mods(names)));
        if all_modifiers != held_modifiers {
            self.harness.exec.modifiers(all_modifiers);
        }
        action(&mut self.harness);
        if all_modifiers != held_modifiers {
            self.harness.exec.modifiers(held_modifiers);
        }
    }

    fn key(&mut self, mut press: KeyPress) {
        press.mods = press.mods.with(self.held_modifiers);
        self.harness.exec.modifiers(press.mods);
        self.harness.exec.key(&press);
        self.harness.exec.modifiers(self.held_modifiers);
    }

    fn scroll(&mut self, at: &Place, (delta, phase): (MouseScrollDelta, TouchPhase), mods: &str) {
        let at = self.move_pointer(at);
        self.with_modifiers(mods, |h| h.exec.wheel(at, delta, phase));
    }

    /// Проходит `time`, останавливаясь на сроках исполнителя, пока ничего не движется плавно.
    /// Плавное движение рисует один кадр, в самом конце.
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

    pub(super) fn step(&mut self, step: &Step) {
        let h = &mut self.harness;
        match step {
            Step::Key { shortcut, russian } => self.key(match russian {
                true => press::pressed_ru(shortcut),
                false => press::pressed(shortcut),
            }),
            Step::Type(text) => {
                for letter in text.chars() {
                    self.key(match letter {
                        '\n' => press::pressed("Enter"),
                        '\t' => press::pressed("Tab"),
                        letter => press::text(&letter.to_string()),
                    });
                    // Каждый символ начинает свою работу, и в списке она отдельная.
                    self.take_works();
                }
            }
            Step::Preedit(text, caret) => h.exec.compose(TextInput::Preedit(Preedit {
                text: text.clone(),
                caret: Some(*caret),
            })),
            Step::Compose(text) => h.exec.compose(TextInput::Composed(text.clone())),
            Step::Move(at) => _ = self.move_pointer(at),
            Step::Press { at, button, mods } => {
                let at = self.move_pointer(at);
                self.with_modifiers(mods, |h| h.exec.press(at, to_button(*button)));
            }
            Step::Release { at, button } => {
                let at = self.move_pointer(at);
                self.harness.exec.release(at, to_button(*button));
            }
            Step::HoldModifiers(names) => {
                self.held_modifiers = mods(names);
                self.harness.exec.modifiers(self.held_modifiers);
            }
            Step::Pinch { at, delta } => {
                self.move_pointer(at);
                let phase = match delta {
                    Some(_) => TouchPhase::Moved,
                    None => TouchPhase::Ended,
                };
                self.harness.exec.pinch(delta.unwrap_or_default(), phase);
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
                let at = self.move_pointer(at);
                for _ in 0..*times {
                    self.with_modifiers(mods, |h| {
                        h.exec.press(at, to_button(*button));
                        h.exec.release(at, to_button(*button));
                    });
                }
            }
            Step::Wheel {
                at,
                across,
                along,
                mods,
            } => {
                let delta = MouseScrollDelta::LineDelta(*across, *along);
                self.scroll(at, (delta, TouchPhase::Moved), mods);
            }
            Step::Touchpad {
                at,
                delta: offset,
                mods,
            } => {
                let delta = MouseScrollDelta::PixelDelta(offset.unwrap_or_default().into());
                let phase = match offset {
                    Some(_) => TouchPhase::Moved,
                    None => TouchPhase::Ended,
                };
                self.scroll(at, (delta, phase), mods);
            }
            Step::Time(millis) => self.wait(Duration::from_millis(*millis)),
            Step::Work(None) => self.work(),
            Step::Write { path, text } => {
                let file = h.path(path);
                let appeared = !file.exists();
                let missing_directories = (Path::new(path).ancestors().skip(1))
                    .take_while(|directory| !h.path(directory.to_str().unwrap()).exists());
                let mut changed: Vec<(&str, bool)> = missing_directories
                    .map(|directory| (directory.to_str().unwrap(), true))
                    .collect();
                changed.reverse();
                changed.push((path, appeared));
                fs::create_dir_all(file.parent().expect("каталог")).expect("каталог");
                fs::write(file, text).expect("файл записан");
                self.changed(&changed);
            }
            Step::Remove(path) => {
                let file = h.path(path);
                let result = match file.is_dir() {
                    true => fs::remove_dir_all(file),
                    false => fs::remove_file(file),
                };
                result.expect("удалено");
                self.changed(&[(path, true)]);
            }
            Step::Rename(from, to) => {
                let appeared = !h.path(to).exists();
                fs::rename(h.path(from), h.path(to)).expect("перенесено");
                self.changed(&[(from, true), (to, appeared)]);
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
                let menu = windows::listing(name, &h.path(""));
                h.exec
                    .send(ObserverProbeMsg::AskPopup(Box::new(PopupRequest::Menu(
                        menu,
                    ))));
            }
            Step::ComponentPanics(name) => h.exec.panic_component(component_id(name)),
            Step::Downloaded(megabytes) => h.exec.send(UpdatesMsg::Progress(megabytes << 20)),
            Step::ConnectionBreaks => h.updates(|updates| {
                updates.download_error = Some(UpdateError::NoConnection("github.com".into()));
            }),
            Step::DeliverReplies => _ = h.deliver_replies(),
            Step::ServerMessage(text) => {
                let text = text.replace("<проект>", &self.json_root);
                let notification: serde_json::Value = serde_json::from_str(&text).expect("JSON");
                h.send_server_notification(&notification);
                h.receive_all();
            }
            Step::Work(Some(name)) => self.work_named(name),
            Step::Frame(_) => unreachable!("кадр берёт `play`"),
        }
        self.take_works();
        let window_ops = self.harness.exec.take_window_ops();
        self.window_ops = window_ops.into_iter().map(window_op_words).collect();
    }

    /// Сообщает от имени слежки об изменениях; у каждого имени указано, появился или пропал ли
    /// файл.
    fn changed(&mut self, names: &[(&str, bool)]) {
        self.harness.watched_as(names);
        self.harness.receive_all();
    }

    /// Исполняет по порядку работы, названные в итогах `name`, пока они не кончатся; прочие ждут.
    fn work_named(&mut self, name: &str) {
        for _ in 0..MAX_WORK_ROUNDS {
            let (named, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.taken_works)
                .into_iter()
                .partition(|work| work_label(work) == Some(name));
            self.taken_works = rest;
            let is_idle = named.is_empty();
            for work in named {
                let finished_work = work.run(&*self.harness.system);
                self.harness.exec.work_finished(finished_work);
            }
            let has_message = self.harness.exec.receive_background();
            self.take_works();
            if is_idle && !has_message {
                return;
            }
        }
        panic!("работа `{name}` не стихает за {MAX_WORK_ROUNDS} кругов");
    }

    /// Исполняет по порядку все работы, пока они не кончатся.
    fn work(&mut self) {
        let mut last_works = Vec::new();
        for _ in 0..MAX_WORK_ROUNDS {
            let works = std::mem::take(&mut self.taken_works);
            let work_names: Vec<_> = works.iter().map(|it| (it.queue(), it.name())).collect();
            let is_idle = works.is_empty();
            for work in works {
                let finished_work = work.run(&*self.harness.system);
                self.harness.exec.work_finished(finished_work);
            }
            let has_message = self.harness.exec.receive_background();
            self.take_works();
            if is_idle && !has_message && self.taken_works.is_empty() {
                return;
            }
            last_works = work_names;
        }
        panic!("работа не стихает за {MAX_WORK_ROUNDS} кругов, последние: {last_works:?}");
    }

    pub(super) fn has_file(&self, path: &str) -> bool {
        self.harness.path(path).exists()
    }

    pub(super) fn is_closed(&self) -> bool {
        self.harness.exec.should_close()
    }

    pub(super) fn has_panicked(&self) -> bool {
        self.harness.exec.recent_panic_count() > 0
    }

    /// Проверяет, что кадр, нарисованный ещё раз, тот же.
    pub(super) fn check_frame(&mut self) {
        let exec = &mut self.harness.exec;
        exec.show_on_screen();
        exec.repaint();
        let damage = exec.screen().damage();
        assert!(damage.is_empty(), "второй кадр другой: {damage:?}");
    }

    /// Доводит начатое до конца и проверяет, что компоненты согласны между собой.
    pub(super) fn settle_and_check(&mut self) {
        self.work();
        let mut round = 0;
        while self.harness.deliver_replies() > 0 {
            self.take_works();
            self.work();
            round += 1;
            assert!(round < MAX_WORK_ROUNDS, "ответы не стихают");
        }
        self.check_frame();
        self.harness.check();
        self.take_works();
        // Проверка повторяет компонентам известия, и мигание начинается заново.
        self.harness.exec.repaint();
    }

    pub(super) fn picture(&mut self) -> Frame {
        let (width, height) = self.size;
        let mut points = vec![0; width * height];
        let drawn_entries = draw_log::drawn_by(|| self.harness.exec.raster(&mut points, self.size));

        Frame {
            width,
            height,
            points,
            list: drawn_entries.into_iter().map(DrawnEntry::from).collect(),
        }
    }

    /// Всё, что видно снаружи: название поля и значение.
    fn observe(&mut self) -> Vec<(String, String)> {
        let h = &self.harness;
        let prompt_fields = h.prompted(&self.last_list);
        self.last_list.clone_from(&prompt_fields[1].1);
        let root = h.path("");
        let relative_path = |path: &Path| {
            let path = path.strip_prefix(&root).unwrap_or(path);

            path.display().to_string()
        };
        let shown_files = h.see::<ShownFiles>(&()).expect("панели");
        let previewed_file = search_preview_text(&h.exec.views());
        let panes = h.exec.rows();
        let tab_words = |(pane, path): (usize, &std::path::PathBuf)| {
            let text = h.see::<Text>(path).expect("текст вкладки");
            let is_shown = match previewed_file.filter(|path| h.see::<Text>(path).is_some()) {
                // Файл предпросмотра показан, даже если вкладка не выбрана.
                Some(previewed_file) => previewed_file == path,
                None => shown_files.panes[pane].1.as_ref() == Some(path),
            };
            let is_active = shown_files.active_pane == shown_files.panes[pane].0;
            let marks = [
                (text.is_dirty, "+"),
                (is_shown && is_active, "*"),
                (is_shown && !is_active, "'"),
            ];
            let marks = marks
                .into_iter()
                .filter_map(|(is_set, mark)| is_set.then_some(mark));

            relative_path(path) + &marks.collect::<String>()
        };
        let pane_words = |pane: usize| {
            let tabs = panes[pane].iter().map(|path| tab_words((pane, path)));

            tabs.collect::<Vec<_>>().join(" ")
        };
        let mut fields: Vec<(String, String)> = (0..panes.len())
            .map(|pane| {
                let name = match (pane, panes.len()) {
                    (0, _) => "вкладки".to_owned(),
                    (_, 2) => "вкладки справа".to_owned(),
                    (pane, _) => format!("вкладки {}", pane + 1),
                };

                (name, pane_words(pane))
            })
            .collect();
        if panes.len() > 2 {
            fields.push(("разрезы".into(), h.splits()));
        }
        for path in panes.iter().flatten() {
            let (name, text) = (
                relative_path(path),
                &h.see::<Text>(path).expect("текст").snapshot,
            );
            let lines: Vec<_> = (0..text.line_count())
                .map(|index| text.line(index))
                .collect();
            fields.push((format!("текст {name}"), format!("{:?}", lines.join("\n"))));
            let position_words = |position: pepe_core::TextPosition| {
                format!("{}:{}", position.line, position.column)
            };
            let carets = h.see::<Caret>(path).expect("курсоры").carets.iter();
            let carets = carets.map(|range| match range.has_selection() {
                false => position_words(range.position),
                true => format!(
                    "{}-{}",
                    position_words(range.position),
                    position_words(range.anchor)
                ),
            });
            let carets = carets.collect::<Vec<_>>().join(" ");
            fields.push((format!("курсоры {name}"), carets));
        }
        let popups = h.popups().into_iter().chain(prompt_fields);
        fields.extend(popups.map(|(name, words)| (name.to_owned(), words)));
        let notice = h
            .notice()
            .map_or(String::new(), |(text, _)| text.to_owned());
        fields.push(("статус".into(), notice));
        let selected_setting = h
            .see::<crate::settings_screen::view::SettingsState>(&())
            .map(|it| it.selected);
        fields.push(("настройки".into(), format!("{selected_setting:?}")));
        fields.push(("масштаб".into(), self.sizes()));
        fields.push(("перенос".into(), h.is_wrapped().to_string()));
        fields.push(("дерево".into(), h.tree_words()));
        fields.push(("панель".into(), h.panel_words()));
        fields.push(("подсказка".into(), h.signature_hint()));
        fields.push(("работа".into(), h.work_word()));
        let clipboard = h.copied_text().unwrap_or_default();
        fields.push(("буфер".into(), format!("{clipboard:?}")));
        // Распаковывается ли показанный архив.
        let active_file = h.see::<ShownFiles>(&()).and_then(|it| it.active()).cloned();
        let is_unpacking = active_file.and_then(|path| match h.see::<ViewerContent>(&path) {
            Some(ViewerContentView::Archive { unpacking, .. }) => Some(*unpacking),
            _ => None,
        });
        fields.push(("распаковка".into(), format!("{is_unpacking:?}")));
        fields.push(("выход".into(), h.exec.should_close().to_string()));
        fields.push(("указатель".into(), h.exec.cursor_icon().name().into()));
        fields.push(("окно".into(), self.window_ops.join(", ")));
        let mut works: Vec<_> = self.taken_works.iter().filter_map(work_label).collect();
        // Сколько потоков читает каталоги, снаружи не видно: одинаковые работы подряд считаются
        // одной.
        works.dedup_by(|a, b| a == b && *a == "чтение каталога");
        fields.push((pepe_replay::JOBS_FIELD.into(), works.join(", ")));
        fields.extend(pepe_replay::files(&root));
        // Корень проекта пишется как `<проект>`, каталог настроек - как `<настройки>`.
        let root_path = root.display().to_string();
        let config_path = root.with_file_name("config").display().to_string();
        for (_, value) in &mut fields {
            *value = value.replace(root_path.trim_end_matches('/'), "<проект>");
            *value = value.replace(&config_path, "<настройки>");
        }

        fields
    }
}

/// Каталог записей найденных ошибок: их проверяют и сценарии `found_bugs`.
const FOUND_BUGS: &str = "ошибки";

/// Записи, в которых видны пути: подсказка с путём вкладки, дерево файлов, поиск по проекту, экран
/// настроек, скопированный путь.
const WITH_PATHS: [&str; 5] = [
    "вкладки-протяжка",
    "дерево-перенос",
    "поиск-по-проекту",
    "настройки-экран",
    "вкладки-меню",
];

/// Исполняет запись `replay/ошибки/<name>.txt` и возвращает последний кадр.
pub(super) fn last_frame(name: &str) -> Frame {
    let dir = pepe_replay::recordings_dir().join(FOUND_BUGS);
    let text = fs::read_to_string(dir.join(format!("{name}.txt"))).expect("запись");
    let recording = pepe_replay::parse(&text).expect("запись разобрана");
    let run_dir = RunDir::lock("pepe-seeded-s");
    let _ = fs::remove_dir_all(&run_dir.dir);
    pepe_core::local_revisions(1);
    let mut player = Player::new(&recording, &run_dir.dir);
    for (_, step) in &recording.steps {
        if !matches!(step, Step::Frame(_)) {
            player.step(step);
        }
    }

    player.picture()
}

/// Что видно после последнего шага записи `replay/ошибки/<name>.txt` по её принятому итогу: с ним
/// прогон сверяет `found_bugs_stay_fixed`.
pub(super) fn accepted_state(name: &str) -> BTreeMap<String, String> {
    let _lock = lock_accepted_outcomes();
    let dir = pepe_replay::recordings_dir().join(FOUND_BUGS).join("итоги");
    let text = fs::read_to_string(dir.join(name).join("итог.txt")).expect("итог записи");

    pepe_replay::last_state(&text)
}

/// Исполняет записи каталога `dir` с именами `names` (`None` - все) в каталоге прогонов
/// `run_dir_name`, а итоги пишет в `outcomes_dir`. Возвращает имена исполненных.
fn play_all(
    run_dir_name: &str,
    dir: &Path,
    names: Option<&[&str]>,
    outcomes_dir: &Path,
) -> BTreeSet<String> {
    let run_dir = RunDir::lock(run_dir_name);
    let mut recordings = pepe_replay::read(dir).expect("записи прочитаны");
    recordings.retain(|(name, _)| names.is_none_or(|names| names.contains(&&**name)));
    let is_absent = |name: &&&str| recordings.iter().all(|(it, _)| it != **name);
    let absent: Vec<_> = names.unwrap_or_default().iter().filter(is_absent).collect();
    assert!(absent.is_empty(), "записей нет: {absent:?}");
    assert!(!recordings.is_empty(), "записей нет");
    for (name, recording) in &recordings {
        let _ = fs::remove_dir_all(&run_dir.dir);
        play(name, recording, &run_dir.dir, &outcomes_dir.join(name));
    }

    recordings.into_iter().map(|(name, _)| name).collect()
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

/// Замок держат, пока принятые итоги читают или заменяют. Он в файле, а не в памяти: `nextest`
/// исполняет каждый тест своим процессом.
fn lock_accepted_outcomes() -> RunDir {
    RunDir::lock("pepe-replay-accepted")
}

/// Исполняет записи каталога `dir` в каталоге прогонов `run_dir_name` и сравнивает итоги с
/// принятыми, а с `PEPE_ACCEPT` - принимает новые.
fn check_against_accepted(run_dir_name: &str, dir: &Path) {
    let new_outcomes = TempDir::new("replay-out");
    let mut names = play_all(run_dir_name, dir, None, &new_outcomes);
    let accepted_outcomes = dir.join("итоги");
    if super::harness::accepts_outcomes() {
        // Другие тесты читают принятое: они ждут, пока каталог заменят.
        let _lock = lock_accepted_outcomes();
        match fs::remove_dir_all(&accepted_outcomes) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                panic!("прежние итоги не удалены: {error}")
            }
            _ => {}
        }
        copy_dir(&new_outcomes, &accepted_outcomes).expect("итоги приняты");
    } else {
        names.extend(pepe_replay::outcome_names(&accepted_outcomes));
        pepe_replay::assert_same(&accepted_outcomes, &new_outcomes, &names);
    }
}

#[test]
fn replay() {
    check_against_accepted(RunDir::SHARED_DIR_NAME, &pepe_replay::recordings_dir());
}

/// Записи найденных ошибок короткие, поэтому идут и в быстром наборе (профиль `mutants`).
#[test]
fn found_bugs_stay_fixed() {
    let dir = pepe_replay::recordings_dir().join(FOUND_BUGS);
    check_against_accepted("pepe-replay-found", &dir);
}

/// Итоги не зависят от каталога прогона: в другом каталоге байты те же.
#[test]
fn replay_elsewhere() {
    if super::harness::accepts_outcomes() {
        return;
    }
    let (outcomes_dir, dir) = (TempDir::new("replay-far"), pepe_replay::recordings_dir());
    let run_dir_name = "pepe-replay-in-a-longer-place";
    let names = play_all(run_dir_name, &dir, Some(&WITH_PATHS), &outcomes_dir);
    pepe_replay::assert_same(&dir.join("итоги"), &outcomes_dir, &names);
}
