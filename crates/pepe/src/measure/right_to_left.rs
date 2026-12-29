//! Замеры строки в 100 тыс. символов, где письмо справа налево стоит вперемешку с латиницей и
//! цифрами: набор, стирание, движение курсора, выделение и прокрутка вбок, без переноса и с ним.

use std::time::Duration;

use pepe_core::{Command, TextPosition};
use pepe_ui::{
    keys::KeyAction,
    measure::{self, BUDGET, Measure, Percentile},
};

use super::MeasuredWindow;
use crate::texts::msg::TextsMsg;

const SIZE: (usize, usize) = (3840, 2160);
const SCALE: f64 = 2.0;
const LINE_LEN: usize = 100_000;
const FRAMES: usize = 200;
/// Пауза перед нажатием: набор не идёт по прогретым кэшам процессора.
const PAUSE: Duration = Duration::from_millis(10);

type Step = fn(&mut MeasuredWindow);

pub(super) fn rows() -> Vec<Measure> {
    let text = measure::right_to_left_text(LINE_LEN);
    let (root, state) = measure::create_project("right-to-left", &[("a.txt", &text)]);
    let path = root.join("a.txt");
    let mut window = MeasuredWindow::with_scale(&root, &state, SIZE, SCALE);
    window.open(&path);
    if !window.run_until(|window| window.is_shown(&path)) {
        super::report_incomplete(format_args!("строка справа налево: файл не показан"));
        return Vec::new();
    }
    let mut out = Vec::new();
    for is_wrapped in [false, true] {
        if is_wrapped {
            window.headless.exec.send(TextsMsg::Wrap);
        }
        window.edit(
            &path,
            Command::SetCaret {
                caret_position: TextPosition {
                    line: 1,
                    column: LINE_LEN / 2,
                },
                select: false,
            },
        );
        // Нажатие показывает курсор.
        window.key("Right");
        window.run_until_idle();
        window.frame();
        window.frame();
        let steps: [(&str, Step); 4] = [
            ("буква", |window| window.type_text("ש")),
            ("стирание", |window| window.key("Backspace")),
            ("курсор", |window| window.key("Right")),
            ("выделение", |window| {
                window.act(KeyAction::CaretWordLeftSelect);
            }),
        ];
        for (case, step) in steps {
            let mut times = Vec::new();
            for _ in 0..FRAMES {
                std::thread::sleep(PAUSE);
                times.push(window.timed(step));
                window.run_until_idle();
            }
            out.push(measured(case, is_wrapped, times));
        }
        if !is_wrapped {
            let mut step = 7.3;
            let times = (0..FRAMES).map(|index| {
                if index == FRAMES / 2 {
                    step = -step;
                }
                window.timed(|window| window.edit(&path, Command::ScrollSideways(step)))
            });
            out.push(measured("сдвиг вбок", is_wrapped, times.collect()));
        }
    }

    out
}

fn measured(case: &str, is_wrapped: bool, times: Vec<f64>) -> Measure {
    let wrap = if is_wrapped { ", перенос" } else { "" };
    let name = format!("справа налево, 100 тыс. символов{wrap}: {case}");

    Measure::of(name, times, BUDGET, Percentile::P99)
}
