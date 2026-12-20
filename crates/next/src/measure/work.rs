//! Дополнение на букву, ранжирование файлов строкой поиска файла, загрузка грамматик с первой
//! подсветкой: нажатие или открытие через исполнитель, время - до тишины полос и кадра.

use std::collections::BTreeSet;

use pepe_core::{Command, Cursor};
use pepe_ui::keys::Act;
use pepe_ui::measure::{self, By, COMPLETED, GRAMMAR, Measure, NEW_LINE, RANK, RANKED, time};

use super::Rig;
use crate::texts::{
    msg::TextsMsg,
    view::{Text, TextView, Viewport},
};
use crate::world::World;

/// Окно замера.
const SIZE: (usize, usize) = (1920, 1013);

/// Набор в середине класса PHP в 50 тыс. строк: каждое набранное - с новой строки, первая
/// буква и следующие, по 50 раз; время - нажатие буквы и кадр.
pub(super) fn completion() -> Vec<Measure> {
    let sample = measure::completion();
    let path = sample.file.clone();
    let mut rig = Rig::new(&sample.root, &sample.state, sample.size);
    rig.open(&path);
    if !rig.until(|rig| rig.shown(&path)) {
        return Vec::new();
    }
    rig.settle();
    let lines = rig
        .bench
        .exec
        .see::<Viewport>(&path)
        .map_or(0, |view| view.total);
    let revision = rig
        .bench
        .exec
        .see::<Text>(&path)
        .map_or(0, TextView::revision);
    let cursor = Cursor {
        line: lines / 2,
        column: 0,
    };
    let select = false;
    rig.bench.exec.send(TextsMsg::Edit {
        path: path.clone(),
        revision,
        command: Command::Place { cursor, select },
        reveal: true,
    });
    rig.settle();
    let (mut first, mut next) = (Vec::new(), Vec::new());
    for typed in COMPLETED
        .iter()
        .flat_map(|typed| std::iter::repeat_n(typed, 50))
    {
        for stroke in NEW_LINE {
            rig.key(stroke);
        }
        rig.settle();
        for (index, letter) in typed.chars().enumerate() {
            let spent = rig.timed(|rig| rig.typed(&letter.to_string()));
            rig.settle();
            match index {
                0 => first.push(spent),
                _ => next.push(spent),
            }
        }
    }

    vec![
        sample.measure("дополнение, первая буква в строке", first, By::P99),
        sample.measure("дополнение, следующие буквы", next, By::P99),
    ]
}

/// Строка поиска файла проекта `PEPE_RANK_PROJECT` (без него - текущего каталога): каждая буква
/// набора по 20 раз, время - до списка в кадре.
pub(super) fn ranking() -> Vec<Measure> {
    let root = std::env::var("PEPE_RANK_PROJECT").unwrap_or_else(|_| ".".into());
    let root = std::path::Path::new(&root)
        .canonicalize()
        .expect("проект ранжирования");
    let (_, state) = measure::place("ranking", &[]);
    let mut rig = Rig::new(&root, &state, SIZE);
    rig.settle();
    let names = rig.bench.edge.files(&root, &|| true).0.len();
    rig.act(Act::FindFile);
    rig.settle();
    let mut out = Vec::new();
    for typed in RANKED {
        let mut times = Vec::new();
        for _ in 0..20 {
            for letter in typed.chars() {
                times.push(rig.timed(|rig| {
                    rig.typed(&letter.to_string());
                    rig.settle();
                }));
            }
            for _ in typed.chars() {
                rig.key("Backspace");
                rig.settle();
            }
        }
        let name = format!("файлы, {names} имён, {typed}");
        out.push(Measure::of(name, times, RANK, By::P99));
    }

    out
}

/// Файлы языков с грамматиками: имя у языка, известного настройкам.
const SAMPLES: [&str; 26] = [
    "a.php",
    "a.js",
    "a.ts",
    "a.tsx",
    "a.rs",
    "a.html",
    "a.json",
    "a.css",
    "a.sql",
    "a.md",
    "a.yaml",
    "a.sh",
    "Makefile",
    "a.toml",
    "a.xml",
    "a.py",
    "a.go",
    "a.ini",
    "a.java",
    "a.c",
    "a.cpp",
    "a.lua",
    "a.diff",
    "a.graphql",
    "a.rb",
    "a.twig",
];

/// Установленные грамматики (`tools/grammars.py`): открытие файла языка до тишины полос -
/// чтение, загрузка грамматики с настоящего пути, первая подсветка, кадр. Файл Rust - разбор
/// строк кода `pepe-lib`, прочие - "x".
pub(super) fn grammars() -> Vec<Measure> {
    let rust = measure::RUST;
    let files: Vec<(&str, &str)> = (SAMPLES.iter())
        .map(|&name| (name, if name == "a.rs" { rust } else { "x" }))
        .collect();
    let (root, state) = measure::place("grammars", &files);
    let mut rig = Rig::new(&root, &state, SIZE);
    rig.settle();
    let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
    for name in SAMPLES {
        let path = root.join(name);
        let spent = time(|| {
            rig.open(&path);
            rig.until(|rig| rig.shown(&path));
            rig.settle();
            rig.frame();
        });
        let text = rig.bench.exec.see::<Text>(&path);
        let language = text.and_then(|text| text.language);
        let Some((grammar, _)) = language.and_then(|language| language.grammar_name()) else {
            continue;
        };
        if !seen.insert(grammar) {
            continue;
        }
        let name = format!("грамматика {grammar}: загрузка и первая подсветка");
        out.push(Measure::of(name, vec![spent], GRAMMAR, By::P50));
    }

    out
}
