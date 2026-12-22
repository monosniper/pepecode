//! Дополнение на букву, ранжирование файлов строкой поиска файла, загрузка грамматик с первой
//! подсветкой: нажатие или открытие через исполнитель, время - до тишины очередей работ и кадра.

use std::collections::BTreeSet;

use pepe_core::{Command, TextPosition};
use pepe_ui::keys::KeyAction;
use pepe_ui::measure::{
    self, COMPLETED, GRAMMAR, LANGUAGES, Measure, NEW_LINE, Percentile, RANK, RANKED, time,
};

use super::MeasuredWindow;
use crate::system::System;
use crate::texts::{
    msg::TextsMsg,
    view::{Text, TextView, Viewport},
};

/// Окно замера.
const SIZE: (usize, usize) = (1920, 1013);

/// Набор в середине класса PHP в 50 тыс. строк: каждое набранное - с новой строки, первая
/// буква и следующие, по 50 раз; время - нажатие буквы и кадр, между нажатиями - тишина, как у
/// окна рабочего редактора: разбор и ответы сервера дожидаются не всегда.
pub(super) fn completion() -> Vec<Measure> {
    let sample = measure::completion();
    let path = sample.file.clone();
    let mut rig = MeasuredWindow::new(&sample.root, &sample.state, sample.size);
    rig.open(&path);
    if !rig.run_until(|rig| rig.is_shown(&path)) {
        return Vec::new();
    }
    rig.run_until_idle();
    let lines = rig
        .bench
        .exec
        .read::<Viewport>(&path)
        .map_or(0, |view| view.total);
    let revision = rig
        .bench
        .exec
        .read::<Text>(&path)
        .map_or(0, TextView::revision);
    let caret_position = TextPosition {
        line: lines / 2,
        column: 0,
    };
    let select = false;
    rig.bench.exec.send(TextsMsg::Edit {
        path: path.clone(),
        revision,
        command: Command::SetCaret {
            caret_position,
            select,
        },
        reveal: true,
    });
    rig.run_until_idle();
    let (mut first, mut next) = (Vec::new(), Vec::new());
    for typed in COMPLETED
        .iter()
        .flat_map(|typed| std::iter::repeat_n(typed, 50))
    {
        for shortcut in NEW_LINE {
            rig.key(shortcut);
        }
        rig.wait_for_quiet();
        for (index, letter) in typed.chars().enumerate() {
            let spent = rig.timed(|rig| rig.type_text(&letter.to_string()));
            rig.wait_for_quiet();
            match index {
                0 => first.push(spent),
                _ => next.push(spent),
            }
        }
    }

    vec![
        sample.measure("дополнение, первая буква в строке", first, Percentile::P99),
        sample.measure("дополнение, следующие буквы", next, Percentile::P99),
    ]
}

/// Строка поиска файла проекта `PEPE_RANK_PROJECT` (без него - текущего каталога): каждая буква
/// набора по 20 раз, время - до списка в кадре.
pub(super) fn ranking() -> Vec<Measure> {
    let root = std::env::var("PEPE_RANK_PROJECT").unwrap_or_else(|_| ".".into());
    let root = std::path::Path::new(&root)
        .canonicalize()
        .expect("проект ранжирования");
    let (_, state) = measure::create_project("ranking", &[]);
    let mut rig = MeasuredWindow::new(&root, &state, SIZE);
    rig.run_until_idle();
    let names = rig.bench.system.list_project_files(&root, &|| true).0.len();
    rig.act(KeyAction::FindFile);
    rig.run_until_idle();
    let mut out = Vec::new();
    for typed in RANKED {
        let mut times = Vec::new();
        for _ in 0..20 {
            for letter in typed.chars() {
                times.push(rig.timed(|rig| {
                    rig.type_text(&letter.to_string());
                    rig.run_until_idle();
                }));
            }
            for _ in typed.chars() {
                rig.key("Backspace");
                rig.run_until_idle();
            }
        }
        let name = format!("файлы, {names} имён, {typed}");
        out.push(Measure::of(name, times, RANK, Percentile::P99));
    }

    out
}

/// Установленные грамматики (`tools/grammars.py`): открытие файла языка до тишины очередей работ -
/// чтение, загрузка грамматики с настоящего пути, первая подсветка, кадр. Файл Rust - разбор
/// строк кода `pepe-lib`, прочие - "x".
pub(super) fn grammars() -> Vec<Measure> {
    let rust = measure::RUST;
    let files: Vec<(&str, &str)> = (LANGUAGES.iter())
        .map(|&name| (name, if name == "a.rs" { rust } else { "x" }))
        .collect();
    let (root, state) = measure::create_project("grammars", &files);
    let mut rig = MeasuredWindow::new(&root, &state, SIZE);
    rig.run_until_idle();
    let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
    for name in LANGUAGES {
        let path = root.join(name);
        let spent = time(|| {
            rig.open(&path);
            rig.run_until(|rig| rig.is_shown(&path));
            rig.run_until_idle();
            rig.frame();
        });
        let text = rig.bench.exec.read::<Text>(&path);
        let language = text.and_then(|text| text.language);
        let Some((grammar, _)) = language.and_then(|language| language.grammar_name()) else {
            continue;
        };
        if !seen.insert(grammar) {
            continue;
        }
        let name = format!("грамматика {grammar}: загрузка и первая подсветка");
        out.push(Measure::of(name, vec![spent], GRAMMAR, Percentile::P50));
    }

    out
}
