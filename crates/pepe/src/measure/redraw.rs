//! Замеры обычных событий в окне с проектом и вкладками: время от события до готового кадра на
//! экране в памяти. Часы переводятся вперёд, поэтому мигание и плавная прокрутка идут без ожидания.

use std::{path::PathBuf, time::Duration};

use pepe_lib::editor::split_tree::PaneId;
use pepe_ui::{
    draw::{DrawList, parts::settings_area},
    keys::KeyAction,
    measure::{self, Measure, Percentile, time},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::MeasuredWindow;
use crate::{
    exec::{
        input::Button,
        view::{Point, WindowView},
    },
    panes::view::tab_bar_area,
};

/// Событий в замере.
const EVENTS: usize = 200;
/// Промежуток между кадрами плавной прокрутки.
const FRAME_INTERVAL: Duration = Duration::from_millis(8);
/// Смена фазы курсора и значка работы.
const BLINK_INTERVAL: Duration = Duration::from_millis(530);
const SPINNER_INTERVAL: Duration = Duration::from_millis(120);
/// Строка, которую ищут по проекту: она есть только в неоткрытых файлах.
const NEEDLE: &str = "needle";

/// Окна замера: название, размер, масштаб.
const WINDOWS: [(&str, (usize, usize), f64); 2] =
    [("1080p", (1920, 1080), 1.0), ("4K", (3840, 2160), 2.0)];

/// Что происходит в замере и пороги в окнах `WINDOWS`, мс: p99 с запасом 10%.
struct Scene {
    name: &'static str,
    limits: [f64; 2],
    run: fn(&mut Stage),
}

const SCENES: [Scene; 10] = [
    Scene {
        name: "набор буквы",
        limits: [4.56, 2.92],
        run: typing,
    },
    Scene {
        name: "мигание курсора",
        limits: [1.09, 0.6],
        run: blinking,
    },
    Scene {
        name: "стрелка вниз и вверх",
        limits: [1.41, 2.11],
        run: arrows,
    },
    Scene {
        name: "колесо, плавная прокрутка",
        limits: [3.39, 10.98],
        run: wheel,
    },
    Scene {
        name: "наведение на вкладку",
        limits: [1.82, 0.71],
        run: hovered_tabs,
    },
    Scene {
        name: "наведение на кнопку окна",
        limits: [0.5, 0.6],
        run: hovered_window_buttons,
    },
    Scene {
        name: "значок работы",
        limits: [0.71, 0.56],
        run: spinner,
    },
    Scene {
        name: "поиск в файле, буква",
        limits: [4.32, 8.14],
        run: search_in_file,
    },
    Scene {
        name: "поиск по проекту, стрелка",
        limits: [6.63, 9.84],
        run: search_in_project,
    },
    Scene {
        name: "перетаскивание настроек",
        limits: [7.44, 15.34],
        run: settings_drag,
    },
];

pub(super) fn rows() -> Vec<Measure> {
    let mut out = Vec::new();
    for (index, (window_name, size, scale)) in WINDOWS.into_iter().enumerate() {
        let Some(mut stage) = Stage::new(size, scale) else {
            println!("кадр {window_name}: файл не показан");
            continue;
        };
        for scene in &SCENES {
            stage.fade_scrollbar();
            (scene.run)(&mut stage);
            let times = std::mem::take(&mut stage.times);
            if times.is_empty() {
                println!("кадр {window_name}, {}: событий нет", scene.name);
                continue;
            }
            let name = format!("кадр {window_name}, {}", scene.name);
            let limit = scene.limits[index];
            out.push(Measure::of(name, times, limit, Percentile::P99));
        }
    }

    out
}

/// Окно с проектом, вкладками и текстом, в середине которого стоит курсор.
struct Stage {
    window: MeasuredWindow,
    view: WindowView,
    times: Vec<f64>,
}

impl Stage {
    fn new(size: (usize, usize), scale: f64) -> Option<Self> {
        let modules: Vec<String> = (0..60)
            .map(|index| format!("module_{index:02}.rs"))
            .collect();
        let module_lines = measure::RUST.lines().enumerate().map(|(index, line)| {
            let mark = if index % 40 == 39 { NEEDLE } else { "" };

            format!("{line} // {mark}\n")
        });
        let (module_text, long_text) = (module_lines.collect::<String>(), measure::RUST.repeat(3));
        let mut files: Vec<(&str, &str)> = modules
            .iter()
            .map(|name| (name.as_str(), module_text.as_str()))
            .collect();
        files.push(("long.rs", &long_text));
        let (root, state) = measure::create_project(&format!("redraw-{}", size.0), &files);
        let mut window = MeasuredWindow::with_scale(&root, &state, size, scale);
        let open_files = modules[..6].iter().map(String::as_str).chain(["long.rs"]);
        for path in open_files
            .map(|name| root.join(name))
            .collect::<Vec<PathBuf>>()
        {
            window.open(&path);
            if !window.run_until(|window| window.is_shown(&path)) {
                return None;
            }
        }
        window.run_until_idle();
        for _ in 0..3 {
            window.key("PageDown");
        }
        let mut stage = Stage {
            window,
            view: WindowView {
                width: size.0 as f64,
                height: size.1 as f64,
                scale,
                maximized: false,
                focused: true,
            },
            times: Vec::new(),
        };
        stage.settle();
        let middle = stage.point_at(0.4, 0.5);
        stage.window.headless.exec.press(middle, Button::Left);
        stage.window.headless.exec.release(middle, Button::Left);
        // Файл правлен: у вкладки есть отметка, и следующая правка её не меняет.
        stage.window.type_text(" ");
        stage.settle();

        Some(stage)
    }

    /// Точка в долях ширины и высоты окна.
    fn point_at(&self, x: f64, y: f64) -> Point {
        Point {
            x: self.view.width * x,
            y: self.view.height * y,
        }
    }

    fn advance(&mut self, duration: Duration) {
        self.window.headless.system.advance_clock(duration);
    }

    fn wake_after(&mut self, duration: Duration) {
        self.advance(duration);
        self.window.headless.exec.wake();
    }

    /// Исполняет `event`, показывает кадр и добавляет время того и другого в замер.
    fn event(&mut self, event: impl FnOnce(&mut MeasuredWindow)) {
        self.times.push(time(|| {
            event(&mut self.window);
            self.window.frame();
        }));
    }

    /// Ждёт конца работ и анимаций и показывает кадр, который в замер не идёт.
    fn settle(&mut self) {
        self.window.run_until_idle();
        while self.window.headless.exec.is_animating() {
            self.wake_after(FRAME_INTERVAL);
            self.window.run_until_idle();
        }
        self.window.frame();
    }

    /// Ждёт, пока погаснет полоса прокрутки. Взятые работы остаются незаконченными.
    fn fade_scrollbar(&mut self) {
        for _ in 0..20 {
            self.wake_after(Duration::from_millis(200));
        }
        self.window.frame();
    }

    fn key(&mut self, shortcut: &str) {
        self.window.key(shortcut);
        self.settle();
    }

    fn act(&mut self, action: KeyAction) {
        self.window.act(action);
        self.settle();
    }

    fn move_pointer(&mut self, at: Point) {
        self.window.point((at.x, at.y));
        self.settle();
    }

    /// Водит указателем от точки к точке и обратно.
    fn hover_between(&mut self, points: [Point; 2]) {
        self.move_pointer(points[1]);
        for step in 0..EVENTS {
            let Point { x, y } = points[step % 2];
            self.event(|window| window.point((x, y)));
        }
    }

    /// Середина вкладки файла `name`.
    fn tab(&self, name: &str) -> Option<Point> {
        let tab_bar = tab_bar_area(PaneId::default());
        let lists = self.window.headless.exec.drawn(&tab_bar);
        let labels = lists.flat_map(DrawList::texts);
        let label = labels.into_iter().find(|label| label.text == name)?;

        Some(Point {
            x: f64::from(label.left + label.width / 2.0),
            y: f64::from(label.top) + 8.0,
        })
    }
}

fn typing(stage: &mut Stage) {
    for _ in 0..EVENTS {
        stage.event(|window| window.type_text("x"));
        stage.settle();
        stage.key("Backspace");
    }
}

fn blinking(stage: &mut Stage) {
    for _ in 0..EVENTS {
        stage.advance(BLINK_INTERVAL);
        stage.event(|window| window.headless.exec.wake());
    }
}

fn arrows(stage: &mut Stage) {
    for step in 0..EVENTS {
        let shortcut = if step / 10 % 2 == 0 { "Down" } else { "Up" };
        stage.event(|window| window.key(shortcut));
        stage.settle();
    }
}

fn wheel(stage: &mut Stage) {
    let over_text = stage.point_at(0.6, 0.5);
    stage.move_pointer(over_text);
    while stage.times.len() < EVENTS {
        stage.event(|window| {
            let delta = MouseScrollDelta::LineDelta(0.0, -3.0);
            (window.headless.exec).wheel(over_text, delta, TouchPhase::Moved);
        });
        while stage.window.headless.exec.is_animating() {
            stage.advance(FRAME_INTERVAL);
            stage.event(|window| window.headless.exec.wake());
            stage.window.process_ready();
        }
        stage.settle();
    }
}

fn hovered_tabs(stage: &mut Stage) {
    let tabs = (stage.tab("module_01.rs")).zip(stage.tab("module_02.rs"));
    if let Some((first, second)) = tabs {
        stage.hover_between([first, second]);
    }
}

fn hovered_window_buttons(stage: &mut Stage) {
    let button = |from_right: f64| Point {
        x: stage.view.width - from_right * stage.view.scale,
        y: 18.0 * stage.view.scale,
    };
    stage.hover_between([button(24.0), button(60.0)]);
}

/// Окно без фокуса, поэтому курсор не мигает и движется только значок записи, которую никто не
/// исполняет.
fn spinner(stage: &mut Stage) {
    stage.window.type_text("x");
    stage.settle();
    stage.window.act(KeyAction::FileSave);
    let unfocused = WindowView {
        focused: false,
        ..stage.view
    };
    stage.window.headless.exec.window(unfocused);
    stage.fade_scrollbar();
    for _ in 0..EVENTS {
        stage.advance(SPINNER_INTERVAL);
        stage.event(|window| window.headless.exec.wake());
    }
    stage.window.headless.exec.window(stage.view);
    stage.settle();
    stage.key("Backspace");
}

fn search_in_file(stage: &mut Stage) {
    stage.act(KeyAction::FindInFile);
    for step in 0..EVENTS {
        stage.event(|window| match step % 4 {
            0 => window.type_text("f"),
            1 => window.type_text("n"),
            _ => window.key("Backspace"),
        });
        stage.settle();
    }
    stage.key("Esc");
}

fn search_in_project(stage: &mut Stage) {
    stage.act(KeyAction::FindProject);
    stage.act(KeyAction::EditSelectAll);
    stage.window.type_text(NEEDLE);
    stage.settle();
    stage.wake_after(Duration::from_secs(1));
    stage.settle();
    for step in 0..EVENTS {
        let shortcut = if step / 5 % 2 == 0 { "Down" } else { "Up" };
        stage.event(|window| window.key(shortcut));
        stage.settle();
    }
    stage.key("Esc");
}

/// Экран настроек тянут за шапку по дуге.
fn settings_drag(stage: &mut Stage) {
    stage.act(KeyAction::SettingsOpen);
    let WindowView {
        width,
        height,
        scale,
        ..
    } = stage.view;
    let area = settings_area((width as usize, height as usize), scale as f32);
    let grab_point = Point {
        x: area.left as f64 + 100.0 * scale,
        y: area.top as f64 + 10.0 * scale,
    };
    stage.move_pointer(grab_point);
    stage.window.headless.exec.press(grab_point, Button::Left);
    stage.settle();
    for step in 0..EVENTS {
        let angle = step as f64 / 15.0;
        let (dx, dy) = (200.0 * angle.sin(), 40.0 * (1.0 - angle.cos()));
        let to = (grab_point.x + dx * scale, grab_point.y + dy * scale);
        stage.event(|window| window.point(to));
    }
    stage.window.headless.exec.release(grab_point, Button::Left);
    stage.settle();
    stage.key("Esc");
}
