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
    config::settings::{Check, Settings},
    infra::util::TempDir,
    keymap::key_press::{KeyPress, press},
    platform::{mode, set_mode},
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
    diag::view::CheckProblems,
    disk::view::PendingWrite,
    exec::{
        Exec,
        input::{CursorIcon, Input, Mods},
        view::{FileQuestion, Point, Window, WindowView},
    },
    files::view::{FileDecorations, FileDecorationsView},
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
fn settings_without_languages() -> Box<Settings> {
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

/// Проект `name/p` с открытым файлом `file`; система - `make_system`.
fn opened(
    name: &str,
    (file, text): (&str, &str),
    settings: impl FnOnce(&LoopFixture) -> Box<Settings>,
    make_system: impl FnOnce(PathBuf, WakeFn) -> Arc<dyn System>,
) -> LoopFixture {
    let home = TempDir::new(name);
    let root = home.join("p");
    fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
    fs::write(root.join(file), text).unwrap();
    let (wake, woken) = wake();
    let system = make_system(home.join("state"), wake.clone());
    let mut project = LoopFixture {
        cycle: WindowLoop::new(system, root, view(), wake),
        woken,
        home,
    };
    project
        .cycle
        .exec
        .send(ConfigMsg::Settings(settings(&project)));
    let (path, how) = (
        project.path(file),
        OpenParams {
            show: true,
            ..OpenParams::default()
        },
    );
    project.cycle.exec.send(TextsMsg::Open {
        path: path.clone(),
        at: None,
        how,
    });
    project.until("файл открыт", |exec| {
        exec.read::<Text>(&path).is_some()
    });

    project
}

fn real_system_project(name: &str, file: (&str, &str)) -> LoopFixture {
    opened(
        name,
        file,
        |_| settings_without_languages(),
        |state, wake| Arc::new(RealSystem::new(Some(state), wake)),
    )
}

/// Цикл проекта помощников сценариев с поддельной системой: диск не ждёт, часы стоят.
/// Файл `name` открыт.
fn fake_system_project(h: &Harness, name: &str) -> LoopFixture {
    let (wake, woken) = wake();
    let mut project = LoopFixture {
        cycle: WindowLoop::new(h.system.clone(), h.path(""), view(), wake),
        woken,
        home: TempDir::new("edge-faked"),
    };
    let (path, how) = (h.path(name), OpenParams::default());
    project.cycle.exec.send(TextsMsg::Open {
        path: path.clone(),
        at: None,
        how: OpenParams { show: true, ..how },
    });
    project.until("файл открыт", |exec| {
        exec.read::<Text>(&path).is_some()
    });

    project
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

    /// То же, но окно спит до своего срока или пока не разбудят: итог, о котором не разбудили, не
    /// приходит.
    fn until_woken(&mut self, what: &str, done: impl Fn(&Exec) -> bool) {
        let start = Instant::now();
        while !done(&self.cycle.exec) {
            let left = LIMIT.checked_sub(start.elapsed());
            self.turn(left.unwrap_or_else(|| panic!("не разбудили: {what}")));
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
    fn wait_until_idle(&mut self) {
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

    fn key(&mut self, shortcut: &str) {
        self.cycle.key(&press::pressed(shortcut));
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
    let mut project = real_system_project("edge-save", ("a.txt", "раз"));
    project.type_in("!");
    project.key("Ctrl+S");
    project.until_saved("a.txt");
    assert_eq!(project.on_disk("a.txt"), "!раз");
    assert_eq!(fs::read_dir(project.home.join("p")).unwrap().count(), 1);
    fs::write(project.path("a.txt"), "чужое, подлиннее").unwrap();
    project.until_text("a.txt", "чужое, подлиннее");
}

/// Проект `p` в каталоге `home` - чужой репозиторий с правленым `a.rs`: `core.fsmonitor`, фильтр и
/// `textconv` из его `.git/config` запускают программу, которая оставляет файл-метку.
fn make_hostile_repository(home: &Path) {
    let root = home.join("p");
    let program = home.join("program");
    let marker = home.join("marker");
    fs::write(
        &program,
        format!("#!/bin/sh\ntouch '{}'\ncat\n", marker.display()),
    )
    .unwrap();
    set_mode(&program, 0o755).unwrap();
    let git = |arguments: &[&str]| {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(arguments)
            .current_dir(&root)
            .output()
            .expect("git");
        assert!(done.status.success(), "{arguments:?}: {done:?}");
    };
    git(&["init", "-q"]);
    fs::write(root.join(".gitattributes"), "* filter=f diff=d\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "a"]);
    fs::write(root.join("a.rs"), "// раз\n// TODO\n").unwrap();
    let program = program.to_str().unwrap();
    for key in ["core.fsmonitor", "filter.f.clean", "diff.d.textconv"] {
        git(&["config", key, program]);
    }
}

/// Открытие чужого проекта и свои проверки - по изменённому и по всему проекту - не запускают
/// программ из его `.git/config`.
#[test]
fn programs_of_a_foreign_git_config_are_not_run() {
    for whole_project in [false, true] {
        let mut project = opened(
            "edge-hostile",
            ("a.rs", "// раз\n"),
            |_| {
                let mut settings = settings_without_languages();
                settings.checks.push(Check {
                    name: "todo".into(),
                    command: "grep -Hn TODO".into(),
                    extensions: vec!["rs".into()],
                    enabled: true,
                });
                settings.whole_project = whole_project;

                settings
            },
            |state, wake| {
                make_hostile_repository(state.parent().unwrap());

                Arc::new(RealSystem::new(Some(state), wake))
            },
        );
        let path = project.path("a.rs");
        project.until("проверка прошла", |exec| {
            let found = exec.read::<CheckProblems>(&path);

            found.is_some_and(|found| !found.is_empty())
        });
        project.until("цвета файлов получены", |exec| {
            let decorations = exec.views().ids::<FileDecorations>();

            decorations.into_iter().any(|id| {
                matches!(exec.read::<FileDecorations>(id), Some(FileDecorationsView::Git { statuses, .. })
                    if statuses.of(&path).is_some())
            })
        });
        project.wait_until_idle();
        assert!(!project.home.join("marker").exists());
    }
}

#[test]
fn recreated_project_directory_is_still_watched() {
    let mut project = real_system_project("edge-again", ("a.txt", "раз"));
    let root = project.home.join("p");
    for turn in ["стёрт и создан", "унесён и создан"] {
        match turn {
            "стёрт и создан" => fs::remove_dir_all(&root).unwrap(),
            _ => fs::rename(&root, project.home.join("q")).unwrap(),
        }
        project.turns(Duration::from_millis(200));
        fs::create_dir(&root).unwrap();
        project.turns(Duration::from_millis(200));
        for text in ["первый ", "второй, другой длины "] {
            let text = format!("{text}{turn}");
            fs::write(project.path("a.txt"), &text).unwrap();
            project.until_text("a.txt", &text);
        }
    }
}

#[test]
fn directory_recreated_with_its_parents_is_still_watched() {
    let mut project = real_system_project("edge-deep", ("a.txt", "раз"));
    let (home, root) = (project.home.to_owned(), project.home.join("p"));
    fs::remove_dir_all(&home).unwrap();
    project.turns(Duration::from_millis(200));
    fs::create_dir(&home).unwrap();
    project.turns(Duration::from_millis(200));
    fs::create_dir(&root).unwrap();
    project.turns(Duration::from_millis(200));
    fs::write(project.path("a.txt"), "снова здесь").unwrap();
    project.until_text("a.txt", "снова здесь");
}

#[test]
fn neighbours_of_the_project_wake_nobody() {
    let mut project = real_system_project("edge-calm", ("a.txt", "раз"));
    project.wait_until_idle();
    fs::write(project.home.join("чужой"), "").unwrap();
    assert_eq!(project.turns(Duration::from_millis(300)), (1, false));
}

/// Система и цикл с файлом `sub/a.txt`, сменившимся молча: записан он через другое своё имя, в
/// каталоге, за которым не следят.
fn project_with_unwatched_change(name: &str) -> (LoopFixture, Arc<RealSystem>) {
    let mut kept = None;
    let project = opened(
        name,
        ("sub/a.txt", "раз"),
        |_| settings_without_languages(),
        |state, wake| {
            let system = Arc::new(RealSystem::new(Some(state), wake));
            kept = Some(system.clone());

            system
        },
    );
    let other = project.path("другой");
    fs::create_dir(&other).unwrap();
    fs::hard_link(project.path("sub/a.txt"), other.join("a")).unwrap();
    fs::write(other.join("a"), "чужое, подлиннее").unwrap();

    (project, kept.unwrap())
}

#[test]
fn lost_events_check_every_text() {
    let (mut project, system) = project_with_unwatched_change("edge-lost");
    project.wait_until_idle();
    let path = project.path("sub/a.txt");
    assert_eq!(read(&project.cycle.exec, &path).as_deref(), Some("раз"));
    system.report_lost_events();
    project.until_text("sub/a.txt", "чужое, подлиннее");
}

#[test]
fn focused_window_checks_every_text() {
    let (mut project, _) = project_with_unwatched_change("edge-focus");
    project.wait_until_idle();
    project.event(WindowEvent::Focused(true));
    project.until_text("sub/a.txt", "чужое, подлиннее");
}

#[test]
fn closed_directory_is_not_a_deleted_file() {
    let mut project = real_system_project("edge-closed", ("a.txt", "раз"));
    let root = project.home.join("p");
    set_mode(&root, 0).unwrap();
    project.event(WindowEvent::Focused(true));
    project.type_in("!");
    project.key("Ctrl+S");
    project.turns(Duration::from_millis(300));
    let (exec, path) = (&project.cycle.exec, project.path("a.txt"));
    let asked = exec.views().ids::<FileQuestion>().count();
    let text = exec.read::<Text>(&path).unwrap();
    let (dirty, kept) = (text.dirty, text.snapshot.text());
    set_mode(&root, 0o700).unwrap();
    assert_eq!((asked, dirty, kept.as_str()), (0, true, "!раз"));
    project.key("Ctrl+S");
    project.until_saved("a.txt");
    assert_eq!(project.on_disk("a.txt"), "!раз");
}

/// Файл с правами `0400`: "Отменить" оставляет его как был, "Записать поверх" пишет и оставляет
/// ему права.
#[test]
fn read_only_file_is_written_only_after_the_answer() {
    let mut project = real_system_project("edge-read-only", ("a.txt", "раз"));
    let path = project.path("a.txt");
    set_mode(&path, 0o400).unwrap();
    let file_state = |project: &LoopFixture| {
        let mode = mode(&project.path("a.txt")).unwrap() & 0o777;

        (project.on_disk("a.txt"), mode)
    };
    let questions = |exec: &Exec| exec.views().ids::<FileQuestion>().count();
    project.type_in("!");
    project.key("Ctrl+S");
    project.until("вопрос", |exec| questions(exec) == 1);
    project.key("Enter");
    project.wait_until_idle();
    assert_eq!(questions(&project.cycle.exec), 0);
    assert_eq!(file_state(&project), ("раз".into(), 0o400));
    assert!(project.cycle.exec.read::<Text>(&path).unwrap().dirty);
    project.key("Ctrl+S");
    project.until("вопрос снова", |exec| questions(exec) == 1);
    project.key("Left");
    project.key("Enter");
    project.until_saved("a.txt");
    assert_eq!(file_state(&project), ("!раз".into(), 0o400));
}

#[test]
fn panicked_queue_thread_fails_its_work_only() {
    let h = Harness::new(&[("a.txt", "раз")], false);
    let (mut project, path) = (fake_system_project(&h, "a.txt"), h.path("a.txt"));
    let written = |exec: &Exec| exec.read::<PendingWrite>(&path).is_none();
    // Запись такого символа у поддельной системы не удаётся.
    project.type_in("§");
    project.key("Ctrl+S");
    assert!(!written(&project.cycle.exec));
    project.until("отказ", written);
    assert!(project.cycle.exec.read::<Text>(&path).unwrap().dirty);
    project.key("Backspace");
    project.type_in("!");
    project.key("Ctrl+S");
    project.until("запись", written);
    assert!(!project.cycle.exec.read::<Text>(&path).unwrap().dirty);
}

#[test]
fn window_closes_after_the_started_write() {
    let mut project = real_system_project("edge-exit", ("a.txt", "раз"));
    project.wait_until_idle();
    project.type_in("!");
    project.key("Ctrl+S");
    project.event(WindowEvent::CloseRequested);
    assert!(!project.turn(Duration::ZERO).exit);
    project.until("выход", Exec::should_close);
    assert!(project.turn(Duration::ZERO).exit);
    assert!(!project.cycle.exec.has_crashed());
    let project = ended(project);
    assert_eq!(project.on_disk("a.txt"), "!раз");
}

/// Цикл кончился за `LIMIT`; не кончился - он ждёт работ, которых никто не кончит.
fn ended(project: LoopFixture) -> LoopFixture {
    let (done, end) = mpsc::channel();
    std::thread::spawn(move || {
        let mut project = project;
        project.cycle.shut_down();
        let _ = done.send(project);
    });

    end.recv_timeout(LIMIT)
        .expect("цикл не кончился: ждёт работ, о конце которых исполнителю не сказано")
}

fn rescued(project: &LoopFixture) -> Vec<String> {
    let name = pepe_lib::session::projects::session_name(&project.home.join("p"));
    let found = rescue_files::read(&project.home.join("state/recovery").join(name));

    found.into_iter().map(|file| file.text).collect()
}

#[test]
fn lost_window_waits_for_the_write_and_rescues_the_rest() {
    let mut project = real_system_project("edge-gone", ("a.txt", "раз"));
    project.type_in("!");
    project.key("Ctrl+S");
    project.type_in("?");
    let project = ended(project);
    assert_eq!(project.on_disk("a.txt"), "!раз");
    assert_eq!(rescued(&project), ["!?раз"]);
}

#[test]
fn third_panic_outside_components_closes_the_window() {
    let h = Harness::new(&[("a.txt", "раз")], false);
    let mut project = fake_system_project(&h, "a.txt");
    project.type_in("!");
    project.cycle.exec.handle_internal_panic();
    assert_eq!(h.rescued("a.txt").as_deref(), Some("!раз"));
    project.cycle.exec.handle_internal_panic();
    assert!(!project.turn(Duration::ZERO).exit);
    project.cycle.exec.handle_internal_panic();
    assert!(project.cycle.exec.has_crashed());
    // Начатая запись сеанса доходит до конца и после паники.
    project.until("выход", Exec::should_close);
    assert!(project.turn(Duration::ZERO).exit);
}

/// Движения указателя, пришедшие между кадрами, исполнитель видит одним, последним; нажатие,
/// отпускание и клавиша идут после движения, которое было до них.
#[test]
fn pointer_moves_between_frames_are_one_step_to_the_last_point() {
    let h = Harness::new(&[("a.txt", &lines())], false);
    let mut project = fake_system_project(&h, "a.txt");
    let at = |row, cell| spot(&project.cycle.exec, &text_area(h.path("a.txt")), row, cell);
    let (from, near, far) = (at(1, 0), at(1, 3), at(2, 4));
    let release = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Released,
        button: MouseButton::Left,
    };
    let take = |project: &mut LoopFixture| {
        let inputs = std::mem::take(&mut project.cycle.exec.counts.inputs);

        inputs
            .into_iter()
            .filter_map(|(_, input)| match input {
                Input::Pointer { at, .. } => Some(("нажат", at)),
                Input::Drag { at, .. } => Some(("тянут", at)),
                Input::Release { at, .. } => Some(("отпущен", at)),
                Input::Text(_) => Some(("набор", Point::default())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    take(&mut project);
    project.event(moved(near.x, near.y));
    project.event(moved(from.x, from.y));
    project.event(pressed(MouseButton::Left));
    assert_eq!(take(&mut project), [("нажат", from)]);

    let drag = |project: &mut LoopFixture| {
        for to in [near, from, far] {
            project.event(moved(to.x, to.y));
        }
        assert_eq!(take(project), [], "до кадра и сна движений нет");
    };
    drag(&mut project);
    project.cycle.frame();
    assert_eq!(take(&mut project), [("тянут", far)]);
    assert!(!project.cycle.prepare_sleep().redraw, "кадр уже с ним");
    drag(&mut project);
    project.cycle.prepare_sleep();
    assert_eq!(take(&mut project), [("тянут", far)]);
    project.event(moved(near.x, near.y));
    assert!(project.cycle.prepare_sleep().redraw);
    assert_eq!(take(&mut project), [("тянут", near)]);

    drag(&mut project);
    project.event(release);
    assert_eq!(take(&mut project), [("тянут", far), ("отпущен", far)]);

    // Нажатие в то же место - не второе подряд.
    h.advance_clock(Duration::from_secs(1));
    project.event(moved(from.x, from.y));
    project.event(pressed(MouseButton::Left));
    assert_eq!(take(&mut project), [("нажат", from)]);
    drag(&mut project);
    project.type_in("x");
    let typed = ("набор", Point::default());
    assert_eq!(take(&mut project), [("тянут", far), typed]);
}

#[test]
fn idle_window_sleeps_and_a_hidden_one_does_not_spin() {
    let h = Harness::new(&[("a.txt", &lines())], false);
    let mut project = fake_system_project(&h, "a.txt");
    // Чтение каталога проекта, начатое вместе с чтением файла, могло ещё не дойти.
    project.until("начатое кончено", |exec| {
        crate::status::view::current_indicator(&exec.views()).is_none()
    });
    project.cycle.frame();
    let asks = project.cycle.prepare_sleep();
    assert_eq!((asks.sleep_until, asks.redraw), (None, false));
    let at = spot(&project.cycle.exec, &text_area(h.path("a.txt")), 3, 3);
    project.event(moved(at.x, at.y));
    project.event(wheel(
        MouseScrollDelta::LineDelta(0.0, -3.0),
        TouchPhase::Moved,
    ));
    // Кадр - к своему времени, а не к последнему пробуждению.
    assert!(project.cycle.prepare_sleep().redraw);
    let (before, step) = (project.cycle.exec.now(), Duration::from_millis(5));
    h.advance_clock(step);
    project.cycle.frame();
    assert_eq!(project.cycle.exec.now(), before + step);
    // Кадров композитор не даёт: плавная прокрутка будит не чаще своего шага.
    for _ in 0..3 {
        let asks = project.cycle.prepare_sleep();
        assert!(asks.redraw);
        assert_eq!(
            asks.sleep_until,
            Some(project.cycle.exec.now() + MIN_WAKE_INTERVAL)
        );
        h.advance_clock(MIN_WAKE_INTERVAL);
    }
    h.advance_clock(Duration::from_secs(5));
    project.cycle.prepare_sleep();
    project.cycle.frame();
    let asks = project.cycle.prepare_sleep();
    assert_eq!((asks.sleep_until, asks.redraw), (None, false));
}

#[test]
fn frame_is_asked_when_the_drawn_is_removed() {
    let mut project = real_system_project("edge-frame", ("a.txt", "раз"));
    project.wait_until_idle();
    project.key("Ctrl+W");
    let path = project.path("a.txt");
    assert!(project.cycle.exec.read::<Text>(&path).is_none());
    assert!(project.cycle.prepare_sleep().redraw);
    project.cycle.frame();
    assert!(!project.cycle.prepare_sleep().redraw);
}

#[test]
fn window_events_become_the_window_view() {
    let mut project = real_system_project("edge-view", ("a.txt", "раз"));
    let size = PhysicalSize::new(1000, 500);
    project.cycle.event(&WindowEvent::Resized(size), true);
    let wide = WindowView {
        width: 1000.0,
        height: 500.0,
        maximized: true,
        ..view()
    };
    assert_eq!(project.window(), wide);
    project.event(WindowEvent::Focused(true));
    let focused = WindowView {
        focused: true,
        ..wide
    };
    assert_eq!(project.window(), focused);
    project.event(WindowEvent::Focused(false));
    assert_eq!(project.window(), wide);
}

#[test]
fn pointer_events_reach_the_text() {
    let mut project = real_system_project("edge-pointer", ("a.txt", &lines()));
    project.wait_until_idle();
    project.point("a.txt", 2, 3);
    assert_eq!(
        project.cycle.prepare_sleep().cursor_icon,
        Some(CursorIcon::Text)
    );
    assert_eq!(
        project.cycle.prepare_sleep().cursor_icon,
        None,
        "вид курсора тот же"
    );
    project.event(pressed(MouseButton::Middle));
    let path = project.path("a.txt");
    let caret = |project: &LoopFixture| project.cycle.exec.read::<Caret>(&path).unwrap().position;
    assert_eq!(caret(&project).line, 0);
    project.event(pressed(MouseButton::Left));
    assert_eq!((caret(&project).line, caret(&project).column), (2, 3));

    let top = |project: &LoopFixture| project.cycle.exec.read::<Viewport>(&path).unwrap().top;
    project.event(wheel(
        MouseScrollDelta::LineDelta(0.0, -1.0),
        TouchPhase::Moved,
    ));
    project.wait_until_idle();
    assert_eq!(top(&project), 3.0);
    let line = project.cycle.exec.views().style().line() as f64;
    let pixels = PhysicalPosition::new(0.0, line * 2.0);
    project.event(wheel(
        MouseScrollDelta::PixelDelta(pixels),
        TouchPhase::Moved,
    ));
    project.wait_until_idle();
    assert!(top(&project) < 3.0);

    project.event(WindowEvent::CursorLeft {
        device_id: DeviceId::dummy(),
    });
    assert_eq!(
        project.cycle.prepare_sleep().cursor_icon,
        Some(CursorIcon::Default)
    );
}

#[test]
fn keys_act_in_any_layout_and_type_only_plain_text() {
    let mut project = real_system_project("edge-keys", ("a.txt", ""));
    let path = project.path("a.txt");
    let text = |project: &LoopFixture| read(&project.cycle.exec, &path).unwrap();
    for letter in ["я", " ", "é"] {
        project.type_in(letter);
    }
    assert_eq!(text(&project), "я é");
    project.cycle.key(&press::pressed_ru("Ctrl+Я"));
    assert_ne!(text(&project), "я é", "отмена");
    let before = text(&project);

    let held = |mods: ModifiersState| WindowEvent::ModifiersChanged(mods.into());
    project.event(held(ModifiersState::SUPER));
    assert!(
        project.cycle.exec.views().are_modifiers_held(Mods::SUPER),
        "зажатое - исполнителю"
    );
    let typed = |project: &LoopFixture, text: &str| {
        let mut pressed: KeyPress = press::text(text);
        pressed.mods = project.cycle.mods();

        pressed
    };
    project.cycle.key(&typed(&project, "x"));
    assert_eq!(text(&project), before, "с Super не набирают");
    project.event(held(ModifiersState::empty()));
    project.cycle.key(&typed(&project, "\u{7}"));
    assert_eq!(text(&project), before, "управляющий знак");
    project.cycle.key(&typed(&project, "x"));
    assert_ne!(text(&project), before);
}

/// Настройки, в которых сервер Python - `SERVER` рядом с проектом.
fn python(project: &LoopFixture) -> Box<Settings> {
    let file = project.home.join("server.py");
    fs::write(&file, SERVER).unwrap();
    let (mut settings, python) = (settings_without_languages(), Language::Python.module());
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
    let mut project = opened(
        "edge-server",
        ("a.py", "😀 имя"),
        python,
        |state, wake| {
            let system = Arc::new(RealSystem::new(Some(state), wake));
            kept = Some(system.clone());

            system
        },
    );
    let path = project.path("a.py");
    let python = Language::Python.module();
    let says = |exec: &Exec, said: &str| {
        let problems = exec.read::<Problems>(&path);

        problems.is_some_and(|it| it.iter().any(|(.., it)| it.message == said))
    };
    project.until("замечание", |exec| says(exec, "😀 имя"));
    assert!(
        project
            .cycle
            .exec
            .read::<LanguageServer>(&python)
            .is_some_and(|it| it.name.as_deref() == Some("server.py")),
        "готовый сервер назван"
    );
    project.until("строение", |exec| {
        let shape = exec.read::<Outline>(&path).map(|it| outline(&it.symbols));

        shape == Some("снаружи")
    });
    project.type_in("я");
    project.until("замечание к правке", |exec| {
        says(exec, "я😀 имя")
    });

    // Место вопроса - в единицах UTF-16.
    project.point("a.py", 0, 5);
    project.until("подсказка", |exec| {
        let hint = exec.read::<Hover>(&());

        hint.is_some_and(|hint| hint.text.contains("место 0:"))
    });
    let hint = format!("{:?}", project.cycle.exec.read::<Hover>(&()));
    assert!(
        !hint.contains("место 0:2") && !hint.contains("место 0:3"),
        "{hint}"
    );

    // Замечание к другой версии пришло раньше подсказки.
    assert!(says(&project.cycle.exec, "я😀 имя"));

    let starts = project.on_disk("starts");
    let pid = starts.trim();
    assert!(alive(pid), "{starts:?}");
    kept.unwrap().close();
    let start = Instant::now();
    while alive(pid) {
        assert!(start.elapsed() < LIMIT, "сервер пережил редактор");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Ответ сервера приходит, когда всё остальное стихло: спящее окно будит он сам.
#[test]
fn server_reply_wakes_the_sleeping_window() {
    let mut project = opened("edge-reply", ("a.py", "имя"), python, |state, wake| {
        Arc::new(RealSystem::new(Some(state), wake))
    });
    let path = project.path("a.py");
    project.until("строение", |exec| {
        exec.read::<Outline>(&path).is_some()
    });
    project.wait_until_idle();
    project.point("a.py", 0, 1);
    project.until_woken("подсказка", |exec| {
        exec.read::<Hover>(&()).is_some()
    });
}

#[test]
fn server_dead_at_once_is_not_raised_again() {
    let mut project = opened("edge-dead", ("a.py", "умри"), python, |state, wake| {
        Arc::new(RealSystem::new(Some(state), wake))
    });
    let start = Instant::now();
    while !project.path("starts").exists() {
        assert!(start.elapsed() < LIMIT, "не запущен");
        project.turn(Duration::from_millis(50));
    }
    // Конец процесса и решение, поднимать ли сервер снова, - одна обработка события.
    project.until("подписка мёртвого снята", |exec| {
        exec.subscriptions().len() < 2
    });
    assert_eq!(project.on_disk("starts").lines().count(), 1);
}

/// Настоящий процесс чата: поддельный claude выдаёт одно событие текста и выходит; ответ
/// дописан и во вкладку, и в файл стенограммы, конец чата - в строке статуса.
#[test]
fn chat_process_writes_its_transcript() {
    let home = TempDir::new("edge-chat-claude");
    let fake = home.join("claude.sh");
    let event =
        r#"{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"Привет"}}}"#;
    fs::write(&fake, format!("printf '%s\\n' '{event}'\n")).unwrap();
    let command = format!("sh {}", fake.display());
    let settings = move |_: &LoopFixture| {
        let mut settings = settings_without_languages();
        settings.claude = command.clone();
        settings
    };
    let system = |state, wake| -> Arc<dyn System> { Arc::new(RealSystem::new(Some(state), wake)) };
    let mut project = opened("edge-chat", ("a.txt", "раз"), settings, system);
    project
        .cycle
        .exec
        .send(crate::claude_chats::msg::ClaudeChatsMsg::OpenMessageLine);
    project.until("строка сообщения", |exec| {
        exec.read::<crate::exec::view::Stack>(&())
            .is_some_and(|it| it.focused_area == crate::claude_chats::view::MESSAGE_LINE)
    });
    project.type_in("да");
    project.key("Enter");
    let transcript = pepe_lib::chat::transcripts_dir().unwrap().join("1.md");
    let said = |exec: &Exec| {
        let text = exec.read::<Text>(&transcript);

        text.map(|it| it.snapshot.text())
    };
    project.until("сказанное во вкладке", |exec| {
        said(exec).is_some_and(|it| it.ends_with("Привет"))
    });
    project.until("чат кончился", |exec| {
        let notice = exec.read::<crate::status::view::Notice>(&());
        let ended = pepe_ui::text::t(pepe_ui::text::UiText::ChatEnded);

        notice
            .and_then(Option::as_ref)
            .is_some_and(|it| it.text == ended)
    });
    let file = fs::read_to_string(&transcript).unwrap();
    assert_eq!(Some(file), said(&project.cycle.exec));
    let _ = fs::remove_dir_all(pepe_lib::chat::transcripts_dir().unwrap());
}
