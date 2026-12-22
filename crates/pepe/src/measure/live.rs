//! Запуск до первого кадра с текстом, прокрутка колесом с плавной прокруткой, набор - нажатие и
//! кадр: тот же сценарий, что у окна без дисплея рабочего редактора (`pepe --measure`), его
//! пороги.

use std::time::{Duration, Instant};

use pepe_ui::measure::{self, Measure, Percentile, Sample, time};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::MeasuredWindow;
use crate::exec::view::Point;

/// Запуски, нажатия и шаги колеса на замер.
const LAUNCHES: usize = 20;
const KEYS: usize = 300;
const WHEEL_STEPS: usize = 30;
/// Сколько после шага колеса идут кадры плавной прокрутки и через сколько друг за другом.
const ANIMATION_DURATION: Duration = Duration::from_millis(250);
const FRAME_INTERVAL: Duration = Duration::from_millis(8);

pub(super) fn rows() -> Vec<Measure> {
    [launch(), scroll(), typing()]
        .into_iter()
        .flatten()
        .collect()
}

/// Окно сценария `sample` с его файлом, показанным, и тишиной очередей работ.
fn open_sample(sample: &Sample) -> Option<MeasuredWindow> {
    let mut rig = MeasuredWindow::new(&sample.root, &sample.state, sample.size);
    rig.open(&sample.file);
    if !rig.run_until(|rig| rig.is_shown(&sample.file)) {
        println!("{}: не показан", sample.file.display());
        return None;
    }
    rig.run_until_idle();

    Some(rig)
}

/// Исполнитель, проект и файл - до первого кадра, в котором файл показан.
fn launch() -> Option<Measure> {
    let sample = measure::launch();
    let mut times = Vec::new();
    for _ in 0..LAUNCHES {
        let mut shown = true;
        times.push(time(|| {
            let mut rig = MeasuredWindow::new(&sample.root, &sample.state, sample.size);
            rig.open(&sample.file);
            shown = rig.run_until(|rig| rig.is_shown(&sample.file));
            rig.frame();
        }));
        if !shown {
            println!("запуск: файл не показан");
            return None;
        }
    }

    Some(sample.measure("запуск до первого кадра", times, Percentile::P99))
}

/// Шаги колеса вниз над текстом и кадры плавной прокрутки после каждого, как у окна: движется -
/// пробуждение.
fn scroll() -> Option<Measure> {
    let sample = measure::scroll(false);
    let mut rig = open_sample(&sample)?;
    rig.point(sample.over);
    let at = Point {
        x: sample.over.0,
        y: sample.over.1,
    };
    let mut times = Vec::new();
    for _ in 0..WHEEL_STEPS {
        times.push(time(|| {
            let delta = MouseScrollDelta::LineDelta(0.0, -3.0);
            rig.bench.exec.wheel(at, delta, TouchPhase::Moved);
            rig.frame();
        }));
        let began = Instant::now();
        while began.elapsed() < ANIMATION_DURATION {
            std::thread::sleep(FRAME_INTERVAL);
            times.push(time(|| {
                if rig.bench.exec.is_animating() {
                    rig.bench.exec.wake();
                }
                rig.frame();
            }));
            rig.process_ready();
        }
        rig.wait_for_quiet();
    }

    Some(sample.measure("прокрутка колесом, кадр", times, Percentile::P99))
}

/// Буква в середине текста: нажатие и кадр; между нажатиями - тишина, как у окна рабочего
/// редактора.
fn typing() -> Option<Measure> {
    let sample = measure::scroll(true);
    let mut rig = open_sample(&sample)?;
    for shortcut in sample.setup_keys {
        rig.key(shortcut);
    }
    rig.run_until_idle();
    let mut times = Vec::new();
    for _ in 0..KEYS {
        times.push(rig.timed(|rig| rig.type_text("x")));
        rig.wait_for_quiet();
    }

    Some(sample.measure("набор буквы, нажатие и кадр", times, Percentile::P99))
}
