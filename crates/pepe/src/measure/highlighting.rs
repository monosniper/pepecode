//! Замер подсветки при наборе в больших файлах: нажатие с кадром и свежий разбор после него.

use pepe_core::{Command, TextPosition};
use pepe_ui::measure::{self, BUDGET, FRESH_COLORS, Measure, Percentile, time};

use super::{MeasuredWindow, assert_grammar};
use crate::{config::view::Language, texts::view::Viewport};

const SIZE: (usize, usize) = (1920, 1013);
/// Сколько букв набирается в каждом файле.
const KEYS: usize = 300;

/// Набирает буквы в середине файла. После каждой ждёт конца работ: цвета к этому времени свежие.
pub(super) fn rows() -> Vec<Measure> {
    assert_grammar(Language::Rust.grammar().expect("у Rust есть грамматика"));
    let mut out = Vec::new();
    for (index, (kind, text)) in measure::highlighted_files().into_iter().enumerate() {
        let (root, state) =
            measure::create_project(&format!("highlighting-{index}"), &[("a.rs", &text)]);
        drop(text);
        let path = root.join("a.rs");
        let mut window = MeasuredWindow::new(&root, &state, SIZE);
        window.open(&path);
        if !window.run_until(|window| window.is_shown(&path)) {
            super::report_incomplete(format_args!("{kind}: не показан"));
            continue;
        }
        window.run_until_idle();
        let viewport = window.headless.exec.read::<Viewport>(&path);
        let middle = viewport.map_or(0, |viewport| viewport.total / 2);
        window.edit(&path, Command::Scroll(middle as f64));
        let caret_position = TextPosition {
            line: middle + 5,
            column: 8,
        };
        let select = false;
        window.edit(
            &path,
            Command::SetCaret {
                caret_position,
                select,
            },
        );
        window.run_until_idle();
        let (mut key_times, mut color_times) = (Vec::new(), Vec::new());
        for _ in 0..KEYS {
            let key_time = window.timed(|window| window.type_text("x"));
            key_times.push(key_time);
            color_times.push(key_time + time(|| window.run_until_idle()));
        }
        out.push(Measure::of(
            format!("подсветка, {kind}: буква и кадр"),
            key_times,
            BUDGET,
            Percentile::P99,
        ));
        out.push(Measure::of(
            format!("подсветка, {kind}: свежие цвета"),
            color_times,
            FRESH_COLORS,
            Percentile::P50,
        ));
    }

    out
}
