//! Цикл окна без самого окна на настоящей системе: с временными каталогами, потоками и часами.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use pepe_ui::git_status::PathStatuses;

use pepe_lib::{
    config::settings::{Check, Settings},
    infra::{
        log,
        process::without_repository,
        util::{TempDir, write_program},
    },
    keymap::key_press::{KeyPress, press},
    platform::{mode, set_mode},
    session::rescue_files,
};
use pepe_ui::text::{LanguageChoice, UiLanguage, UiText, t};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceId, ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::ModifiersState,
};

use super::{
    Language, RealSystem, System, WakeFn,
    window_loop::{ImeRequest, MIN_WAKE_INTERVAL, WindowLoop, WindowRequests},
};
use crate::{
    config::msg::ConfigMsg,
    diag::view::CheckProblems,
    disk::view::PendingWrite,
    exec::{
        ComponentId, Exec,
        input::{CursorIcon, Input, Mods},
        view::{FileQuestion, Point, Window, WindowView, WorkView, Works},
    },
    files::view::{FileDecorations, FileDecorationsView},
    hints::view::Hover,
    panes::view::text_area,
    scenarios::{
        harness::{Harness, cell_point},
        vcs::git_command,
    },
    servers::view::{LanguageServer, Outline, Problems},
    status::view::BarNotice,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Caret, Text, Viewport},
    },
    vcs::{msg::VcsMsg, view::BranchLabel},
};

/// Дольше этого ничего не ждут: сценарий падает.
const MAX_WAIT_TIME: Duration = Duration::from_secs(20);

struct LoopFixture {
    temp_dir: TempDir,
    window_loop: WindowLoop,
    wake_receiver: Receiver<()>,
}

/// Настройки без языков. Система настоящая: она искала бы серверы языков и устанавливала бы их.
fn settings_without_languages() -> Box<Settings> {
    let mut settings = Box::new(Settings::default());
    settings.languages.fill(false);

    settings
}

fn wake_channel() -> (WakeFn, Receiver<()>) {
    let (sender, receiver) = mpsc::channel();

    (Arc::new(move || _ = sender.send(())), receiver)
}

fn window_view() -> WindowView {
    WindowView {
        width: 800.0,
        height: 400.0,
        scale: 1.0,
        maximized: false,
        focused: false,
    }
}

/// Проект `name/p` с открытым файлом `file` на системе, которую создаёт `make_system`.
fn open_project(
    name: &str,
    (file, text): (&str, &str),
    settings: impl FnOnce(&LoopFixture) -> Box<Settings>,
    make_system: impl FnOnce(PathBuf, WakeFn) -> Arc<dyn System>,
) -> LoopFixture {
    let temp_dir = TempDir::new(name);
    let root = temp_dir.join("p");
    fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
    fs::write(root.join(file), text).unwrap();
    let (wake, wake_receiver) = wake_channel();
    let system = make_system(temp_dir.join("state"), wake.clone());
    let mut project = LoopFixture {
        window_loop: WindowLoop::new(system, root, window_view(), wake),
        wake_receiver,
        temp_dir,
    };
    let mut settings = settings(&project);
    settings.ui_language = LanguageChoice::Fixed(UiLanguage::Russian);
    project.window_loop.exec.send(ConfigMsg::Settings(settings));
    let (path, params) = (
        project.path(file),
        OpenParams {
            show: true,
            ..OpenParams::default()
        },
    );
    project.window_loop.exec.send(TextsMsg::Open {
        path: path.clone(),
        at: None,
        params,
    });
    project.wait_until("файл открыт", |exec| {
        exec.read::<Text>(&path).is_some()
    });

    project
}

fn real_system_project(name: &str, file: (&str, &str)) -> LoopFixture {
    open_project(
        name,
        file,
        |_| settings_without_languages(),
        |state, wake| Arc::new(RealSystem::new(Some(state), wake)),
    )
}

/// Цикл окна для проекта сценария `h` с его поддельной системой, у которой часы стоят. Файл `name`
/// открыт.
fn fake_system_project(h: &Harness, name: &str) -> LoopFixture {
    let (wake, wake_receiver) = wake_channel();
    let mut project = LoopFixture {
        window_loop: WindowLoop::new(h.system.clone(), h.path(""), window_view(), wake),
        wake_receiver,
        temp_dir: TempDir::new("edge-faked"),
    };
    let (path, params) = (h.path(name), OpenParams::default());
    project.window_loop.exec.send(TextsMsg::Open {
        path: path.clone(),
        at: None,
        params: OpenParams {
            show: true,
            ..params
        },
    });
    project.wait_until("файл открыт", |exec| {
        exec.read::<Text>(&path).is_some()
    });

    project
}

impl LoopFixture {
    fn path(&self, name: &str) -> PathBuf {
        self.temp_dir.join("p").join(name)
    }

    /// Один оборот цикла окна; спит не дольше `limit`.
    fn turn(&mut self, limit: Duration) -> WindowRequests {
        let requests = self.window_loop.prepare_sleep();
        if requests.redraw {
            self.window_loop.frame();
        }
        let time_left = requests.sleep_until.map(|at| at - Instant::now());
        let sleep_time = time_left.map_or(limit, |time_left| time_left.min(limit));
        if self.wake_receiver.recv_timeout(sleep_time).is_ok() {
            self.window_loop.receive_background();
        }

        requests
    }

    fn wait_until(&mut self, awaited_state: &str, is_done: impl Fn(&Exec) -> bool) {
        let mut start = Instant::now();
        while !is_done(&self.window_loop.exec) {
            // Пока идёт запись, отсчёт начинается заново: диск бывает занят другими.
            if self
                .window_loop
                .exec
                .views()
                .ids::<PendingWrite>()
                .next()
                .is_some()
            {
                start = Instant::now();
            }
            assert!(
                start.elapsed() < MAX_WAIT_TIME,
                "не дождались: {awaited_state}"
            );
            self.turn(Duration::from_secs(1));
        }
    }

    /// То же, но окно спит до своего срока или пока его не разбудят. Если об итоге не сообщили,
    /// окно его не дождётся.
    fn wait_until_woken(&mut self, awaited_state: &str, is_done: impl Fn(&Exec) -> bool) {
        let start = Instant::now();
        while !is_done(&self.window_loop.exec) {
            let time_left = MAX_WAIT_TIME.checked_sub(start.elapsed());
            self.turn(time_left.unwrap_or_else(|| panic!("не разбудили: {awaited_state}")));
        }
    }

    /// Крутит цикл время `time`. Возвращает, сколько было оборотов и просили ли они кадр.
    fn turns(&mut self, time: Duration) -> (usize, bool) {
        let (start, mut turn_count, mut has_redraw) = (Instant::now(), 0, false);
        while let Some(time_left) = time.checked_sub(start.elapsed()) {
            has_redraw |= self.turn(time_left).redraw;
            turn_count += 1;
        }

        (turn_count, has_redraw)
    }

    /// Ждёт, пока кончится всё начатое.
    fn wait_until_idle(&mut self) {
        let start = Instant::now();
        while self.turns(Duration::from_millis(300)) != (1, false) {
            assert!(start.elapsed() < MAX_WAIT_TIME, "не стихает");
        }
    }

    fn wait_for_text(&mut self, name: &str, text: &str) {
        let path = self.path(name);
        self.wait_until(text, |exec| text_of(exec, &path).as_deref() == Some(text));
    }

    fn wait_for_save(&mut self, name: &str) {
        let path = self.path(name);
        self.wait_until("файл записан", |exec| {
            let is_writing = exec.read::<PendingWrite>(&path).is_some();

            !is_writing && !exec.read::<Text>(&path).unwrap().is_dirty
        });
    }

    fn on_disk(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    fn key(&mut self, shortcut: &str) {
        self.window_loop.key(&press::pressed(shortcut));
    }

    fn type_in(&mut self, text: &str) {
        self.window_loop.key(&press::text(text));
    }

    fn event(&mut self, event: WindowEvent) {
        self.window_loop.event(&event, false);
    }

    fn window(&self) -> WindowView {
        *self.window_loop.exec.read::<Window>(&()).unwrap()
    }

    /// Ставит указатель на символ `cell` ряда `row` текста `name`.
    fn point(&mut self, name: &str, row: usize, cell: usize) {
        let area = text_area(self.path(name));
        let at = cell_point(&self.window_loop.exec, &area, row, cell);
        self.event(pointer_moved(at.x, at.y));
    }
}

fn text_of(exec: &Exec, path: &PathBuf) -> Option<String> {
    Some(exec.read::<Text>(path)?.snapshot.text())
}

fn pointer_moved(x: f64, y: f64) -> WindowEvent {
    WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(x, y),
    }
}

fn button_pressed(button: MouseButton) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Pressed,
        button,
    }
}

fn wheel_turned(delta: MouseScrollDelta, phase: TouchPhase) -> WindowEvent {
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
    project.wait_for_save("a.txt");
    assert_eq!(project.on_disk("a.txt"), "!раз");
    assert_eq!(fs::read_dir(project.temp_dir.join("p")).unwrap().count(), 1);
    fs::write(project.path("a.txt"), "чужое, подлиннее").unwrap();
    project.wait_for_text("a.txt", "чужое, подлиннее");
}

/// Проект `p` в каталоге `home` становится чужим репозиторием с изменённым `a.rs`. Настройки
/// `core.fsmonitor`, фильтра и `textconv` в его `.git/config` запускают программу, которая создаёт
/// файл-метку.
fn make_hostile_repository(home: &Path) {
    let root = home.join("p");
    let program = home.join("program");
    let marker = home.join("marker");
    write_program(&program, &format!("touch '{}'\ncat", marker.display()));
    let git = |arguments: &[&str]| {
        let output = without_repository(std::process::Command::new("git"))
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(arguments)
            .current_dir(&root)
            .output()
            .expect("git");
        assert!(output.status.success(), "{arguments:?}: {output:?}");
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

/// Чужой проект открывается, а проверки идут по изменённому или по всему проекту, но программы из
/// его `.git/config` не запускаются.
#[test]
fn programs_of_a_foreign_git_config_are_not_run() {
    for whole_project in [false, true] {
        let mut project = open_project(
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
        project.wait_until("проверка прошла", |exec| {
            let problems = exec.read::<CheckProblems>(&path);

            problems.is_some_and(|problems| !problems.is_empty())
        });
        project.wait_until("цвета файлов получены", |exec| {
            let decorations = exec.views().ids::<FileDecorations>();

            decorations.into_iter().any(|id| {
                matches!(exec.read::<FileDecorations>(id), Some(FileDecorationsView::Git { statuses, .. })
                    if PathStatuses::of(&**statuses, &path).is_some())
            })
        });
        project.wait_until_idle();
        assert!(!project.temp_dir.join("marker").exists());
    }
}

#[test]
fn recreated_project_directory_is_still_watched() {
    let mut project = real_system_project("edge-again", ("a.txt", "раз"));
    let root = project.temp_dir.join("p");
    for change in ["стёрт и создан", "унесён и создан"] {
        match change {
            "стёрт и создан" => fs::remove_dir_all(&root).unwrap(),
            _ => fs::rename(&root, project.temp_dir.join("q")).unwrap(),
        }
        project.turns(Duration::from_millis(200));
        fs::create_dir(&root).unwrap();
        project.turns(Duration::from_millis(200));
        for text in ["первый ", "второй, другой длины "] {
            let text = format!("{text}{change}");
            fs::write(project.path("a.txt"), &text).unwrap();
            project.wait_for_text("a.txt", &text);
        }
    }
}

#[test]
fn directory_recreated_with_its_parents_is_still_watched() {
    let mut project = real_system_project("edge-deep", ("a.txt", "раз"));
    let (home, root) = (project.temp_dir.to_owned(), project.temp_dir.join("p"));
    // Редактор пишет в этот же каталог состояние: удаление ждёт конца записи.
    project.wait_until_idle();
    fs::remove_dir_all(&home).unwrap();
    project.turns(Duration::from_millis(200));
    // Каталог мог уже появиться вместе с каталогом состояния, который пишет редактор.
    fs::create_dir_all(&home).unwrap();
    project.turns(Duration::from_millis(200));
    fs::create_dir(&root).unwrap();
    project.turns(Duration::from_millis(200));
    fs::write(project.path("a.txt"), "снова здесь").unwrap();
    project.wait_for_text("a.txt", "снова здесь");
}

#[test]
fn neighbours_of_the_project_wake_nobody() {
    let mut project = real_system_project("edge-calm", ("a.txt", "раз"));
    project.wait_until_idle();
    fs::write(project.temp_dir.join("чужой"), "").unwrap();
    assert_eq!(project.turns(Duration::from_millis(300)), (1, false));
}

/// Система и цикл, в котором файл `sub/a.txt` изменился молча: его записали под другим именем, из
/// каталога, за которым не следят.
fn project_with_unwatched_change(name: &str) -> (LoopFixture, Arc<RealSystem>) {
    let mut created_system = None;
    let project = open_project(
        name,
        ("sub/a.txt", "раз"),
        |_| settings_without_languages(),
        |state, wake| {
            let system = Arc::new(RealSystem::new(Some(state), wake));
            created_system = Some(system.clone());

            system
        },
    );
    let other_dir = project.path("другой");
    fs::create_dir(&other_dir).unwrap();
    fs::hard_link(project.path("sub/a.txt"), other_dir.join("a")).unwrap();
    fs::write(other_dir.join("a"), "чужое, подлиннее").unwrap();

    (project, created_system.unwrap())
}

#[test]
fn lost_events_check_every_text() {
    let (mut project, system) = project_with_unwatched_change("edge-lost");
    project.wait_until_idle();
    let path = project.path("sub/a.txt");
    assert_eq!(
        text_of(&project.window_loop.exec, &path).as_deref(),
        Some("раз")
    );
    system.report_lost_events();
    project.wait_for_text("sub/a.txt", "чужое, подлиннее");
}

#[test]
fn focused_window_checks_every_text() {
    let (mut project, _) = project_with_unwatched_change("edge-focus");
    project.wait_until_idle();
    project.event(WindowEvent::Focused(true));
    project.wait_for_text("sub/a.txt", "чужое, подлиннее");
}

#[test]
fn closed_directory_is_not_a_deleted_file() {
    if !pepe_lib::platform::permissions_are_enforced() {
        return;
    }
    let mut project = real_system_project("edge-closed", ("a.txt", "раз"));
    let root = project.temp_dir.join("p");
    set_mode(&root, 0).unwrap();
    project.event(WindowEvent::Focused(true));
    project.type_in("!");
    project.key("Ctrl+S");
    project.turns(Duration::from_millis(300));
    let (exec, path) = (&project.window_loop.exec, project.path("a.txt"));
    let question_count = exec.views().ids::<FileQuestion>().count();
    let text = exec.read::<Text>(&path).unwrap();
    let (is_dirty, shown_text) = (text.is_dirty, text.snapshot.text());
    set_mode(&root, 0o700).unwrap();
    assert_eq!(
        (question_count, is_dirty, shown_text.as_str()),
        (0, true, "!раз")
    );
    project.key("Ctrl+S");
    project.wait_for_save("a.txt");
    assert_eq!(project.on_disk("a.txt"), "!раз");
}

/// Файл доступен только на чтение: "Отменить" оставляет его прежним, "Записать поверх" пишет в
/// него, но прав не меняет.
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
    project.wait_until("вопрос", |exec| questions(exec) == 1);
    project.key("Enter");
    project.wait_until_idle();
    assert_eq!(questions(&project.window_loop.exec), 0);
    assert_eq!(file_state(&project), ("раз".into(), 0o400));
    assert!(
        project
            .window_loop
            .exec
            .read::<Text>(&path)
            .unwrap()
            .is_dirty
    );
    project.key("Ctrl+S");
    project.wait_until("вопрос снова", |exec| questions(exec) == 1);
    project.key("Left");
    project.key("Enter");
    project.wait_for_save("a.txt");
    assert_eq!(file_state(&project), ("!раз".into(), 0o400));
}

#[test]
fn panicked_queue_thread_fails_its_work_only() {
    let h = Harness::new(&[("a.txt", "раз")], false);
    let (mut project, path) = (fake_system_project(&h, "a.txt"), h.path("a.txt"));
    let is_written = |exec: &Exec| exec.read::<PendingWrite>(&path).is_none();
    // Поддельная система паникует, когда пишет текст с таким символом.
    project.type_in("§");
    project.key("Ctrl+S");
    assert!(!is_written(&project.window_loop.exec));
    project.wait_until("отказ", is_written);
    assert!(
        project
            .window_loop
            .exec
            .read::<Text>(&path)
            .unwrap()
            .is_dirty
    );
    project.key("Backspace");
    project.type_in("!");
    project.key("Ctrl+S");
    project.wait_until("запись", is_written);
    assert!(
        !project
            .window_loop
            .exec
            .read::<Text>(&path)
            .unwrap()
            .is_dirty
    );
}

#[test]
fn window_closes_after_the_started_write() {
    let mut project = real_system_project("edge-exit", ("a.txt", "раз"));
    project.wait_until_idle();
    project.type_in("!");
    project.key("Ctrl+S");
    project.event(WindowEvent::CloseRequested);
    assert!(!project.turn(Duration::ZERO).exit);
    project.wait_until("выход", Exec::should_close);
    assert!(project.turn(Duration::ZERO).exit);
    assert!(!project.window_loop.exec.has_crashed());
    let project = shut_down(project);
    assert_eq!(project.on_disk("a.txt"), "!раз");
}

/// Завершает цикл и проверяет, что это заняло не больше `MAX_WAIT_TIME`: иначе он ждёт работ,
/// которые никто не кончит.
fn shut_down(project: LoopFixture) -> LoopFixture {
    let (sender, receiver) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut project = project;
        project.window_loop.shut_down();
        let _ = sender.send(project);
    });

    match receiver.recv_timeout(MAX_WAIT_TIME) {
        Ok(project) => project,
        Err(RecvTimeoutError::Timeout) => {
            panic!("цикл не кончился: ждёт работ, о конце которых исполнителю не сказано")
        }
        Err(RecvTimeoutError::Disconnected) => match thread.join() {
            Err(panic) => std::panic::resume_unwind(panic),
            Ok(()) => unreachable!("поток кончился, не отдав проект"),
        },
    }
}

fn rescued_texts(project: &LoopFixture) -> Vec<String> {
    let name = pepe_lib::session::projects::session_name(&project.temp_dir.join("p"));
    let directory = project.temp_dir.join("state/recovery").join(name);
    let rescued_files = rescue_files::read_all(&directory, rescue_files::decode_utf8);

    rescued_files
        .files
        .into_iter()
        .map(|file| file.text)
        .collect()
}

#[test]
fn lost_window_waits_for_the_write_and_rescues_the_rest() {
    let mut project = real_system_project("edge-gone", ("a.txt", "раз"));
    project.type_in("!");
    project.key("Ctrl+S");
    project.type_in("?");
    let project = shut_down(project);
    assert_eq!(project.on_disk("a.txt"), "!раз");
    assert_eq!(rescued_texts(&project), ["!?раз"]);
}

#[test]
fn third_panic_outside_components_closes_the_window() {
    let h = Harness::new(&[("a.txt", "раз")], false);
    let mut project = fake_system_project(&h, "a.txt");
    project.type_in("!");
    project.window_loop.exec.handle_internal_panic();
    assert_eq!(h.rescued_text("a.txt").as_deref(), Some("!раз"));
    project.window_loop.exec.handle_internal_panic();
    assert!(!project.turn(Duration::ZERO).exit);
    project.window_loop.exec.handle_internal_panic();
    assert!(project.window_loop.exec.has_crashed());
    // Начатая запись сеанса доходит до конца и после паники.
    project.wait_until("выход", Exec::should_close);
    assert!(project.turn(Duration::ZERO).exit);
}

/// Из движений указателя между двумя кадрами исполнитель видит только последнее. Нажатие,
/// отпускание и клавиша приходят после движений, которые были до них.
#[test]
fn pointer_moves_between_frames_are_one_step_to_the_last_point() {
    let h = Harness::new(&[("a.txt", &lines())], false);
    let mut project = fake_system_project(&h, "a.txt");
    let point_of = |row, cell| {
        cell_point(
            &project.window_loop.exec,
            &text_area(h.path("a.txt")),
            row,
            cell,
        )
    };
    let (start, near_point, far_point) = (point_of(1, 0), point_of(1, 3), point_of(2, 4));
    let button_released = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Released,
        button: MouseButton::Left,
    };
    let take_inputs = |project: &mut LoopFixture| {
        let inputs = std::mem::take(&mut project.window_loop.exec.counts.inputs);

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
    take_inputs(&mut project);
    project.event(pointer_moved(near_point.x, near_point.y));
    project.event(pointer_moved(start.x, start.y));
    project.event(button_pressed(MouseButton::Left));
    assert_eq!(take_inputs(&mut project), [("нажат", start)]);

    let move_thrice = |project: &mut LoopFixture| {
        for point in [near_point, start, far_point] {
            project.event(pointer_moved(point.x, point.y));
        }
        assert_eq!(take_inputs(project), [], "до кадра и сна движений нет");
    };
    move_thrice(&mut project);
    project.window_loop.frame();
    assert_eq!(take_inputs(&mut project), [("тянут", far_point)]);
    assert!(
        !project.window_loop.prepare_sleep().redraw,
        "кадр уже с ним"
    );
    move_thrice(&mut project);
    project.window_loop.prepare_sleep();
    assert_eq!(take_inputs(&mut project), [("тянут", far_point)]);
    project.event(pointer_moved(near_point.x, near_point.y));
    assert!(project.window_loop.prepare_sleep().redraw);
    assert_eq!(take_inputs(&mut project), [("тянут", near_point)]);

    move_thrice(&mut project);
    project.event(button_released);
    assert_eq!(
        take_inputs(&mut project),
        [("тянут", far_point), ("отпущен", far_point)]
    );

    // Нажатие в то же место - не второе подряд.
    h.advance_clock(Duration::from_secs(1));
    project.event(pointer_moved(start.x, start.y));
    project.event(button_pressed(MouseButton::Left));
    assert_eq!(take_inputs(&mut project), [("нажат", start)]);
    move_thrice(&mut project);
    project.type_in("x");
    let typed_text = ("набор", Point::default());
    assert_eq!(
        take_inputs(&mut project),
        [("тянут", far_point), typed_text]
    );
}

#[test]
fn idle_window_sleeps_and_a_hidden_one_does_not_spin() {
    let h = Harness::new(&[("a.txt", &lines())], false);
    let mut project = fake_system_project(&h, "a.txt");
    // Чтение каталога проекта начинается вместе с чтением файла и могло ещё не кончиться.
    project.wait_until("начатое кончено", |exec| {
        crate::status::view::shown_work(&exec.views()).is_none()
    });
    project.window_loop.frame();
    let requests = project.window_loop.prepare_sleep();
    assert_eq!((requests.sleep_until, requests.redraw), (None, false));
    let at = cell_point(&project.window_loop.exec, &text_area(h.path("a.txt")), 3, 3);
    project.event(pointer_moved(at.x, at.y));
    project.event(wheel_turned(
        MouseScrollDelta::LineDelta(0.0, -3.0),
        TouchPhase::Moved,
    ));
    // Кадр рисуется ко времени кадра, а не ко времени последнего пробуждения.
    assert!(project.window_loop.prepare_sleep().redraw);
    let (time_before, step) = (project.window_loop.exec.now(), Duration::from_millis(5));
    h.advance_clock(step);
    project.window_loop.frame();
    assert_eq!(project.window_loop.exec.now(), time_before + step);
    // Окно не показывает кадров: плавная прокрутка будит его не чаще своего шага.
    for _ in 0..3 {
        let requests = project.window_loop.prepare_sleep();
        assert!(requests.redraw);
        assert_eq!(
            requests.sleep_until,
            Some(project.window_loop.exec.now() + MIN_WAKE_INTERVAL)
        );
        h.advance_clock(MIN_WAKE_INTERVAL);
    }
    h.advance_clock(Duration::from_secs(5));
    project.window_loop.prepare_sleep();
    project.window_loop.frame();
    let requests = project.window_loop.prepare_sleep();
    assert_eq!((requests.sleep_until, requests.redraw), (None, false));
}

#[test]
fn frame_is_asked_when_the_drawn_is_removed() {
    let mut project = real_system_project("edge-frame", ("a.txt", "раз"));
    project.wait_until_idle();
    project.key("Ctrl+W");
    let path = project.path("a.txt");
    assert!(project.window_loop.exec.read::<Text>(&path).is_none());
    assert!(project.window_loop.prepare_sleep().redraw);
    project.window_loop.frame();
    assert!(!project.window_loop.prepare_sleep().redraw);
}

#[test]
fn window_events_become_the_window_view() {
    let mut project = real_system_project("edge-view", ("a.txt", "раз"));
    let size = PhysicalSize::new(1000, 500);
    project.window_loop.event(&WindowEvent::Resized(size), true);
    let maximized = WindowView {
        width: 1000.0,
        height: 500.0,
        maximized: true,
        ..window_view()
    };
    assert_eq!(project.window(), maximized);
    project.event(WindowEvent::Focused(true));
    let focused_view = WindowView {
        focused: true,
        ..maximized
    };
    assert_eq!(project.window(), focused_view);
    project.event(WindowEvent::Focused(false));
    assert_eq!(project.window(), maximized);
}

/// Масштаб и размер приходят двумя событиями: кадр верен и между ними, а точка щелчка после них -
/// та, что нарисована.
#[test]
fn scale_and_size_come_one_after_another() {
    let mut project = real_system_project("edge-scale", ("a.txt", &lines()));
    let ui_scale = |project: &LoopFixture| project.window_loop.exec.views().style().scale.ui;
    let initial_scale = ui_scale(&project);
    for (scale, width, height) in [(1.5, 1200, 600), (1.25, 1000, 500), (1.0, 800, 400)] {
        project.window_loop.set_scale(scale);
        assert_eq!(project.window().scale, scale);
        assert_eq!(ui_scale(&project), initial_scale * scale as f32);
        project.window_loop.frame();
        project.event(WindowEvent::Resized(PhysicalSize::new(width, height)));
        let view = WindowView {
            width: width.into(),
            height: height.into(),
            scale,
            ..window_view()
        };
        assert_eq!(project.window(), view);
        let row = height as usize / 100;
        project.point("a.txt", row, 3);
        project.event(button_pressed(MouseButton::Left));
        let caret = project
            .window_loop
            .exec
            .read::<Caret>(&project.path("a.txt"));
        let position = caret.unwrap().position;
        assert_eq!((position.line, position.column), (row, 3), "{scale}");
        project.event(WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Released,
            button: MouseButton::Left,
        });
    }
}

#[test]
fn pointer_events_reach_the_text() {
    let mut project = real_system_project("edge-pointer", ("a.txt", &lines()));
    project.wait_until_idle();
    project.point("a.txt", 2, 3);
    assert_eq!(
        project.window_loop.prepare_sleep().cursor_icon,
        Some(CursorIcon::Text)
    );
    assert_eq!(
        project.window_loop.prepare_sleep().cursor_icon,
        None,
        "вид курсора тот же"
    );
    project.event(button_pressed(MouseButton::Middle));
    let path = project.path("a.txt");
    let caret = |project: &LoopFixture| {
        project
            .window_loop
            .exec
            .read::<Caret>(&path)
            .unwrap()
            .position
    };
    assert_eq!(caret(&project).line, 0);
    project.event(button_pressed(MouseButton::Left));
    assert_eq!((caret(&project).line, caret(&project).column), (2, 3));

    let top = |project: &LoopFixture| {
        project
            .window_loop
            .exec
            .read::<Viewport>(&path)
            .unwrap()
            .top
    };
    project.event(wheel_turned(
        MouseScrollDelta::LineDelta(0.0, -1.0),
        TouchPhase::Moved,
    ));
    project.wait_until_idle();
    assert_eq!(top(&project), 3.0);
    let line = project.window_loop.exec.views().style().line() as f64;
    let pixels = PhysicalPosition::new(0.0, line * 2.0);
    project.event(wheel_turned(
        MouseScrollDelta::PixelDelta(pixels),
        TouchPhase::Moved,
    ));
    project.wait_until_idle();
    assert!(top(&project) < 3.0);

    project.event(WindowEvent::CursorLeft {
        device_id: DeviceId::dummy(),
    });
    assert_eq!(
        project.window_loop.prepare_sleep().cursor_icon,
        Some(CursorIcon::Default)
    );
}

#[test]
fn keys_act_in_any_layout_and_type_only_plain_text() {
    let mut project = real_system_project("edge-keys", ("a.txt", ""));
    let path = project.path("a.txt");
    let text = |project: &LoopFixture| text_of(&project.window_loop.exec, &path).unwrap();
    for letter in ["я", " ", "é"] {
        project.type_in(letter);
    }
    assert_eq!(text(&project), "я é");
    project.window_loop.key(&press::pressed_ru("Ctrl+Я"));
    assert_ne!(text(&project), "я é", "отмена");
    let old_text = text(&project);

    let modifiers_changed = |mods: ModifiersState| WindowEvent::ModifiersChanged(mods.into());
    project.event(modifiers_changed(ModifiersState::SUPER));
    assert!(
        project
            .window_loop
            .exec
            .views()
            .are_modifiers_held(Mods::SUPER),
        "зажатое - исполнителю"
    );
    let key_press = |project: &LoopFixture, text: &str| {
        let mut press: KeyPress = press::text(text);
        press.mods = project.window_loop.mods();

        press
    };
    project.window_loop.key(&key_press(&project, "x"));
    assert_eq!(text(&project), old_text, "с Super не набирают");
    project.event(modifiers_changed(ModifiersState::empty()));
    project.window_loop.key(&key_press(&project, "\u{7}"));
    assert_eq!(text(&project), old_text, "управляющий знак");
    project.window_loop.key(&key_press(&project, "x"));
    assert_ne!(text(&project), old_text);
}

/// Настройки, в которых сервер Python - скрипт `SERVER`, записанный рядом с проектом.
fn python_settings(project: &LoopFixture) -> Box<Settings> {
    let file = project.temp_dir.join("server.py");
    fs::write(&file, SERVER).unwrap();
    let (mut settings, module) = (settings_without_languages(), Language::Python.module());
    settings.languages[module] = true;
    settings.servers[module].command = format!("python3 {}", file.display());

    settings
}

/// Сервер языка. На каждый присланный текст отвечает замечанием, на вопрос о слове - словом "место"
/// и самим местом, а структуру файла отдаёт только на первый вопрос. Завершается, если в тексте
/// есть "умри" или версия не больше прежней. Запуски записывает в файл `starts`.
const SERVER: &str = include_str!("server.py");

fn is_process_running(pid: &str) -> bool {
    assert!(pid.parse::<u32>().is_ok(), "не номер процесса: {pid:?}");

    Path::new("/proc").join(pid).join("cmdline").exists()
}

#[test]
fn language_server_is_notified_asked_and_put_out() {
    let mut created_system = None;
    let mut project = open_project(
        "edge-server",
        ("a.py", "😀 имя"),
        python_settings,
        |state, wake| {
            let system = Arc::new(RealSystem::new(Some(state), wake));
            created_system = Some(system.clone());

            system
        },
    );
    let path = project.path("a.py");
    let module = Language::Python.module();
    let has_problem = |exec: &Exec, message: &str| {
        let problems = exec.read::<Problems>(&path);

        problems.is_some_and(|it| it.iter().any(|(.., it)| it.message == message))
    };
    project.wait_until("замечание", |exec| has_problem(exec, "😀 имя"));
    assert!(
        project
            .window_loop
            .exec
            .read::<LanguageServer>(&module)
            .is_some_and(|it| it.name.as_deref() == Some("server.py")),
        "готовый сервер назван"
    );
    project.wait_until("строение", |exec| {
        let symbol_name = exec
            .read::<Outline>(&path)
            .map(|it| it.file_structure.symbols[0].name.as_str());

        symbol_name == Some("снаружи")
    });
    project.type_in("я");
    project.wait_until("замечание к правке", |exec| {
        has_problem(exec, "я😀 имя")
    });

    // Место вопроса считается в единицах UTF-16.
    project.point("a.py", 0, 5);
    project.wait_until("подсказка", |exec| {
        let hint = exec.read::<Hover>(&());

        hint.is_some_and(|hint| hint.text.contains("место 0:"))
    });
    let hint = format!("{:?}", project.window_loop.exec.read::<Hover>(&()));
    assert!(
        !hint.contains("место 0:2") && !hint.contains("место 0:3"),
        "{hint}"
    );

    // Замечание к другой версии пришло раньше подсказки.
    assert!(has_problem(&project.window_loop.exec, "я😀 имя"));

    let start_log = project.on_disk("starts");
    let pid = start_log.trim();
    assert!(is_process_running(pid), "{start_log:?}");
    created_system.unwrap().close();
    let start = Instant::now();
    while is_process_running(pid) {
        assert!(start.elapsed() < MAX_WAIT_TIME, "сервер пережил редактор");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Сервер, который сообщает о работе, а в сообщениях окну и в ответах повторяет секреты.
const PROGRESS_SERVER: &str = include_str!("progress_server.py");

/// Тайна, которая стоит в открытом файле, в адресе и в сообщениях сервера.
const SECRET: &str = "glpat-Zx81secret-0123456789";

/// Журнал после работы с сервером, git и изменения на диске. Флаг и журнал - одни на процесс,
/// поэтому сценарий `name` идёт в отдельном: запуск самого теста с каталогом в `PEPE_TEST_LOG`.
fn log_of_a_session(name: &str, is_debug: bool) -> Option<String> {
    const DIRECTORY: &str = "PEPE_TEST_LOG";
    let Some(directory) = std::env::var_os(DIRECTORY) else {
        let directory = TempDir::new("edge-log");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("system::scenarios::{name}")])
            .env(DIRECTORY, &*directory)
            .env("PEPE_DEBUG", if is_debug { "1" } else { "0" })
            .env("GITLAB_TOKEN", "Zx81secret-из-окружения")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stdout.contains("1 passed"),
            "{}: {stdout}{stderr}",
            output.status
        );

        return Some(fs::read_to_string(directory.join("pepe.log")).unwrap());
    };
    log::set_debug(false);
    log::start(Some(directory.clone().into()));
    log!("начало");
    let mut project = open_project(
        "edge-debug",
        ("a.py", &format!("token = '{SECRET}'\n")),
        |project| {
            let settings = python_settings(project);
            fs::write(project.temp_dir.join("server.py"), PROGRESS_SERVER).unwrap();

            settings
        },
        |state, wake| {
            make_hostile_repository(state.parent().unwrap());

            Arc::new(RealSystem::new(Some(state), wake))
        },
    );
    project.wait_until("проект прочитан", |exec| {
        let server = exec.read::<LanguageServer>(&Language::Python.module());

        server.is_some_and(|server| server.project_indexed)
    });
    // На первый вопрос о структуре сервер отвечает отказом, после правки - ответом.
    project.wait_until_idle();
    project.type_in("я");
    let path = project.path("a.py");
    project.wait_until("структура", |exec| {
        exec.read::<Outline>(&path).is_some()
    });
    project.wait_until_idle();
    fs::write(project.path("b.py"), "").unwrap();
    let start = Instant::now();
    while !project.path("told").exists() {
        assert!(start.elapsed() < MAX_WAIT_TIME, "серверу не сказано");
        project.turn(Duration::from_millis(50));
    }
    // Открытый журнал меняется от каждой записи, но писать о нём самом нечего: иначе записям не
    // было бы конца.
    let journal = PathBuf::from(directory).join("pepe.log");
    let params = OpenParams {
        show: true,
        ..OpenParams::default()
    };
    project.window_loop.exec.send(TextsMsg::Open {
        path: journal.clone(),
        at: None,
        params,
    });
    project.wait_until("журнал открыт", |exec| {
        exec.read::<Text>(&journal).is_some()
    });
    log!("после открытия");
    log::flush();
    // О файле, записанном позже журнала, слежка уже сказала - значит, сказала бы и о журнале.
    fs::write(project.path("c.py"), "").unwrap();
    let start = Instant::now();
    // О слежке говорит только журнал отладки.
    while is_debug && !fs::read_to_string(&journal).unwrap().contains("/p/c.py") {
        assert!(start.elapsed() < MAX_WAIT_TIME, "слежка молчит");
        project.turn(Duration::from_millis(50));
        log::flush();
    }
    project.wait_until_idle();
    log::flush();

    None
}

#[test]
fn debug_log_tells_about_servers_work_git_and_the_disk() {
    let name = "debug_log_tells_about_servers_work_git_and_the_disk";
    let Some(log) = log_of_a_session(name, true) else {
        return;
    };
    // После даты и времени стоит метка части.
    let lines = |part: &str| -> Vec<&str> {
        let texts = log.lines().filter_map(|line| line.splitn(3, ' ').nth(2));

        texts.filter_map(|text| text.strip_prefix(part)).collect()
    };
    let has = |part: &str, words: &[&str]| {
        let lines = lines(part);
        let has_words = |line: &&str| words.iter().all(|word| line.contains(word));
        assert!(lines.iter().any(has_words), "{part} {words:?}: {lines:#?}");
    };
    has("lsp > ", &["server.py initialize id 0", "capabilities"]);
    has("lsp < ", &["ответ initialize id 0", " B, ", " мс: "]);
    has("lsp > ", &["textDocument/didOpen", "/a.py v1"]);
    has("lsp < ", &["window/workDoneProgress/create id 7", "scan"]);
    has("lsp > ", &["ответ window/workDoneProgress/create id 7"]);
    has("lsp < ", &["$/progress", "begin", "Indexing"]);
    has("lsp < ", &["$/progress", "report", "3/10"]);
    has("lsp < ", &["window/logMessage", "Authorization: ***"]);
    has("lsp < ", &["window/logMessage", "ключ=***"]);
    has("lsp < ", &["ответ textDocument/", "нет такого"]);
    let source = "Servers, server.py \"Indexing\"";
    has("work ", &["начало WorkIndexing", source]);
    has("work ", &["смена WorkIndexing 30%", source, "3/10 (scan)"]);
    has("work ", &["конец WorkIndexing", " мс", source]);
    has("lsp < ", &["$/progress", "Uncreated"]);
    assert!(!lines("work ").iter().any(|line| line.contains("Uncreated")));
    has("git ", &["config --list", "/p]", "код 0", " мс"]);
    has("watch ", &["пришло", "/p/b.py"]);
    has("watch ", &["отправлено server.py", "созданы [", "/p/b.py]"]);
    assert!(log.contains("после открытия"));
    assert!(!lines("watch ").iter().any(|line| line.contains("pepe.log")));
    assert_no_secrets(&log);
}

/// Секретов окружения и настроек в журнале нет.
fn assert_no_secrets(log: &str) {
    for secret in ["Zx81secret", "имя-и-пароль"] {
        assert!(!log.contains(secret), "{log}");
    }
}

#[test]
fn ordinary_log_has_no_details() {
    let Some(log) = log_of_a_session("ordinary_log_has_no_details", false) else {
        return;
    };
    assert_no_secrets(&log);
    assert!(log.contains("начало"), "{log}");
    for part in ["lsp >", "lsp <", "work", "git", "watch"] {
        let has_part = log.lines().any(|line| {
            let text = line.splitn(3, ' ').nth(2);

            text.is_some_and(|text| text.starts_with(&format!("{part} ")))
        });
        assert!(!has_part, "{part}: {log}");
    }
}

/// Ответ сервера приходит, когда всё остальное кончилось: спящее окно должен разбудить он сам.
#[test]
fn server_reply_wakes_the_sleeping_window() {
    let mut project = open_project(
        "edge-reply",
        ("a.py", "имя"),
        python_settings,
        |state, wake| Arc::new(RealSystem::new(Some(state), wake)),
    );
    let path = project.path("a.py");
    project.wait_until("строение", |exec| {
        exec.read::<Outline>(&path).is_some()
    });
    project.wait_until_idle();
    project.point("a.py", 0, 1);
    project.wait_until_woken("подсказка", |exec| {
        exec.read::<Hover>(&()).is_some()
    });
}

#[test]
fn server_dead_at_once_is_not_raised_again() {
    let mut project = open_project(
        "edge-dead",
        ("a.py", "умри"),
        python_settings,
        |state, wake| Arc::new(RealSystem::new(Some(state), wake)),
    );
    let start = Instant::now();
    while !project.path("starts").exists() {
        assert!(start.elapsed() < MAX_WAIT_TIME, "не запущен");
        project.turn(Duration::from_millis(50));
    }
    // Конец процесса и решение, запускать ли сервер снова, - одна обработка события.
    // Остаётся слежка за каталогом проекта и за каталогом его настроек.
    project.wait_until("подписка мёртвого снята", |exec| {
        exec.subscriptions().len() == 2
    });
    assert_eq!(project.on_disk("starts").lines().count(), 1);
}

/// Метод ввода включён, пока набирать есть куда, знает место курсора, а прерванный набор
/// начинается заново.
#[test]
fn input_method_follows_the_caret_and_types_into_the_text() {
    let h = Harness::new(&[("a.txt", "abc\n")], false);
    let mut project = fake_system_project(&h, "a.txt");
    project.event(WindowEvent::Focused(true));
    let path = h.path("a.txt");
    let requests = |project: &mut LoopFixture| project.window_loop.prepare_sleep().ime;
    let caret = |project: &LoopFixture| project.window_loop.exec.text_caret().unwrap();
    let first = caret(&project);
    assert_eq!(
        requests(&mut project),
        [ImeRequest::Allow(true), ImeRequest::Caret(first)]
    );
    assert_eq!(requests(&mut project), [], "ничего не сменилось");
    // Место в неподтверждённом тексте - в байтах.
    project.event(WindowEvent::Ime(Ime::Preedit("你好".into(), Some((3, 3)))));
    let caret_while_composing = caret(&project);
    assert!(caret_while_composing.x > first.x);
    assert_eq!(
        requests(&mut project),
        [ImeRequest::Caret(caret_while_composing)]
    );
    project.event(WindowEvent::Ime(Ime::Preedit(String::new(), None)));
    project.event(WindowEvent::Ime(Ime::Commit("你好".into())));
    let exec = &project.window_loop.exec;
    assert_eq!(text_of(exec, &path).as_deref(), Some("你好abc\n"));
    let caret_after_confirm = caret(&project);
    assert_eq!(
        requests(&mut project),
        [ImeRequest::Caret(caret_after_confirm)]
    );
    // Скрытый курсор метод ввода оставляет там, где он был.
    project.event(WindowEvent::Ime(Ime::Preedit("ni".into(), None)));
    assert_eq!(requests(&mut project), []);
    project.event(pointer_moved(600.0, 300.0));
    project.event(button_pressed(MouseButton::Left));
    let caret_after_click = caret(&project);
    assert_eq!(
        requests(&mut project),
        [
            ImeRequest::Allow(false),
            ImeRequest::Allow(true),
            ImeRequest::Caret(caret_after_click)
        ]
    );
    // Метод ввода выключился сам: неподтверждённого больше нет.
    project.event(WindowEvent::Ime(Ime::Preedit("ni".into(), Some((0, 2)))));
    let with_preedit = project.window_loop.exec.frame_count();
    project.event(WindowEvent::Ime(Ime::Disabled));
    assert!(project.window_loop.exec.frame_count() > with_preedit);
    assert_eq!(caret(&project), caret_after_click);
}

/// Проект на ветке `main`, которая отстала от сервера на один коммит с файлами `a.txt` и `b.txt`.
/// `setup` получает его каталог.
fn outdated_branch(name: &str, setup: impl FnOnce(&Path)) -> LoopFixture {
    let prepare = |root: &Path| {
        let git = |arguments: &[&str]| {
            let output = git_command(root, arguments).output().unwrap();
            assert!(output.status.success(), "{arguments:?}: {output:?}");
        };
        fs::write(root.join("b.txt"), "прежняя б\n").unwrap();
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "начало"]);
        for name in ["a.txt", "b.txt"] {
            fs::write(root.join(name), "новое\n").unwrap();
        }
        git(&["commit", "-q", "-am", "обновление"]);
        git(&["init", "-q", "--bare", ".git/server"]);
        git(&["remote", "add", "origin", ".git/server"]);
        git(&["push", "-q", "origin", "main"]);
        git(&["reset", "-q", "--hard", "HEAD~1"]);
        setup(root);
    };
    let mut project = open_project(
        name,
        ("a.txt", "прежняя а\n"),
        |_| settings_without_languages(),
        |state, wake| {
            prepare(&state.with_file_name("p"));

            Arc::new(RealSystem::new(Some(state), wake))
        },
    );
    project.wait_until("ветка известна", |exec| {
        let heading = exec.read::<BranchLabel>(&());

        heading.is_some_and(|heading| heading.branch == "main")
    });

    project
}

fn git_work(exec: &Exec) -> Option<WorkView> {
    exec.read::<Works>(&ComponentId::Vcs)?.first().cloned()
}

fn head_subject(project: &LoopFixture) -> String {
    let command = ["log", "-1", "--format=%s"];
    let output = git_command(&project.path(""), &command).output().unwrap();

    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Фильтр, на котором git стоит посреди записи файлов, пока в `.git` не появится `go`.
fn pause_the_checkout(root: &Path) {
    let script = root.join(".git/slow-smudge");
    let wait = "touch .git/started\nwhile [ ! -e .git/go ]; do sleep 0.01; done\ncat";
    write_program(&script, wait);
    fs::write(root.join(".git/info/attributes"), "* filter=slow\n").unwrap();
    let smudge = format!("'{}'", script.display());
    let command = ["config", "filter.slow.smudge", &smudge];
    assert!(git_command(root, &command).status().unwrap().success());
}

/// Просьба остановиться и закрытие окна посреди слияния его не прерывают: окно ждёт конца.
#[test]
fn merge_is_finished_whatever_is_asked() {
    let mut project = outdated_branch("edge-merge", pause_the_checkout);
    project.window_loop.exec.send(VcsMsg::Update);
    let started = project.path(".git/started");
    project.wait_until("слияние пишет файлы", |exec| {
        started.exists() && git_work(exec).is_some_and(|it| it.label == UiText::WorkMerging)
    });
    assert!(!git_work(&project.window_loop.exec).unwrap().can_stop);
    project.window_loop.exec.send(VcsMsg::StopWrite);
    project.event(WindowEvent::CloseRequested);
    // Прерванный git успел бы убрать замок индекса.
    project.turns(Duration::from_millis(300));
    assert!(project.path(".git/index.lock").exists());
    assert!(!project.window_loop.exec.should_close());
    fs::write(project.path(".git/go"), "").unwrap();
    project.wait_until("выход", Exec::should_close);
    assert_eq!(head_subject(&project), "обновление");
    assert_eq!(project.on_disk("a.txt"), "новое\n");
    assert_eq!(project.on_disk("b.txt"), "новое\n");
}

/// Остановленная загрузка завершает git, и слияние не начинается.
#[test]
fn stopped_download_starts_no_merge() {
    let mut project = outdated_branch("edge-fetch", |root| {
        let script = root.join(".git/slow-upload");
        write_program(&script, "touch .git/started\nexec sleep 60");
        let upload = format!("'{}'", script.display());
        let command = ["config", "remote.origin.uploadpack", &upload];
        assert!(git_command(root, &command).status().unwrap().success());
    });
    project.window_loop.exec.send(VcsMsg::Update);
    project.wait_until("идёт загрузка", |exec| {
        git_work(exec).is_some_and(|it| it.label == UiText::WorkFetching)
    });
    let started = [".git/started", ".git/server/started"].map(|name| project.path(name));
    project.wait_until("сервер отвечает", |_| {
        started.iter().any(|mark| mark.exists())
    });
    let asked_at = Instant::now();
    project.window_loop.exec.send(VcsMsg::StopWrite);
    project.wait_until("загрузка остановлена", |exec| {
        git_work(exec).is_none()
    });
    assert!(asked_at.elapsed() < Duration::from_secs(10), "git завершён");
    let notice = project.window_loop.exec.read::<BarNotice>(&()).unwrap();
    let text = notice.as_ref().map(|notice| notice.text.to_string());
    assert_eq!(text.as_deref(), Some(t(UiText::OperationStopped)));
    assert_eq!(head_subject(&project), "начало");
    assert_eq!(project.on_disk("b.txt"), "прежняя б\n");
}
