//! Замеры обычной работы: запуск до первого кадра с текстом, прокрутка колесом и набор.

use std::time::{Duration, Instant};

use pepe_ui::measure::{self, Measure, Percentile, Sample, time};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::MeasuredWindow;
use super::redraw::FRAME_INTERVAL;
use crate::exec::view::Point;

/// Сколько запусков, нажатий и шагов колеса в замере.
const LAUNCHES: usize = 20;
const KEYS: usize = 300;
const WHEEL_STEPS: usize = 30;
/// Сколько после шага колеса рисуются кадры и с каким промежутком.
const ANIMATION_DURATION: Duration = Duration::from_millis(250);

pub(super) fn rows() -> Vec<Measure> {
    [launch(), scroll(), typing()]
        .into_iter()
        .flatten()
        .collect()
}

/// Открывает файл образца `sample` и ждёт конца работ.
fn open_sample(sample: &Sample) -> Option<MeasuredWindow> {
    let mut window = MeasuredWindow::new(&sample.root, &sample.state, sample.size);
    window.open(&sample.file);
    if !window.run_until(|window| window.is_shown(&sample.file)) {
        super::report_incomplete(format_args!("{}: не показан", sample.file.display()));
        return None;
    }
    window.run_until_idle();

    Some(window)
}

/// Время от создания исполнителя до первого кадра, в котором показан файл.
fn launch() -> Option<Measure> {
    let sample = measure::launch();
    let mut times = Vec::new();
    for _ in 0..LAUNCHES {
        let mut is_shown = true;
        times.push(time(|| {
            let mut window = MeasuredWindow::new(&sample.root, &sample.state, sample.size);
            window.open(&sample.file);
            is_shown = window.run_until(|window| window.is_shown(&sample.file));
            window.frame();
        }));
        if !is_shown {
            super::report_incomplete(format_args!("запуск: файл не показан"));
            return None;
        }
    }

    Some(sample.measure("запуск до первого кадра", times, Percentile::P99))
}

/// Прокручивает текст колесом вниз. После каждого шага рисует кадры плавной прокрутки, как
/// настоящее окно: пока идёт анимация, будит исполнителя.
fn scroll() -> Option<Measure> {
    let sample = measure::long_file();
    let mut window = open_sample(&sample)?;
    window.point(sample.over);
    let pointer = Point {
        x: sample.over.0,
        y: sample.over.1,
    };
    let mut times = Vec::new();
    for _ in 0..WHEEL_STEPS {
        times.push(time(|| {
            let delta = MouseScrollDelta::LineDelta(0.0, -3.0);
            window
                .headless
                .exec
                .wheel(pointer, delta, TouchPhase::Moved);
            window.frame();
        }));
        let start = Instant::now();
        while start.elapsed() < ANIMATION_DURATION {
            std::thread::sleep(FRAME_INTERVAL);
            times.push(time(|| {
                if window.headless.exec.is_animating() {
                    window.headless.exec.wake();
                }
                window.frame();
            }));
            window.process_ready();
        }
        window.wait_for_quiet();
    }

    Some(sample.measure("прокрутка колесом, кадр", times, Percentile::P99))
}

/// Набирает букву в середине текста; время - нажатие и кадр. Между нажатиями ждёт, пока всё
/// затихнет.
fn typing() -> Option<Measure> {
    let sample = measure::long_file();
    let mut window = open_sample(&sample)?;
    for shortcut in sample.setup_keys {
        window.key(shortcut);
    }
    window.run_until_idle();
    let mut times = Vec::new();
    for _ in 0..KEYS {
        times.push(window.timed(|window| window.type_text("x")));
        window.wait_for_quiet();
    }

    Some(sample.measure("набор буквы, нажатие и кадр", times, Percentile::P99))
}
