//! Цикл без окна на настоящем крае: временные каталоги, потоки, часы.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

use pepe_lib::{
    infra::util::TempDir,
    keymap::pressed::{Pressed, press},
    platform::set_mode,
    session::rescue_files,
};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::ModifiersState,
};

use super::{
    Edge, Language, Wake, World,
    cycle::{Asks, Cycle},
};
use crate::{
    disk::view::Writing,
    exec::{
        Exec,
        input::Cursor,
        view::{Standing, Window, WindowView},
    },
    hints::view::Hover,
    panes::view::text_area,
    servers::view::Problems,
    texts::{
        msg::{How, TextsMsg},
        view::{Caret, Text, Viewport},
    },
};

/// Дольше этого ждать нечего.
const LIMIT: Duration = Duration::from_secs(20);

struct Rig {
    home: TempDir,
    cycle: Cycle,
    woken: Receiver<()>,
    /// Показывает ли композитор кадры.
    visible: bool,
}

/// Серверов языка нет.
fn none(_: Language) -> Result<Vec<OsString>, String> {
    Err("нет".into())
}

fn wake() -> (Wake, Receiver<()>) {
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

/// Проект `name/p` с открытым файлом `file`; край - `edge`.
fn opened(
    name: &str,
    (file, text): (&str, &str),
    edge: impl FnOnce(PathBuf, Wake) -> Arc<dyn World>,
) -> Rig {
    let home = TempDir::new(name);
    let root = home.join("p");
    fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
    fs::write(root.join(file), text).unwrap();
    let (wake, woken) = wake();
    let world = edge(home.join("state"), wake.clone());
    let mut rig = Rig {
        cycle: Cycle::new(world, root, view(), wake),
        woken,
        visible: true,
        home,
    };
    let (path, how) = (
        rig.path(file),
        How {
            show: true,
            ..How::default()
        },
    );
    rig.cycle.exec.send(TextsMsg::Open {
        path: path.clone(),
        at: None,
        how,
    });
    rig.until("файл открыт", |exec| {
        exec.see::<Text>(&path).is_some()
    });

    rig
}

fn plain(name: &str, file: (&str, &str)) -> Rig {
    opened(name, file, |state, wake| {
        Arc::new(Edge::with(Some(state), wake, none))
    })
}

impl Rig {
    fn path(&self, name: &str) -> PathBuf {
        self.home.join("p").join(name)
    }

    /// Один оборот цикла окна; спит не дольше `limit`.
    fn turn(&mut self, limit: Duration) -> Asks {
        let asks = self.cycle.rest();
        if asks.redraw && self.visible {
            self.cycle.frame();
        }
        let until = asks.until.map(|at| at - Instant::now());
        let sleep = until.map_or(limit, |until| until.min(limit));
        if self.woken.recv_timeout(sleep).is_ok() {
            self.cycle.news();
        }

        asks
    }

    fn until(&mut self, what: &str, done: impl Fn(&Exec) -> bool) {
        let start = Instant::now();
        while !done(&self.cycle.exec) {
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
        while self.turns(Duration::from_millis(300)) != (1, false) {}
    }

    fn until_text(&mut self, name: &str, text: &str) {
        let path = self.path(name);
        self.until(text, |exec| read(exec, &path).as_deref() == Some(text));
    }

    fn until_saved(&mut self, name: &str) {
        let path = self.path(name);
        self.until("файл записан", |exec| {
            let writing = exec.see::<Writing>(&path).is_some();

            !writing && !exec.see::<Text>(&path).unwrap().dirty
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
        *self.cycle.exec.see::<Window>(&()).unwrap()
    }

    /// Указатель - в точку ряда `row` и символа `cell` текста `name`.
    fn point(&mut self, name: &str, row: usize, cell: usize) {
        let area = text_area(self.path(name));
        let exec = &self.cycle.exec;
        let place = crate::exec::place_of(exec, &area).unwrap();
        let look = exec.seen().look();
        let width = f64::from(exec.seen().fonts().cell(look.scale));
        let x = place.x + (cell as f64 + 0.5) * width;
        let y = place.y + (row as f64 + 0.5) * look.line() as f64;
        self.event(moved(x, y));
    }
}

fn read(exec: &Exec, path: &PathBuf) -> Option<String> {
    Some(exec.see::<Text>(path)?.snapshot.text())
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

/// Край и цикл с файлом `sub/a.txt`: о переменах в подкаталоге ядро не говорит.
fn deaf(name: &str) -> (Rig, Arc<Edge>) {
    let mut kept = None;
    let rig = opened(name, ("sub/a.txt", "раз"), |state, wake| {
        let edge = Arc::new(Edge::with(Some(state), wake, none));
        kept = Some(edge.clone());

        edge
    });
    fs::write(rig.path("sub/a.txt"), "чужое, подлиннее").unwrap();

    (rig, kept.unwrap())
}

#[test]
fn lost_events_check_every_text() {
    let (mut rig, edge) = deaf("edge-lost");
    rig.calm();
    let path = rig.path("sub/a.txt");
    assert_eq!(read(&rig.cycle.exec, &path).as_deref(), Some("раз"));
    edge.overflow();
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
    let asked = exec.seen().ids::<Standing>().count();
    let text = exec.see::<Text>(&path).unwrap();
    let (dirty, kept) = (text.dirty, text.snapshot.text());
    set_mode(&root, 0o700).unwrap();
    assert_eq!((asked, dirty, kept.as_str()), (0, true, "!раз"));
    rig.key("Ctrl+S");
    rig.until_saved("a.txt");
    assert_eq!(rig.on_disk("a.txt"), "!раз");
}

#[test]
fn fallen_lane_thread_fails_its_work_only() {
    use crate::scenarios::harness::{Harness, window};

    let h = Harness::new(&[("a.txt", "раз")], false);
    let (wake, woken) = wake();
    let mut rig = Rig {
        cycle: Cycle::new(h.world.clone(), h.path(""), window(800.0, 400.0), wake),
        woken,
        visible: true,
        home: TempDir::new("edge-fallen"),
    };
    let (path, how) = (h.path("a.txt"), How::default());
    rig.cycle.exec.send(TextsMsg::Open {
        path: path.clone(),
        at: None,
        how: How { show: true, ..how },
    });
    rig.until("файл открыт", |exec| {
        exec.see::<Text>(&path).is_some()
    });
    let written = |exec: &Exec| exec.see::<Writing>(&path).is_none();
    // Запись такого знака у подложного края падает.
    rig.type_in("§");
    rig.key("Ctrl+S");
    assert!(!written(&rig.cycle.exec));
    rig.until("отказ", written);
    assert!(rig.cycle.exec.see::<Text>(&path).unwrap().dirty);
    rig.key("Backspace");
    rig.type_in("!");
    rig.key("Ctrl+S");
    rig.until("запись", written);
    assert!(!rig.cycle.exec.see::<Text>(&path).unwrap().dirty);
}

#[test]
fn window_closes_after_the_started_write() {
    let mut rig = plain("edge-exit", ("a.txt", "раз"));
    rig.calm();
    rig.type_in("!");
    rig.key("Ctrl+S");
    rig.event(WindowEvent::CloseRequested);
    assert!(!rig.turn(Duration::ZERO).exit);
    rig.until("выход", Exec::closed);
    assert!(rig.turn(Duration::ZERO).exit);
    assert!(!rig.cycle.exec.crashed());
    rig.cycle.end();
    assert_eq!(rig.on_disk("a.txt"), "!раз");
}

fn rescued(rig: &Rig) -> Vec<String> {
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
    rig.cycle.end();
    assert_eq!(rig.on_disk("a.txt"), "!раз");
    assert_eq!(rescued(&rig), ["!?раз"]);
}

#[test]
fn third_panic_outside_components_closes_the_window() {
    let mut rig = plain("edge-череда", ("a.txt", "раз"));
    rig.type_in("!");
    rig.cycle.exec.stumbled();
    assert_eq!(rescued(&rig), ["!раз"]);
    rig.cycle.exec.stumbled();
    assert!(!rig.turn(Duration::ZERO).exit);
    rig.cycle.exec.stumbled();
    assert!(rig.turn(Duration::ZERO).exit);
    assert!(rig.cycle.exec.crashed());
}

#[test]
fn idle_window_sleeps_and_a_hidden_one_does_not_spin() {
    let mut rig = plain("edge-idle", ("a.txt", &lines()));
    rig.calm();
    assert_eq!(rig.turns(Duration::from_millis(300)), (1, false));
    rig.point("a.txt", 3, 3);
    rig.event(wheel(
        MouseScrollDelta::LineDelta(0.0, -3.0),
        TouchPhase::Moved,
    ));
    // Кадров композитор не даёт: доезд не крутит цикл.
    rig.visible = false;
    let (count, redraw) = rig.turns(Duration::from_millis(200));
    assert!(redraw && count < 20, "{count}");
    rig.visible = true;
    rig.calm();
}

#[test]
fn frame_is_asked_when_the_drawn_is_gone() {
    let mut rig = plain("edge-frame", ("a.txt", "раз"));
    rig.calm();
    rig.key("Ctrl+W");
    let path = rig.path("a.txt");
    assert!(rig.cycle.exec.see::<Text>(&path).is_none());
    assert!(rig.cycle.rest().redraw);
    rig.cycle.frame();
    assert!(!rig.cycle.rest().redraw);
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
    assert_eq!(rig.cycle.rest().cursor, Some(Cursor::Text));
    assert_eq!(rig.cycle.rest().cursor, None, "вид курсора тот же");
    rig.event(pressed(MouseButton::Middle));
    let path = rig.path("a.txt");
    let caret = |rig: &Rig| rig.cycle.exec.see::<Caret>(&path).unwrap().cursor;
    assert_eq!(caret(&rig).line, 0);
    rig.event(pressed(MouseButton::Left));
    assert_eq!((caret(&rig).line, caret(&rig).column), (2, 3));

    let top = |rig: &Rig| rig.cycle.exec.see::<Viewport>(&path).unwrap().top;
    rig.event(wheel(
        MouseScrollDelta::LineDelta(0.0, -1.0),
        TouchPhase::Moved,
    ));
    rig.calm();
    assert_eq!(top(&rig), 3.0);
    let line = rig.cycle.exec.seen().look().line() as f64;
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
    assert_eq!(rig.cycle.rest().cursor, Some(Cursor::Arrow));
}

#[test]
fn keys_act_in_any_layout_and_type_only_plain_text() {
    let mut rig = plain("edge-keys", ("a.txt", ""));
    let path = rig.path("a.txt");
    let text = |rig: &Rig| read(&rig.cycle.exec, &path).unwrap();
    for letter in ["я", " ", "é"] {
        rig.type_in(letter);
    }
    assert_eq!(text(&rig), "я é");
    rig.cycle.key(&press::pressed_ru("Ctrl+Я"));
    assert_ne!(text(&rig), "я é", "отмена");
    let before = text(&rig);

    let held = |mods: ModifiersState| WindowEvent::ModifiersChanged(mods.into());
    rig.event(held(ModifiersState::SUPER));
    let typed = |rig: &Rig, text: &str| {
        let mut pressed: Pressed = press::text(text);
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

/// Сервер языка: замечание к каждому присланному тексту, подсказка - слово "место" и место;
/// "умри" в тексте - конец. Запуски копятся в файле `starts`.
const SERVER: &str = r#"
import json, os, sys
open('starts', 'a').write(str(os.getpid()) + '\n')
def send(message):
    body = json.dumps(dict(message, jsonrpc='2.0')).encode()
    sys.stdout.buffer.write(b'Content-Length: %d\r\n\r\n' % len(body) + body)
    sys.stdout.buffer.flush()
while True:
    length = 0
    while (line := sys.stdin.buffer.readline().strip()):
        length = int(line.split(b':')[1])
    if not length:
        break
    message = json.loads(sys.stdin.buffer.read(length))
    method, params = message.get('method'), message.get('params', {})
    if method == 'initialize':
        send({'id': message['id'], 'result': {'capabilities': {}}})
        send({'id': 1, 'method': 'workspace/configuration', 'params': {'items': [{}]}})
    elif method in ('textDocument/didOpen', 'textDocument/didChange'):
        doc = params['textDocument']
        text = doc['text'] if 'text' in doc else params['contentChanges'][0]['text']
        if 'умри' in text:
            sys.exit(1)
        zero = {'line': 0, 'character': 0}
        for version, said in ((doc['version'] + 1, 'чужая версия'), (doc['version'], text.strip())):
            send({'method': 'textDocument/publishDiagnostics', 'params': {
                'uri': doc['uri'], 'version': version,
                'diagnostics': [{'range': {'start': zero, 'end': zero}, 'message': said}]}})
    elif method == 'textDocument/hover':
        at = params['position']
        said = 'место %d:%d' % (at['line'], at['character'])
        send({'id': message['id'], 'result': {'contents': said}})
    elif 'id' in message and method:
        send({'id': message['id'], 'result': None})
"#;

fn python(_: Language) -> Result<Vec<OsString>, String> {
    Ok(["python3", "-c", SERVER].map(OsString::from).into())
}

fn alive(pid: &str) -> bool {
    Path::new("/proc").join(pid).join("cmdline").exists()
}

#[test]
fn language_server_is_told_asked_and_put_out() {
    let mut kept = None;
    let mut rig = opened("edge-server", ("a.py", "😀 имя"), |state, wake| {
        let edge = Arc::new(Edge::with(Some(state), wake, python));
        kept = Some(edge.clone());

        edge
    });
    let path = rig.path("a.py");
    let says = |exec: &Exec, said: &str| {
        let problems = exec.see::<Problems>(&path);

        problems.is_some_and(|it| it.iter().any(|(_, text)| text == said))
    };
    rig.until("замечание", |exec| says(exec, "😀 имя"));
    rig.type_in("я");
    rig.until("замечание к правке", |exec| {
        says(exec, "я😀 имя")
    });

    // Место вопроса - в единицах UTF-16.
    rig.point("a.py", 0, 5);
    rig.until("подсказка", |exec| {
        let hint = exec.see::<Hover>(&());

        hint.is_some_and(|hint| hint.text.contains("место 0:"))
    });
    let hint = format!("{:?}", rig.cycle.exec.see::<Hover>(&()));
    assert!(
        !hint.contains("место 0:2") && !hint.contains("место 0:3"),
        "{hint}"
    );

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
    let mut rig = opened("edge-dead", ("a.py", "умри"), |state, wake| {
        Arc::new(Edge::with(Some(state), wake, python))
    });
    let start = Instant::now();
    while !rig.path("starts").exists() {
        assert!(start.elapsed() < LIMIT, "не запущен");
        rig.turn(Duration::from_millis(50));
    }
    rig.calm();
    assert_eq!(rig.on_disk("starts").lines().count(), 1);
    assert!(rig.cycle.exec.subs().len() < 2, "подписка мёртвого снята");
}
