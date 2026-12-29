//! Замеры шрифта кода в окне 4K: набор и прокрутка другим шрифтом с лигатурами, смена шрифта и
//! лигатур, раскрытие списка шрифтов.

use std::{path::Path, sync::Arc, time::Duration};

use pepe_core::{Command, TextPosition};
use pepe_lib::config::settings::{self, Settings};
use pepe_ui::{
    draw::{BUILT_IN_CODE_FONT, FontDatabase},
    keys::KeyAction,
    measure::{self, BUDGET, CODE_FONT, Measure, Percentile},
};

use super::{MeasuredWindow, NO_SERVER};
use crate::config::msg::ConfigMsg;

const SIZE: (usize, usize) = (3840, 2160);
const SCALE: f64 = 2.0;
const LINE_COUNT: usize = 21_000;
/// Нажатий в замере, смен шрифта и новых окон.
const KEYS: usize = 120;
const PAGES: usize = 20;
const SWITCHES: usize = 60;
const WINDOWS: usize = 10;
/// Пауза перед нажатием: набор не идёт по прогретым кэшам процессора.
const PAUSE: Duration = Duration::from_millis(10);
/// Сколько нажатий "вниз" от первой строки раздела "Вид" до шрифта кода.
const STEPS_TO_FONT: usize = 5;

/// Второй шрифт замеров, с лигатурами и высокой строкой.
const FONT: &[u8] = include_bytes!("../../../ui/assets/test-fonts/TestTallMono.ttf");
const FAMILY: &str = "Test Tall Mono";

fn set_font(window: &mut MeasuredWindow, family: &str, ligatures: bool) {
    let (settings, _) = settings::parse(NO_SERVER);
    let settings = Settings {
        code_font: family.into(),
        ligatures,
        ..settings
    };
    (window.headless.exec).send(ConfigMsg::Settings(Box::new(settings)));
}

pub(super) fn rows() -> Vec<Measure> {
    let text = measure::rust_source(LINE_COUNT);
    let (root, state) = measure::create_project("code-font", &[("a.rs", &text)]);
    let path = root.join("a.rs");
    let mut window = MeasuredWindow::with_scale(&root, &state, SIZE, SCALE);
    let mut fonts = FontDatabase::new();
    fonts.load_system_fonts();
    fonts.load_font_source(pepe_ui::draw::FontSource::Binary(Arc::new(FONT)));
    window.headless.exec.system_fonts(&fonts);
    set_font(&mut window, BUILT_IN_CODE_FONT, false);
    window.open(&path);
    if !window.run_until(|window| window.is_shown(&path)) {
        super::report_incomplete(format_args!("шрифт кода: файл не показан"));
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut push = |name: String, times, limit| {
        out.push(Measure::of(name, times, limit, Percentile::P99));
    };
    for family in [BUILT_IN_CODE_FONT, FAMILY] {
        set_font(&mut window, family, true);
        window.edit(&path, caret_at(LINE_COUNT / 2));
        window.key("Right");
        window.run_until_idle();
        // Оба буфера окна уже нарисованы целиком.
        window.frame();
        window.frame();
        for (case, count, step) in steps() {
            let times = (0..count).map(|_| timed_step(&mut window, step)).collect();
            push(format!("{family}, лигатуры: {case}"), times, BUDGET);
        }
    }
    let mut switch_times = [Vec::new(), Vec::new()];
    for _ in 0..SWITCHES {
        for (family, ligatures, times) in [
            (BUILT_IN_CODE_FONT, false, 0),
            (BUILT_IN_CODE_FONT, true, 1),
            (FAMILY, true, 0),
        ] {
            std::thread::sleep(PAUSE);
            let time = window.timed(|window| set_font(window, family, ligatures));
            switch_times[times].push(time);
            window.run_until_idle();
        }
    }
    let [font_times, ligature_times] = switch_times;
    push("смена шрифта кода".into(), font_times, CODE_FONT);
    push("смена лигатур".into(), ligature_times, CODE_FONT);
    push(
        "смена шрифта кода: первый кадр нового".into(),
        first_frame_times(&root, &state, &path, &fonts),
        CODE_FONT,
    );
    push(
        "список шрифтов: первый показ".into(),
        list_times(&root, &state, &fonts),
        BUDGET,
    );

    out
}

fn caret_at(line: usize) -> Command {
    Command::SetCaret {
        caret_position: TextPosition { line, column: 0 },
        select: false,
    }
}

type Step = fn(&mut MeasuredWindow);

fn steps() -> [(&'static str, usize, Step); 3] {
    [
        ("буква", KEYS, |window| window.type_text("=")),
        ("стирание", KEYS, |window| window.key("Backspace")),
        ("страница", PAGES, |window| window.key("PageDown")),
    ]
}

fn timed_step(window: &mut MeasuredWindow, step: Step) -> f64 {
    std::thread::sleep(PAUSE);
    let time = window.timed(step);
    window.run_until_idle();

    time
}

/// Кадры, в которых шрифт меняется в новом окне: его глифы ещё не рисовали.
fn first_frame_times(root: &Path, state: &Path, path: &Path, fonts: &FontDatabase) -> Vec<f64> {
    let times = (0..WINDOWS).map(|_| {
        let mut window = MeasuredWindow::with_scale(root, state, SIZE, SCALE);
        window.headless.exec.system_fonts(fonts);
        set_font(&mut window, BUILT_IN_CODE_FONT, false);
        window.open(path);
        window.run_until_idle();
        window.frame();
        window.frame();

        window.timed(|window| set_font(window, FAMILY, true))
    });

    times.collect()
}

/// Кадры, в которых список раскрывается в новом окне: шрифты его строк ещё не прочитаны.
fn list_times(root: &Path, state: &Path, fonts: &FontDatabase) -> Vec<f64> {
    let times = (0..WINDOWS).flat_map(|_| {
        let mut window = MeasuredWindow::with_scale(root, state, SIZE, SCALE);
        window.headless.exec.system_fonts(fonts);
        window.act(KeyAction::SettingsOpen);
        (0..STEPS_TO_FONT).for_each(|_| window.key("Down"));
        window.run_until_idle();
        window.frame();
        window.frame();

        let opened = window.timed(|window| window.key("Enter"));

        [opened].into_iter().chain(window.answer_frames())
    });

    times.collect()
}
