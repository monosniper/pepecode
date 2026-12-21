//! Цикл без окна на настоящей системе: временные каталоги, потоки, часы.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

use pepe_lib::{
    config::settings::Settings,
    infra::util::TempDir,
    keymap::key_press::{KeyPress, press},
    platform::set_mode,
    session::rescue_files,
};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::ModifiersState,
};

use super::{
    Language, RealSystem, System, WakeFn,
    window_loop::{MIN_WAKE_INTERVAL, WindowLoop, WindowRequests},
};
use crate::{
    config::msg::ConfigMsg,
    disk::view::PendingWrite,
    exec::{
        Exec,
        input::{Cursor, Mods},
        view::{FileQuestion, Window, WindowView},
    },
    hints::view::Hover,
    panes::view::text_area,
    scenarios::harness::{Harness, outline, spot},
    servers::view::{LanguageServer, Outline, Problems},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Caret, Text, Viewport},
    },
};

/// Дольше этого ждать нечего.
const LIMIT: Duration = Duration::from_secs(20);

struct LoopFixture {
    home: TempDir,
    cycle: WindowLoop,
    woken: Receiver<()>,
}

/// Настройки без языков: система настоящая, и серверы он искал бы и ставил по-настоящему.
fn plainly() -> Box<Settings> {
    let mut settings = Box::new(Settings::default());
    settings.languages.fill(false);

    settings
}

fn wake() -> (WakeFn, Receiver<()>) {
    let (woke, woken) = mpsc::channel();

    (Arc::new(move || _ = woke.send(())), woken)
}

fn view() -> WindowView {
    WindowView {
        width: 800.0,
        height: 400.0,
        scale: 1.0,
        maximized: false,
        focused: false,
    }
}

/// Проект `name/p` с открытым файлом `file`; система - `edge`.
fn opened(
    name: &str,
    (file, text): (&str, &str),
    settings: impl FnOnce(&LoopFixture) -> Box<Settings>,
    edge: impl FnOnce(PathBuf, WakeFn) -> Arc<dyn System>,
) -> LoopFixture {
    let home = TempDir::new(name);
    let root = home.join("p");
    fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
    fs::write(root.join(file), text).unwrap();
    let (wake, woken) = wake();
    let world = edge(home.join("state"), wake.clone());
    let mut rig = LoopFixture {
        cycle: WindowLoop::new(world, root, view(), wake),
        woken,
        home,
    };
    rig.cycle.exec.send(ConfigMsg::Settings(settings(&rig)));
    let (path, how) = (
        rig.path(file),
        OpenParams {
            show: true,
            ..OpenParams::default()
        },
    );
    rig.cycle.exec.send(TextsMsg::Open {
        path: path.clone(),
        at: None,
        how,
    });
    rig.until("файл открыт", |exec| {
        exec.read::<Text>(&path).is_some()
    });

    rig
}

fn plain(name: &str, file: (&str, &str)) -> LoopFixture {
    opened(
        name,
        file,
        |_| plainly(),
        |state, wake| Arc::new(RealSystem::new(Some(state), wake)),
    )
}

/// Цикл проекта помощников сценариев с подложной системой: диск не ждёт, часы стоят.
/// Файл `name` открыт.
fn faked(h: &Harness, name: &str) -> LoopFixture {
    let (wake, woken) = wake();
    let mut rig = LoopFixture {
        cycle: WindowLoop::new(h.system.clone(), h.path(""), view(), wake),
        woken,
        home: TempDir::new("edge-faked"),
    };
    let (path, how) = (h.path(name), OpenParams::default());
    rig.cycle.exec.send(TextsMsg::Open {
        path: path.clone(),
        at: None,
        how: OpenParams { show: true, ..how },
    });
    rig.until("файл открыт", |exec| {
        exec.read::<Text>(&path).is_some()
    });

    rig
}

impl LoopFixture {
    fn path(&self, name: &str) -> PathBuf {
        self.home.join("p").join(name)
    }

    /// Один оборот цикла окна; спит не дольше `limit`.
    fn turn(&mut self, limit: Duration) -> WindowRequests {
        let asks = self.cycle.prepare_sleep();
        if asks.redraw {
            self.cycle.frame();
        }
        let until = asks.sleep_until.map(|at| at - Instant::now());
        let sleep = until.map_or(limit, |until| until.min(limit));
        if self.woken.recv_timeout(sleep).is_ok() {
            self.cycle.receive_background();
        }

        asks
    }

    fn until(&mut self, what: &str, done: impl Fn(&Exec) -> bool) {
        let mut start = Instant::now();
        while !done(&self.cycle.exec) {
            // Запись ждёт диска столько, сколько он занят другими.
            if self
                .cycle
                .exec
                .views()
                .ids::<PendingWrite>()
                .next()
                .is_some()
            {
                start = Instant::now();
            }
            assert!(start.elapsed() < LIMIT, "не дождались: {what}");
            self.turn(Duration::from_secs(1));
        }
    }

    /// Обороты за время `time`: сколько их и просили ли кадр.
    fn turns(&mut self, time: Duration) -> (usize, bool) {
        let (start, mut count, mut redraw) = (Instant::now(), 0, false);
        while let Some(left) = time.checked_sub(start.elapsed()) {
            redraw |= self.turn(left).redraw;
            count += 1;
        }

        (count, redraw)
    }

    /// Всё начатое кончилось.
    fn calm(&mut self) {
        let start = Instant::now();
        while self.turns(Duration::from_millis(300)) != (1, false) {
            assert!(start.elapsed() < LIMIT, "не стихает");
        }
    }

    fn until_text(&mut self, name: &str, text: &str) {
        let path = self.path(name);
        self.until(text, |exec| read(exec, &path).as_deref() == Some(text));
    }

    fn until_saved(&mut self, name: &str) {
        let path = self.path(name);
        self.until("файл записан", |exec| {
            let writing = exec.read::<PendingWrite>(&path).is_some();

            !writing && !exec.read::<Text>(&path).unwrap().dirty
        });
    }

    fn on_disk(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    fn key(&mut self, stroke: &str) {
        self.cycle.key(&press::pressed(stroke));
    }

    fn type_in(&mut self, text: &str) {
        self.cycle.key(&press::text(text));
    }

    fn event(&mut self, event: WindowEvent) {
        self.cycle.event(&event, false);
    }

    fn window(&self) -> WindowView {
        *self.cycle.exec.read::<Window>(&()).unwrap()
    }

    /// Указатель - в точку ряда `row` и символа `cell` текста `name`.
    fn point(&mut self, name: &str, row: usize, cell: usize) {
        let area = text_area(self.path(name));
        let at = spot(&self.cycle.exec, &area, row, cell);
        self.event(moved(at.x, at.y));
    }
}

fn read(exec: &Exec, path: &PathBuf) -> Option<String> {
    Some(exec.read::<Text>(path)?.snapshot.text())
}

fn moved(x: f64, y: f64) -> WindowEvent {
    WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(x, y),
    }
}

fn pressed(button: MouseButton) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Pressed,
        button,
    }
}

fn wheel(delta: MouseScrollDelta, phase: TouchPhase) -> WindowEvent {
    WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta,
        phase,
    }
}

fn lines() -> String {
    (0..200).map(|line| format!("строка {line}\n")).collect()
}

#[test]
fn file_is_edited_saved_and_reread_after_a_foreign_change() {
    let mut rig = plain("edge-save", ("a.txt", "раз"));
    rig.type_in("!");
    rig.key("Ctrl+S");
    rig.until_saved("a.txt");
    assert_eq!(rig.on_disk("a.txt"), "!раз");
    assert_eq!(fs::read_dir(rig.home.join("p")).unwrap().count(), 1);
    fs::write(rig.path("a.txt"), "чужое, подлиннее").unwrap();
    rig.until_text("a.txt", "чужое, подлиннее");
}

#[test]
fn recreated_project_directory_is_still_watched() {
    let mut rig = plain("edge-again", ("a.txt", "раз"));
    let root = rig.home.join("p");
    for turn in ["стёрт и создан", "унесён и создан"] {
        match turn {
            "стёрт и создан" => fs::remove_dir_all(&root).unwrap(),
            _ => fs::rename(&root, rig.home.join("q")).unwrap(),
        }
        rig.turns(Duration::from_millis(200));
        fs::create_dir(&root).unwrap();
        rig.turns(Duration::from_millis(200));
        for text in ["первый ", "второй, другой длины "] {
            let text = format!("{text}{turn}");
            fs::write(rig.path("a.txt"), &text).unwrap();
            rig.until_text("a.txt", &text);
        }
    }
}

#[test]
fn directory_recreated_with_its_parents_is_still_watched() {
    let mut rig = plain("edge-deep", ("a.txt", "раз"));
    let (home, root) = (rig.home.to_owned(), rig.home.join("p"));
    fs::remove_dir_all(&home).unwrap();
    rig.turns(Duration::from_millis(200));
    fs::create_dir(&home).unwrap();
    rig.turns(Duration::from_millis(200));
    fs::create_dir(&root).unwrap();
    rig.turns(Duration::from_millis(200));
    fs::write(rig.path("a.txt"), "снова здесь").unwrap();
    rig.until_text("a.txt", "снова здесь");
}

#[test]
fn neighbours_of_the_project_wake_nobody() {
    let mut rig = plain("edge-calm", ("a.txt", "раз"));
    rig.calm();
    fs::write(rig.home.join("чужой"), "").unwrap();
    assert_eq!(rig.turns(Duration::from_millis(300)), (1, false));
}

/// Система и цикл с файлом `sub/a.txt`, сменившимся молча: записан он через другое своё имя, в
/// каталоге, за которым не следят.
fn deaf(name: &str) -> (LoopFixture, Arc<RealSystem>) {
    let mut kept = None;
    let rig = opened(
        name,
        ("sub/a.txt", "раз"),
        |_| plainly(),
        |state, wake| {
            let edge = Arc::new(RealSystem::new(Some(state), wake));
            kept = Some(edge.clone());

            edge
        },
    );
    let other = rig.path("другой");
    fs::create_dir(&other).unwrap();
    fs::hard_link(rig.path("sub/a.txt"), other.join("a")).unwrap();
    fs::write(other.join("a"), "чужое, подлиннее").unwrap();

    (rig, kept.unwrap())
}

#[test]
fn lost_events_check_every_text() {
    let (mut rig, edge) = deaf("edge-lost");
    rig.calm();
    let path = rig.path("sub/a.txt");
    assert_eq!(read(&rig.cycle.exec, &path).as_deref(), Some("раз"));
    edge.report_lost_events();
    rig.until_text("sub/a.txt", "чужое, подлиннее");
}

#[test]
fn focused_window_checks_every_text() {
    let (mut rig, _) = deaf("edge-focus");
    rig.calm();
    rig.event(WindowEvent::Focused(true));
    rig.until_text("sub/a.txt", "чужое, подлиннее");
}

#[test]
fn closed_directory_is_not_a_deleted_file() {
    let mut rig = plain("edge-closed", ("a.txt", "раз"));
    let root = rig.home.join("p");
    set_mode(&root, 0).unwrap();
    rig.event(WindowEvent::Focused(true));
    rig.type_in("!");
    rig.key("Ctrl+S");
    rig.turns(Duration::from_millis(300));
    let (exec, path) = (&rig.cycle.exec, rig.path("a.txt"));
    let asked = exec.views().ids::<FileQuestion>().count();
    let text = exec.read::<Text>(&path).unwrap();
    let (dirty, kept) = (text.dirty, text.snapshot.text());
    set_mode(&root, 0o700).unwrap();
    assert_eq!((asked, dirty, kept.as_str()), (0, true, "!раз"));
    rig.key("Ctrl+S");
    rig.until_saved("a.txt");
    assert_eq!(rig.on_disk("a.txt"), "!раз");
}

#[test]
fn panicked_queue_thread_fails_its_work_only() {
    let h = Harness::new(&[("a.txt", "раз")], false);
    let (mut rig, path) = (faked(&h, "a.txt"), h.path("a.txt"));
    let written = |exec: &Exec| exec.read::<PendingWrite>(&path).is_none();
    // Запись такого символа у подложной системы не удаётся.
    rig.type_in("§");
    rig.key("Ctrl+S");
    assert!(!written(&rig.cycle.exec));
    rig.until("отказ", written);
    assert!(rig.cycle.exec.read::<Text>(&path).unwrap().dirty);
    rig.key("Backspace");
    rig.type_in("!");
    rig.key("Ctrl+S");
    rig.until("запись", written);
    assert!(!rig.cycle.exec.read::<Text>(&path).unwrap().dirty);
}

#[test]
fn window_closes_after_the_started_write() {
    let mut rig = plain("edge-exit", ("a.txt", "раз"));
    rig.calm();
    rig.type_in("!");
    rig.key("Ctrl+S");
    rig.event(WindowEvent::CloseRequested);
    assert!(!rig.turn(Duration::ZERO).exit);
    rig.until("выход", Exec::should_close);
    assert!(rig.turn(Duration::ZERO).exit);
    assert!(!rig.cycle.exec.crashed());
    let rig = ended(rig);
    assert_eq!(rig.on_disk("a.txt"), "!раз");
}

/// Цикл кончился за `LIMIT`; не кончился - он ждёт работ, которых никто не кончит.
fn ended(rig: LoopFixture) -> LoopFixture {
    let (done, end) = mpsc::channel();
    std::thread::spawn(move || {
        let mut rig = rig;
        rig.cycle.shut_down();
        let _ = done.send(rig);
    });

    end.recv_timeout(LIMIT)
        .expect("цикл не кончился: ждёт работ, о конце которых исполнителю не сказано")
}

fn rescued(rig: &LoopFixture) -> Vec<String> {
    let name = pepe_lib::session::projects::session_name(&rig.home.join("p"));
    let found = rescue_files::read(&rig.home.join("state/recovery").join(name));

    found.into_iter().map(|file| file.text).collect()
}

#[test]
fn lost_window_waits_for_the_write_and_rescues_the_rest() {
    let mut rig = plain("edge-gone", ("a.txt", "раз"));
    rig.type_in("!");
    rig.key("Ctrl+S");
    rig.type_in("?");
    let rig = ended(rig);
    assert_eq!(rig.on_disk("a.txt"), "!раз");
    assert_eq!(rescued(&rig), ["!?раз"]);
}

#[test]
fn third_panic_outside_components_closes_the_window() {
    let h = Harness::new(&[("a.txt", "раз")], false);
    let mut rig = faked(&h, "a.txt");
    rig.type_in("!");
    rig.cycle.exec.handle_internal_panic();
    assert_eq!(h.rescued("a.txt").as_deref(), Some("!раз"));
    rig.cycle.exec.handle_internal_panic();
    assert!(!rig.turn(Duration::ZERO).exit);
    rig.cycle.exec.handle_internal_panic();
    assert!(rig.turn(Duration::ZERO).exit);
    assert!(rig.cycle.exec.crashed());
}

#[test]
fn idle_window_sleeps_and_a_hidden_one_does_not_spin() {
    let h = Harness::new(&[("a.txt", &lines())], false);
    let mut rig = faked(&h, "a.txt");
    // Чтение каталога проекта, начатое вместе с чтением файла, могло ещё не дойти.
    rig.until("начатое кончено", |exec| {
        crate::status::view::current_indicator(&exec.views()).is_none()
    });
    rig.cycle.frame();
    let asks = rig.cycle.prepare_sleep();
    assert_eq!((asks.sleep_until, asks.redraw), (None, false));
    let at = spot(&rig.cycle.exec, &text_area(h.path("a.txt")), 3, 3);
    rig.event(moved(at.x, at.y));
    rig.event(wheel(
        MouseScrollDelta::LineDelta(0.0, -3.0),
        TouchPhase::Moved,
    ));
    // Кадр - к своему времени, а не к последнему пробуждению.
    assert!(rig.cycle.prepare_sleep().redraw);
    let (before, step) = (rig.cycle.exec.now(), Duration::from_millis(5));
    h.advance_clock(step);
    rig.cycle.frame();
    assert_eq!(rig.cycle.exec.now(), before + step);
    // Кадров композитор не даёт: плавная прокрутка будит не чаще своего шага.
    for _ in 0..3 {
        let asks = rig.cycle.prepare_sleep();
        assert!(asks.redraw);
        assert_eq!(
            asks.sleep_until,
            Some(rig.cycle.exec.now() + MIN_WAKE_INTERVAL)
        );
        h.advance_clock(MIN_WAKE_INTERVAL);
    }
    h.advance_clock(Duration::from_secs(5));
    rig.cycle.prepare_sleep();
    rig.cycle.frame();
    let asks = rig.cycle.prepare_sleep();
    assert_eq!((asks.sleep_until, asks.redraw), (None, false));
}

#[test]
fn frame_is_asked_when_the_drawn_is_removed() {
    let mut rig = plain("edge-frame", ("a.txt", "раз"));
    rig.calm();
    rig.key("Ctrl+W");
    let path = rig.path("a.txt");
    assert!(rig.cycle.exec.read::<Text>(&path).is_none());
    assert!(rig.cycle.prepare_sleep().redraw);
    rig.cycle.frame();
    assert!(!rig.cycle.prepare_sleep().redraw);
}

#[test]
fn window_events_become_the_window_view() {
    let mut rig = plain("edge-view", ("a.txt", "раз"));
    let size = PhysicalSize::new(1000, 500);
    rig.cycle.event(&WindowEvent::Resized(size), true);
    let wide = WindowView {
        width: 1000.0,
        height: 500.0,
        maximized: true,
        ..view()
    };
    assert_eq!(rig.window(), wide);
    rig.event(WindowEvent::Focused(true));
    let focused = WindowView {
        focused: true,
        ..wide
    };
    assert_eq!(rig.window(), focused);
    rig.event(WindowEvent::Focused(false));
    assert_eq!(rig.window(), wide);
}

#[test]
fn pointer_events_reach_the_text() {
    let mut rig = plain("edge-pointer", ("a.txt", &lines()));
    rig.calm();
    rig.point("a.txt", 2, 3);
    assert_eq!(rig.cycle.prepare_sleep().cursor, Some(Cursor::Text));
    assert_eq!(rig.cycle.prepare_sleep().cursor, None, "вид курсора тот же");
    rig.event(pressed(MouseButton::Middle));
    let path = rig.path("a.txt");
    let caret = |rig: &LoopFixture| rig.cycle.exec.read::<Caret>(&path).unwrap().cursor;
    assert_eq!(caret(&rig).line, 0);
    rig.event(pressed(MouseButton::Left));
    assert_eq!((caret(&rig).line, caret(&rig).column), (2, 3));

    let top = |rig: &LoopFixture| rig.cycle.exec.read::<Viewport>(&path).unwrap().top;
    rig.event(wheel(
        MouseScrollDelta::LineDelta(0.0, -1.0),
        TouchPhase::Moved,
    ));
    rig.calm();
    assert_eq!(top(&rig), 3.0);
    let line = rig.cycle.exec.views().look().line() as f64;
    let pixels = PhysicalPosition::new(0.0, line * 2.0);
    rig.event(wheel(
        MouseScrollDelta::PixelDelta(pixels),
        TouchPhase::Moved,
    ));
    rig.calm();
    assert!(top(&rig) < 3.0);

    rig.event(WindowEvent::CursorLeft {
        device_id: DeviceId::dummy(),
    });
    assert_eq!(rig.cycle.prepare_sleep().cursor, Some(Cursor::Default));
}

#[test]
fn keys_act_in_any_layout_and_type_only_plain_text() {
    let mut rig = plain("edge-keys", ("a.txt", ""));
    let path = rig.path("a.txt");
    let text = |rig: &LoopFixture| read(&rig.cycle.exec, &path).unwrap();
    for letter in ["я", " ", "é"] {
        rig.type_in(letter);
    }
    assert_eq!(text(&rig), "я é");
    rig.cycle.key(&press::pressed_ru("Ctrl+Я"));
    assert_ne!(text(&rig), "я é", "отмена");
    let before = text(&rig);

    let held = |mods: ModifiersState| WindowEvent::ModifiersChanged(mods.into());
    rig.event(held(ModifiersState::SUPER));
    assert!(
        rig.cycle.exec.views().modifiers_held(Mods::SUPER),
        "зажатое - исполнителю"
    );
    let typed = |rig: &LoopFixture, text: &str| {
        let mut pressed: KeyPress = press::text(text);
        pressed.mods = rig.cycle.mods();

        pressed
    };
    rig.cycle.key(&typed(&rig, "x"));
    assert_eq!(text(&rig), before, "с Super не набирают");
    rig.event(held(ModifiersState::empty()));
    rig.cycle.key(&typed(&rig, "\u{7}"));
    assert_eq!(text(&rig), before, "управляющий знак");
    rig.cycle.key(&typed(&rig, "x"));
    assert_ne!(text(&rig), before);
}

/// Настройки, в которых сервер Python - `SERVER` рядом с проектом.
fn python(rig: &LoopFixture) -> Box<Settings> {
    let file = rig.home.join("server.py");
    fs::write(&file, SERVER).unwrap();
    let (mut settings, python) = (plainly(), Language::Python.module());
    settings.languages[python] = true;
    settings.servers[python].command = format!("python3 {}", file.display());

    settings
}

/// Сервер языка: замечание к каждому присланному тексту, подсказка - слово "место" и место;
/// "умри" в тексте или версия не больше прежней - конец; структура файла - только
/// на первый вопрос. Запуски копятся в файле `starts`.
const SERVER: &str = include_str!("server.py");

fn alive(pid: &str) -> bool {
    Path::new("/proc").join(pid).join("cmdline").exists()
}

#[test]
fn language_server_is_notified_asked_and_put_out() {
    let mut kept = None;
    let mut rig = opened(
        "edge-server",
        ("a.py", "😀 имя"),
        python,
        |state, wake| {
            let edge = Arc::new(RealSystem::new(Some(state), wake));
            kept = Some(edge.clone());

            edge
        },
    );
    let path = rig.path("a.py");
    let python = Language::Python.module();
    let says = |exec: &Exec, said: &str| {
        let problems = exec.read::<Problems>(&path);

        problems.is_some_and(|it| it.iter().any(|(.., it)| it.message == said))
    };
    rig.until("замечание", |exec| says(exec, "😀 имя"));
    assert!(
        rig.cycle
            .exec
            .read::<LanguageServer>(&python)
            .is_some_and(|it| it.name.as_deref() == Some("server.py")),
        "готовый сервер назван"
    );
    rig.until("строение", |exec| {
        let shape = exec.read::<Outline>(&path).map(|it| outline(&it.symbols));

        shape == Some("снаружи")
    });
    rig.type_in("я");
    rig.until("замечание к правке", |exec| {
        says(exec, "я😀 имя")
    });

    // Место вопроса - в единицах UTF-16.
    rig.point("a.py", 0, 5);
    rig.until("подсказка", |exec| {
        let hint = exec.read::<Hover>(&());

        hint.is_some_and(|hint| hint.text.contains("место 0:"))
    });
    let hint = format!("{:?}", rig.cycle.exec.read::<Hover>(&()));
    assert!(
        !hint.contains("место 0:2") && !hint.contains("место 0:3"),
        "{hint}"
    );

    // Замечание к другой версии пришло раньше подсказки.
    assert!(says(&rig.cycle.exec, "я😀 имя"));

    let starts = rig.on_disk("starts");
    let pid = starts.trim();
    assert!(alive(pid), "{starts:?}");
    kept.unwrap().close();
    let start = Instant::now();
    while alive(pid) {
        assert!(start.elapsed() < LIMIT, "сервер пережил редактор");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn server_dead_at_once_is_not_raised_again() {
    let mut rig = opened("edge-dead", ("a.py", "умри"), python, |state, wake| {
        Arc::new(RealSystem::new(Some(state), wake))
    });
    let start = Instant::now();
    while !rig.path("starts").exists() {
        assert!(start.elapsed() < LIMIT, "не запущен");
        rig.turn(Duration::from_millis(50));
    }
    // Конец процесса и решение, поднимать ли сервер снова, - одна обработка события.
    rig.until("подписка мёртвого снята", |exec| {
        exec.subscriptions().len() < 2
    });
    assert_eq!(rig.on_disk("starts").lines().count(), 1);
}

/// Настоящий процесс чата: подложной claude выдаёт одно событие текста и выходит; ответ
/// дописан и во вкладку, и в файл стенограммы, конец чата - в строке статуса.
#[test]
fn chat_process_writes_its_script() {
    let home = TempDir::new("edge-chat-claude");
    let fake = home.join("claude.sh");
    let event =
        r#"{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"Привет"}}}"#;
    fs::write(&fake, format!("printf '%s\\n' '{event}'\n")).unwrap();
    let command = format!("sh {}", fake.display());
    let settings = move |_: &LoopFixture| {
        let mut settings = plainly();
        settings.claude = command.clone();
        settings
    };
    let world = |state, wake| -> Arc<dyn System> { Arc::new(RealSystem::new(Some(state), wake)) };
    let mut rig = opened("edge-chat", ("a.txt", "раз"), settings, world);
    rig.cycle
        .exec
        .send(crate::claude_chats::msg::ClaudeChatsMsg::OpenMessageLine);
    rig.until("строка сообщения", |exec| {
        exec.read::<crate::exec::view::Stack>(&())
            .is_some_and(|it| it.focused_area == crate::claude_chats::view::MESSAGE_LINE)
    });
    rig.type_in("да");
    rig.key("Enter");
    let script = pepe_lib::chat::home().unwrap().join("1.md");
    let said = |exec: &Exec| {
        let text = exec.read::<Text>(&script);

        text.map(|it| it.snapshot.text())
    };
    rig.until("сказанное во вкладке", |exec| {
        said(exec).is_some_and(|it| it.ends_with("Привет"))
    });
    rig.until("чат кончился", |exec| {
        let notice = exec.read::<crate::status::view::Notice>(&());
        let ended = pepe_ui::text::t(pepe_ui::text::UiText::ChatEnded);

        notice
            .and_then(Option::as_ref)
            .is_some_and(|it| it.text == ended)
    });
    let file = fs::read_to_string(&script).unwrap();
    assert_eq!(Some(file), said(&rig.cycle.exec));
    let _ = fs::remove_dir_all(pepe_lib::chat::home().unwrap());
}
