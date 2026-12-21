//! Инструмент замеров времени (`pepe --measure`, feature `measure`, вне набора тестов):
//! настоящие исполнитель, компоненты, край и потоки полос, окно без дисплея - кадр в память.
//! Те же замеры и пороги, что у `pepe --measure`, и запуск, прокрутка колесом и набор - тем же
//! сценарием, что у окна без дисплея рабочего редактора. Таблица "замер - p50/p99 - порог -
//! итог"; код выхода 1 при превышении порога. `PEPE_MEASURE=frames,live` - только эти группы.

mod frames;
mod live;
mod work;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

use pepe_core::Command;
use pepe_lib::keymap::{Bindings, pressed::press};
use pepe_ui::{
    keys::Act,
    measure::{self, time},
};

use crate::{
    config::msg::ConfigMsg,
    exec::view::{Point, WindowView},
    panes::view::ShownFiles,
    system::{HeadlessWindow, System},
    texts::{
        msg::{How, TextsMsg},
        view::{Text, Viewport},
    },
};

/// Дольше этого тишины и первого кадра не ждут.
const PATIENCE: Duration = Duration::from_secs(60);
/// Тишина окна без дисплея рабочего редактора: столько без итогов работ и пришедшего само.
const QUIET: Duration = Duration::from_millis(30);

pub fn run() -> ExitCode {
    measure::run(&[
        ("frames", frames::frames),
        ("floats", frames::floats),
        ("wrap", frames::wrap),
        ("completion", work::completion),
        ("ranking", work::ranking),
        ("grammars", work::grammars),
        ("live", live::rows),
    ])
}

/// Окно без дисплея с кадром в память.
struct Rig {
    bench: HeadlessWindow,
    size: (usize, usize),
    pixels: Vec<u32>,
}

impl Rig {
    /// Проект `root`, каталог состояния `state`, окно `size`.
    fn new(root: &Path, state: &Path, size: (usize, usize)) -> Self {
        let view = WindowView {
            width: size.0 as f64,
            height: size.1 as f64,
            scale: 1.0,
            maximized: false,
            focused: true,
        };
        let mut bench = HeadlessWindow::new(root.to_owned(), state.to_owned(), view);
        bench.exec.send(ConfigMsg::Settings(Box::default()));
        let home = bench.system.home();
        bench.exec.send(ConfigMsg::File {
            file: None,
            home,
            shown: String::new(),
        });

        Rig {
            bench,
            size,
            pixels: vec![0; size.0 * size.1],
        }
    }

    /// Открыть и показать файл `path`.
    fn open(&mut self, path: &Path) {
        let how = How {
            show: true,
            ..How::default()
        };
        let path = path.to_owned();
        self.bench.exec.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
    }

    /// Файл `path` открыт и показан в активной панели.
    fn shown(&self, path: &Path) -> bool {
        let shown = self
            .bench
            .exec
            .read::<ShownFiles>(&())
            .and_then(|shown| shown.active());

        shown.is_some_and(|shown| shown == path)
            && self.bench.exec.read::<Text>(&path.to_owned()).is_some()
    }

    /// Работы - полосам, итоги, пришедшее само и наступившие сроки - исполнителю, пока `done`
    /// ложно; `false` - не дождались.
    fn until(&mut self, done: impl Fn(&Self) -> bool) -> bool {
        let started = Instant::now();
        loop {
            self.bench.start_works();
            if done(self) {
                return true;
            }
            if self.bench.deliver_finished() || self.bench.exec.receive_background() {
                continue;
            }
            let due = self.bench.exec.sleep_until();
            if due.is_some_and(|at| at <= self.bench.system.now()) {
                self.bench.exec.wake();
                continue;
            }
            let Some(left) = PATIENCE.checked_sub(started.elapsed()) else {
                return false;
            };
            if self.bench.pending() == 0 {
                return done(self);
            }
            if !self.bench.wait(left) {
                return false;
            }
        }
    }

    /// Работы - полосам, готовые итоги и пришедшее само - исполнителю, не дожидаясь.
    fn pump(&mut self) {
        self.bench.start_works();
        while self.bench.deliver_finished() {}
        while self.bench.exec.receive_background() {}
    }

    /// Итоги работ и пришедшее само - исполнителю, пока они идут чаще `QUIET`, затем наступившие
    /// сроки: как ждёт окно без дисплея рабочего редактора. Работы полос не дожидаются.
    fn quiet(&mut self) {
        let mut last = Instant::now();
        while last.elapsed() < QUIET {
            self.bench.start_works();
            if self.bench.deliver_finished() || self.bench.exec.receive_background() {
                last = Instant::now();
                continue;
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        let due = self.bench.exec.sleep_until();
        if due.is_some_and(|at| at <= self.bench.system.now()) {
            self.bench.exec.wake();
        }
        self.bench.start_works();
    }

    /// Работы полос кончились, наступивших сроков нет.
    fn settle(&mut self) {
        if !self.until(|_| false) && self.bench.pending() > 0 {
            println!("работы полос не кончились за {PATIENCE:?}");
        }
    }

    /// Кадр - в точки, как у окна.
    fn frame(&mut self) {
        self.bench.exec.raster(&mut self.pixels, self.size);
    }

    /// Нажатие по записи клавиши: `"PageDown"`.
    fn key(&mut self, stroke: &str) {
        self.bench.exec.key(&press::pressed(stroke));
    }

    /// Первое сочетание действия `act` по умолчанию.
    fn act(&mut self, act: Act) {
        let strokes = Bindings::default().strokes(act);
        self.bench.exec.key(&press::of(strokes[0]));
    }

    /// Набор строки одним нажатием.
    fn typed(&mut self, text: &str) {
        self.bench.exec.key(&press::text(text));
    }

    /// Команда тексту `path` по его нынешней ревизии, область за курсором не идёт.
    fn edit(&mut self, path: &PathBuf, command: Command) {
        let Some(text) = self.bench.exec.read::<Text>(path) else {
            return;
        };
        let revision = text.revision();
        self.bench.exec.send(TextsMsg::Edit {
            path: path.clone(),
            revision,
            command,
            reveal: false,
        });
    }

    fn top(&self, path: &PathBuf) -> f64 {
        self.bench
            .exec
            .read::<Viewport>(path)
            .map_or(0.0, |view| view.top)
    }

    fn left(&self, path: &PathBuf) -> f64 {
        self.bench
            .exec
            .read::<Viewport>(path)
            .map_or(0.0, |view| view.left)
    }

    /// Шаг `step` и кадр: время.
    fn timed(&mut self, step: impl FnOnce(&mut Self)) -> f64 {
        time(|| {
            step(self);
            self.frame();
        })
    }

    /// Указатель - в точку окна.
    fn point(&mut self, (x, y): (f64, f64)) {
        self.bench.exec.move_pointer(Point { x, y });
    }
}
