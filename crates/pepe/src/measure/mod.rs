//! Замеры времени (`pepe --measure`, feature `measure`, в набор тестов не входят). Исполнитель,
//! компоненты, система и потоки работ настоящие, а окно без дисплея рисует кадр в память. Печатает
//! таблицу "замер - p50/p99 - порог - итог"; код выхода 1, если порог превышен или часть
//! замеров пропущена. С `PEPE_MEASURE=frames,live` идут только эти группы, с `PEPE_REDRAW_CHECK=1`
//! каждый кадр по частям сверяется с целым; время при этом не показательно.

mod code_font;
mod diff;
mod drag;
mod frames;
mod highlighting;
mod live;
mod redraw;
mod request;
mod right_to_left;
mod server_answers;
mod typing;
mod work;

use std::{
    fmt,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use pepe_core::Command;
use pepe_lib::{
    config::settings::Settings,
    keymap::{Bindings, key_press::press},
    lang::languages::GrammarRules,
    lsp::registry::Install,
};
use pepe_ui::{
    keys::KeyAction,
    measure::{self, time},
};

use crate::{
    config::msg::ConfigMsg,
    exec::{
        screen::Screen,
        view::{Point, WindowView},
    },
    panes::view::ShownFiles,
    system::{HeadlessWindow, System},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Text, Viewport},
    },
};

/// Сколько самое большее ждать первого кадра и конца работ.
const MAX_WAIT: Duration = Duration::from_secs(60);
/// Если за это время не пришло ни итога работы, ни другого сообщения, считается, что всё затихло.
const QUIET_PERIOD: Duration = Duration::from_millis(30);
/// Настройка с командой, которой нет: сервер Rust не запускается, даже если установлен.
const NO_SERVER: &str = "server.rust = pepe-measure-no-server\n";

/// Пропущена ли или оборвана часть замеров.
static IS_INCOMPLETE: AtomicBool = AtomicBool::new(false);

/// Печатает, почему часть замеров пропущена или оборвана. Прогон с такой частью - провал, даже если
/// остальное уложилось в пороги.
fn report_incomplete(reason: fmt::Arguments) {
    println!("{reason}");
    IS_INCOMPLETE.store(true, Ordering::Relaxed);
}

pub fn run() -> ExitCode {
    let exit_code = measure::run(&[
        ("frames", frames::frames),
        ("floats", frames::dialog_frames),
        ("diff", diff::rows),
        ("request", request::rows),
        ("drag", drag::rows),
        ("redraw", redraw::rows),
        ("wrap", frames::wrap),
        ("completion", work::completion),
        ("ranking", work::ranking),
        ("grammars", work::grammars),
        ("live", live::rows),
        ("highlighting", highlighting::rows),
        ("typing", typing::rows),
        ("server_answers", server_answers::rows),
        ("right_to_left", right_to_left::rows),
        ("code_font", code_font::rows),
    ]);
    if IS_INCOMPLETE.load(Ordering::Relaxed) {
        println!("часть замеров пропущена или оборвана");
        return ExitCode::FAILURE;
    }

    exit_code
}

/// Проверяет, что грамматика `rules` загружается: без неё замер подсветки мерил бы пустую работу.
fn assert_grammar(rules: &GrammarRules) {
    if let Err(error) = pepe_lib::lang::grammars::load(rules) {
        panic!("грамматика {}: {error}", rules.name);
    }
}

/// Окно без дисплея с кадром в память.
struct MeasuredWindow {
    headless: HeadlessWindow,
    size: (usize, usize),
    screen: Screen,
}

impl MeasuredWindow {
    /// `state` - каталог состояния.
    fn new(root: &Path, state: &Path, size: (usize, usize)) -> Self {
        Self::with_scale(root, state, size, 1.0)
    }

    fn with_scale(root: &Path, state: &Path, size: (usize, usize), scale: f64) -> Self {
        let view = WindowView {
            width: size.0 as f64,
            height: size.1 as f64,
            scale,
            maximized: false,
            focused: true,
        };
        let mut headless = HeadlessWindow::new(root.to_owned(), state.to_owned(), view);
        let mut settings = Box::<Settings>::default();
        // Система настоящая: недостающие серверы она бы скачала и поставила.
        for server in &mut settings.servers {
            server.install = Some(Install::Nothing);
        }
        headless.exec.send(ConfigMsg::Settings(settings));
        let home = headless.system.home();
        headless.exec.send(ConfigMsg::SettingsPath {
            file: None,
            home,
            display_path: String::new(),
        });

        MeasuredWindow {
            headless,
            size,
            screen: match std::env::var_os("PEPE_REDRAW_CHECK") {
                Some(_) => Screen::checked(),
                None => Screen::default(),
            },
        }
    }

    fn open(&mut self, path: &Path) {
        let params = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        let path = path.to_owned();
        self.headless.exec.send(TextsMsg::Open {
            path,
            at: None,
            params,
        });
    }

    /// Показан ли файл `path` в активной панели.
    fn is_shown(&self, path: &Path) -> bool {
        let active_file = self
            .headless
            .exec
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active());

        active_file.is_some_and(|active_file| active_file == path)
            && self.headless.exec.read::<Text>(&path.to_owned()).is_some()
    }

    /// Запускает работы и передаёт исполнителю всё пришедшее и наступившие сроки, пока не станет
    /// `is_done`; `false` - не дождался.
    fn run_until(&mut self, is_done: impl Fn(&Self) -> bool) -> bool {
        let start = Instant::now();
        loop {
            self.headless.start_works();
            if is_done(self) {
                return true;
            }
            if self.headless.deliver_finished() || self.headless.exec.receive_background() {
                continue;
            }
            let deadline = self.headless.exec.sleep_until();
            if deadline.is_some_and(|at| at <= self.headless.system.now()) {
                self.headless.exec.wake();
                continue;
            }
            let Some(remaining_time) = MAX_WAIT.checked_sub(start.elapsed()) else {
                return false;
            };
            if self.headless.pending_count() == 0 {
                return is_done(self);
            }
            if !self.headless.wait(remaining_time) {
                return false;
            }
        }
    }

    /// Запускает работы и передаёт исполнителю всё, что уже пришло, ничего не дожидаясь.
    fn process_ready(&mut self) {
        self.headless.start_works();
        while self.headless.deliver_finished() {}
        while self.headless.exec.receive_background() {}
    }

    /// Передаёт исполнителю всё пришедшее, пока `QUIET_PERIOD` не пройдёт без сообщений, а потом
    /// наступившие сроки. Конца долгих работ не ждёт.
    fn wait_for_quiet(&mut self) {
        let mut last_activity = Instant::now();
        while last_activity.elapsed() < QUIET_PERIOD {
            self.headless.start_works();
            if self.headless.deliver_finished() || self.headless.exec.receive_background() {
                last_activity = Instant::now();
                continue;
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        let deadline = self.headless.exec.sleep_until();
        if deadline.is_some_and(|at| at <= self.headless.system.now()) {
            self.headless.exec.wake();
        }
        self.headless.start_works();
    }

    /// Ждёт, пока кончатся все работы и не останется наступивших сроков.
    fn run_until_idle(&mut self) {
        if !self.run_until(|_| false) && self.headless.pending_count() > 0 {
            report_incomplete(format_args!("работы полос не кончились за {MAX_WAIT:?}"));
        }
    }

    /// Спит до ближайшего срока исполнителя и будит его.
    fn wait_for_deadline(&mut self) {
        let sleep_time = self.headless.exec.sleep_until().map_or(MAX_WAIT, |at| {
            at.saturating_duration_since(self.headless.system.now())
        });
        std::thread::sleep(sleep_time.min(MAX_WAIT));
        self.headless.exec.wake();
    }

    /// Показывает кадр на экране в памяти, как окно - на своём.
    fn frame(&mut self) {
        self.screen.show(&mut self.headless.exec, self.size);
    }

    /// Нажимает сочетание, записанное как `"PageDown"`.
    fn key(&mut self, shortcut: &str) {
        self.headless.exec.key(&press::pressed(shortcut));
    }

    /// Нажимает первое сочетание действия по умолчанию.
    fn act(&mut self, action: KeyAction) {
        let shortcuts = Bindings::default().shortcuts(action);
        self.headless.exec.key(&press::of(shortcuts[0]));
    }

    /// Набирает строку одним нажатием.
    fn type_text(&mut self, text: &str) {
        self.headless.exec.key(&press::text(text));
    }

    /// Отдаёт команду тексту `path`; текст за курсором не прокручивается.
    fn edit(&mut self, path: &PathBuf, command: Command) {
        let Some(text) = self.headless.exec.read::<Text>(path) else {
            return;
        };
        let revision = text.revision();
        self.headless.exec.send(TextsMsg::Edit {
            path: path.clone(),
            revision,
            command,
            reveal: false,
        });
    }

    fn top(&self, path: &PathBuf) -> f64 {
        self.headless
            .exec
            .read::<Viewport>(path)
            .map_or(0.0, |view| view.top)
    }

    fn left(&self, path: &PathBuf) -> f64 {
        self.headless
            .exec
            .read::<Viewport>(path)
            .map_or(0.0, |view| view.left)
    }

    /// Исполняет `step`, рисует кадр и возвращает, сколько это заняло.
    fn timed(&mut self, step: impl FnOnce(&mut Self)) -> f64 {
        time(|| {
            step(self);
            self.frame();
        })
    }

    fn point(&mut self, (x, y): (f64, f64)) {
        self.headless.exec.move_pointer(Point { x, y });
    }
}
