//! Замеры работ: дополнение при наборе, поиск файла по имени, загрузка грамматик. Время считается
//! от нажатия или открытия файла до конца работ и кадра.

use std::collections::BTreeSet;

use pepe_core::{Command, TextPosition};
use pepe_ui::keys::KeyAction;
use pepe_ui::measure::{
    self, COMPLETED, GRAMMAR, LANGUAGES, Measure, NEW_LINE, Percentile, RANK, RANKED, time,
};

use super::{MeasuredWindow, assert_grammar};
use crate::system::System;
use crate::texts::{
    msg::TextsMsg,
    view::{Text, TextView, Viewport},
};

const SIZE: (usize, usize) = (1920, 1013);

/// Набор слов в середине класса PHP в 50 тыс. строк, каждого по 50 раз с новой строки. Время -
/// нажатие буквы и кадр, отдельно для первой буквы и для следующих. Между нажатиями всё затихает,
/// но разбор и ответы сервера могут и не успеть.
pub(super) fn completion() -> Vec<Measure> {
    let sample = measure::completion();
    let path = sample.file.clone();
    let mut window = MeasuredWindow::new(&sample.root, &sample.state, sample.size);
    window.open(&path);
    if !window.run_until(|window| window.is_shown(&path)) {
        return Vec::new();
    }
    window.run_until_idle();
    let lines = window
        .headless
        .exec
        .read::<Viewport>(&path)
        .map_or(0, |view| view.total);
    let revision = window
        .headless
        .exec
        .read::<Text>(&path)
        .map_or(0, TextView::revision);
    let caret_position = TextPosition {
        line: lines / 2,
        column: 0,
    };
    let select = false;
    window.headless.exec.send(TextsMsg::Edit {
        path: path.clone(),
        revision,
        command: Command::SetCaret {
            caret_position,
            select,
        },
        reveal: true,
    });
    window.run_until_idle();
    let (mut first_letter_times, mut next_letter_times) = (Vec::new(), Vec::new());
    for word in COMPLETED
        .iter()
        .flat_map(|word| std::iter::repeat_n(word, 50))
    {
        for shortcut in NEW_LINE {
            window.key(shortcut);
        }
        window.wait_for_quiet();
        for (index, letter) in word.chars().enumerate() {
            let elapsed = window.timed(|window| window.type_text(&letter.to_string()));
            window.wait_for_quiet();
            match index {
                0 => first_letter_times.push(elapsed),
                _ => next_letter_times.push(elapsed),
            }
        }
    }

    vec![
        sample.measure(
            "дополнение, первая буква в строке",
            first_letter_times,
            Percentile::P99,
        ),
        sample.measure(
            "дополнение, следующие буквы",
            next_letter_times,
            Percentile::P99,
        ),
    ]
}

/// Поиск файла по имени в проекте `PEPE_RANK_PROJECT` или в текущем каталоге. Каждое слово
/// набирается по 20 раз, время - от нажатия буквы до кадра со списком.
pub(super) fn ranking() -> Vec<Measure> {
    let root = std::env::var_os("PEPE_RANK_PROJECT").unwrap_or_else(|| ".".into());
    let root = std::path::Path::new(&root)
        .canonicalize()
        .expect("проект ранжирования");
    let (_, state) = measure::create_project("ranking", &[]);
    let mut window = MeasuredWindow::new(&root, &state, SIZE);
    window.run_until_idle();
    let file_count = window
        .headless
        .system
        .list_project_files(&root, &Default::default(), &|| true)
        .unwrap()
        .paths
        .len();
    window.act(KeyAction::FindFile);
    window.run_until_idle();
    let mut out = Vec::new();
    for word in RANKED {
        let mut times = Vec::new();
        for _ in 0..20 {
            for letter in word.chars() {
                times.push(window.timed(|window| {
                    window.type_text(&letter.to_string());
                    window.run_until_idle();
                }));
            }
            for _ in word.chars() {
                window.key("Backspace");
                window.run_until_idle();
            }
        }
        let name = format!("файлы, {file_count} имён, {word}");
        out.push(Measure::of(name, times, RANK, Percentile::P99));
    }

    out
}

/// Установленные грамматики (`tools/grammars.py`): открытие файла каждого языка до конца работ -
/// чтение, загрузка грамматики, первая подсветка, кадр. В файле Rust - код `pepe-lib`, в
/// остальных - "x".
pub(super) fn grammars() -> Vec<Measure> {
    let rust = measure::RUST;
    let files: Vec<(&str, &str)> = (LANGUAGES.iter())
        .map(|&name| (name, if name == "a.rs" { rust } else { "x" }))
        .collect();
    let (root, state) = measure::create_project("grammars", &files);
    let mut window = MeasuredWindow::new(&root, &state, SIZE);
    window.run_until_idle();
    let (mut out, mut seen_grammars) = (Vec::new(), BTreeSet::new());
    for name in LANGUAGES {
        let path = root.join(name);
        let mut is_shown = false;
        let elapsed = time(|| {
            window.open(&path);
            is_shown = window.run_until(|window| window.is_shown(&path));
            window.run_until_idle();
            window.frame();
        });
        if !is_shown {
            super::report_incomplete(format_args!("файл {name} не показан"));
            continue;
        }
        let text = window.headless.exec.read::<Text>(&path);
        let language = text.and_then(|text| text.language());
        let Some(grammar) = language.and_then(|language| language.grammar()) else {
            continue;
        };
        if !seen_grammars.insert(grammar.name) {
            continue;
        }
        assert_grammar(grammar.name);
        let name = format!("грамматика {}: загрузка и первая подсветка", grammar.name);
        out.push(Measure::of(name, vec![elapsed], GRAMMAR, Percentile::P50));
    }

    out
}
