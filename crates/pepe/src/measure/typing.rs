//! Замеры набора в больших файлах, на Rust и в шаблоне из трёх языков, с подсветкой и без сервера
//! языка, в проекте git и окне 4K: буква, Enter и Backspace в середине и в конце файла. Кадром считается и нажатие, и приход
//! ответов фона после него: свежих цветов, структуры файла, дополнений.

use std::{path::PathBuf, time::Duration};

use pepe_core::{Command, TextPosition};
use pepe_lib::config::settings;
use pepe_ui::measure::{self, BUDGET, Measure, Percentile};

use super::{MAX_WAIT, MeasuredWindow, NO_SERVER, request::commit_all};
use crate::{
    config::msg::ConfigMsg,
    exec::ComponentId,
    texts::{
        msg::TextsMsg,
        view::{Decorations, Text},
    },
};

const SIZE: (usize, usize) = (3840, 2160);
const SCALE: f64 = 2.0;
const LINE_COUNTS: [usize; 2] = [21_000, 50_000];
/// Строка, за которой набирают в середине файла.
const EDITED_LINE: &str = "            let rate = rates.get(name).copied().unwrap_or(1.0);";
/// Число кусков JSON в шаблоне: вместе - 21 тыс. строк.
const TEMPLATE_BLOCK_COUNT: usize = 3_000;
const TEMPLATE_LINE: &str = "      \"{{ .Node }}:5001\",";
const TYPED_TEXT: &str = "va";
/// Пауза перед буквой: набор не идёт по прогретым кэшам процессора.
const PAUSE: Duration = Duration::from_millis(20);
/// Сколько раз набирается и стирается одно и то же.
const ROUNDS: usize = 60;

/// Времена кадров по нажатиям.
#[derive(Default)]
struct FrameTimes {
    letter: Vec<f64>,
    enter: Vec<f64>,
    backspace: Vec<f64>,
    answers: Vec<f64>,
}

/// Файл, в котором набирают.
struct Sample {
    name: String,
    file: &'static str,
    text: String,
    /// Строка, за которой набирают в середине.
    edited_line: &'static str,
}

/// Шаблон ERB, внутри него шаблон Go, внутри него JSON.
fn template_source() -> String {
    let blocks = (0..TEMPLATE_BLOCK_COUNT).map(|index| {
        format!(
            "  \"pool{index}\": {{\n    \"servers\": [\n      \
             {{{{- range service \"a{index}@<%= @location -%>|passing\" }}}}\n\
             {TEMPLATE_LINE}\n      {{{{ end }}}}\n    1]\n  }},\n"
        )
    });

    format!("{{\n{}  \"last\": 1\n}}\n", blocks.collect::<String>())
}

fn samples() -> Vec<Sample> {
    let rust = LINE_COUNTS.map(|line_count| Sample {
        name: format!("{} тыс. строк", line_count / 1000),
        file: "a.rs",
        text: measure::rust_source(line_count),
        edited_line: EDITED_LINE,
    });
    let template = Sample {
        name: "шаблон ERB, Go и JSON".into(),
        file: "a.tpl",
        text: template_source(),
        edited_line: TEMPLATE_LINE,
    };

    rust.into_iter().chain([template]).collect()
}

pub(super) fn rows() -> Vec<Measure> {
    let mut out = Vec::new();
    for (index, sample) in samples().into_iter().enumerate() {
        let Sample {
            name: sample_name,
            file,
            text,
            edited_line,
        } = sample;
        let line_count = text.lines().count();
        let middle = (text.lines().enumerate().skip(line_count / 2))
            .find(|(_, line)| *line == edited_line)
            .map(|(line, text)| TextPosition {
                line,
                column: text.chars().count(),
            });
        let end = TextPosition {
            line: line_count,
            column: 0,
        };
        let name = format!("typing-{index}");
        let (root, state) = measure::create_project(&name, &[(file, &text)]);
        if commit_all(&root).is_none() {
            super::report_incomplete(format_args!("набор, {sample_name}: нет репозитория git"));
            continue;
        }
        let path = root.join(file);
        let mut window = MeasuredWindow::with_scale(&root, &state, SIZE, SCALE);
        let (settings, _) = settings::parse(NO_SERVER);
        (window.headless.exec).send(ConfigMsg::Settings(Box::new(settings)));
        window.open(&path);
        if !window.run_until(|window| window.is_shown(&path)) {
            super::report_incomplete(format_args!("набор, {sample_name}: не показан"));
            continue;
        }
        window.run_until_idle();
        let decorations =
            (window.headless.exec).read::<Decorations>(&(ComponentId::Highlighting, path.clone()));
        if decorations.is_none_or(|it| it.syntax_colors.is_none()) {
            super::report_incomplete(format_args!(
                "набор, {sample_name}: нет подсветки, грамматики ставит tools/grammars.py"
            ));
            continue;
        }
        for (place, position) in [("середина", middle), ("конец", Some(end))] {
            let position = position.expect("строка для набора в образце");
            let times = type_at(&mut window, &path, position);
            let name = |case| format!("набор, {sample_name}, {place}: {case}");
            for (case, times) in [
                ("буква", times.letter),
                ("Enter", times.enter),
                ("Backspace", times.backspace),
                ("ответы фона", times.answers),
            ] {
                out.push(Measure::of(name(case), times, BUDGET, Percentile::P99));
            }
        }
    }

    out
}

/// Набирает на месте `position` буквы и новую строку и стирает их, пока текст не станет прежним.
fn type_at(window: &mut MeasuredWindow, path: &PathBuf, position: TextPosition) -> FrameTimes {
    let revision = (window.headless.exec.read::<Text>(path)).map_or(0, |text| text.revision());
    window.headless.exec.send(TextsMsg::Edit {
        path: path.clone(),
        revision,
        command: Command::SetCaret {
            caret_position: position,
            select: false,
        },
        reveal: true,
    });
    window.run_until_idle();
    // Оба буфера окна уже нарисованы целиком.
    window.frame();
    window.frame();
    let length = |window: &MeasuredWindow| {
        let text = window.headless.exec.read::<Text>(path);

        text.map_or(0, |text| text.snapshot.len_bytes())
    };
    let initial_length = length(window);
    let mut times = FrameTimes::default();
    for _ in 0..ROUNDS {
        for letter in TYPED_TEXT.chars() {
            std::thread::sleep(PAUSE);
            let time = window.timed(|window| window.type_text(&letter.to_string()));
            times.letter.push(time);
            times.answers.extend(window.answer_frames());
        }
        times.enter.push(window.timed(|window| window.key("Enter")));
        times.answers.extend(window.answer_frames());
        while length(window) > initial_length {
            (times.backspace).push(window.timed(|window| window.key("Backspace")));
            times.answers.extend(window.answer_frames());
        }
    }

    times
}

impl MeasuredWindow {
    /// Ждёт конца работ. Пришедшее к одному времени отдаёт исполнителю вместе и рисует кадр, как
    /// цикл окна; возвращает времена этих кадров.
    pub(super) fn answer_frames(&mut self) -> Vec<f64> {
        let mut times = Vec::new();
        self.headless.start_works();
        while self.headless.pending_count() > 0 {
            let Some(finished_work) = self.headless.wait_finished(MAX_WAIT) else {
                super::report_incomplete(format_args!(
                    "фоновые работы не кончились за {MAX_WAIT:?}"
                ));
                break;
            };
            times.push(self.timed(|window| {
                window.headless.deliver(finished_work);
                while window.headless.deliver_finished() {}
                while window.headless.exec.receive_background() {}
            }));
            self.headless.start_works();
        }

        times
    }
}
