//! Инструмент замеров времени (`pepe --measure`, feature `measure`, вне набора тестов): кадр
//! редактора, поднятые поверхности, перенос строк, дополнение, ранжирование файлов, грамматики.
//! Печатает таблицу "замер - p50/p99 - порог - итог"; код выхода 1 при превышении порога.

use std::{cell::RefCell, process::ExitCode};

use pepe_core::{Command, Cursor};
use pepe_ui::paint::measure::{BUDGET, By, Measure, editor, floats, frames, time};

use crate::lang::syntax::{Language, snippet_colors};
use pepe_lib::lang::hints::completion::words::{PhraseCache, phrases, words};
use pepe_lib::search::files::FILES;
use pepe_lib::search::fuzzy::rank;

/// Включение переноса и смена ширины на 300 тыс. строк, мс: одиночное действие.
const WRAP: f64 = 150.0;
/// Ранжирование файлов на букву, мс: идёт в фоновом потоке.
const RANK: f64 = 50.0;
/// Загрузка грамматики и первая подсветка, мс: один раз за запуск, в фоновом потоке.
const GRAMMAR: f64 = 300.0;

pub fn run() -> ExitCode {
    println!(
        "{:<52} {:>9} {:>9} {:>11}  итог",
        "замер", "p50, мс", "p99, мс", "порог, мс"
    );
    let mut fits = true;
    let mut print = |rows: Vec<Measure>| {
        for row in rows {
            let (by, fit) = (
                if matches!(row.by, By::P50) {
                    "p50"
                } else {
                    "p99"
                },
                row.fits(),
            );
            let verdict = if fit { "ок" } else { "превышение" };
            let limit = format!("{by} < {}", row.limit);
            println!(
                "{:<52} {:>9.2} {:>9.2} {limit:>11}  {verdict}",
                row.name, row.p50, row.p99
            );
            fits &= fit;
        }
    };
    print(frames());
    print(floats());
    print(wrap());
    print(completion());
    print(ranking());
    print(grammars());

    if fits {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Перенос строк на файле в 300 тыс. строк, каждая десятая - длинная.
fn wrap() -> Vec<Measure> {
    let mut text = String::new();
    for index in 0..300_000 {
        match index % 10 {
            0 => text.push_str(&"    $value = call($argument, 'строка', 42); ".repeat(5)),
            _ => text.push_str("    $short = line($index);"),
        }
        text.push('\n');
    }
    let mut editor = editor(&text);
    let (mut on, mut off) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        on.push(time(|| _ = editor.apply(Command::Wrap(100))));
        off.push(time(|| _ = editor.apply(Command::Wrap(0))));
    }
    editor.apply(Command::Wrap(100));
    let widths = (0..10)
        .map(|step| time(|| _ = editor.apply(Command::Wrap(80 + step % 2 * 20))))
        .collect();
    editor.apply(Command::Scroll(150_000.0));
    let scroll = (0..100)
        .map(|_| {
            time(|| {
                editor.apply(Command::Scroll(1.0));
                let first = editor.top() as usize;
                for row in first..first + 60 {
                    let line = editor.line_at(row);
                    std::hint::black_box(editor.row_of(line) + editor.breaks(line).len());
                }
            })
        })
        .collect();
    let cursor = Cursor {
        line: 150_000,
        column: 4,
    };
    editor.apply(Command::Place {
        cursor,
        select: false,
    });
    let typed = (0..100)
        .map(|_| time(|| _ = editor.apply(Command::Type("x".into()))))
        .collect();
    let inserted = (0..100)
        .map(|_| time(|| _ = editor.apply(Command::Insert("a\nb\n".into()))))
        .collect();
    let name = |what: &str| format!("перенос, {what}");

    vec![
        Measure::of(name("включение"), on, WRAP, By::P50),
        Measure::of(name("выключение"), off, WRAP, By::P50),
        Measure::of(name("смена ширины"), widths, WRAP, By::P50),
        Measure::of(name("кадр прокрутки, 60 рядов"), scroll, BUDGET, By::P99),
        Measure::of(name("набор буквы"), typed, BUDGET, By::P99),
        Measure::of(name("вставка строк"), inserted, BUDGET, By::P99),
    ]
}

/// Фразы и слова дополнения на букву в UI-потоке, курсор в середине файла
/// `PEPE_COMPLETE_FILE` (без него - класс PHP в 50 тыс. строк).
fn completion() -> Vec<Measure> {
    let mut editor = match std::env::var("PEPE_COMPLETE_FILE") {
        Ok(file) => editor(&std::fs::read_to_string(file).expect("PEPE_COMPLETE_FILE")),
        Err(_) => editor(&php_class(50_000)),
    };
    let cursor = Cursor {
        line: editor.buffer().line_count() / 2,
        column: 0,
    };
    editor.apply(Command::Place {
        cursor,
        select: false,
    });
    let tabs = [editor];
    let typed = ["pu", "pub", "publ", "pf", "prf", "re"];
    let measure = |name: &str, work: &dyn Fn(&str)| {
        let times = (typed.iter())
            .flat_map(|prefix| std::iter::repeat_n(prefix, 50))
            .map(|prefix| time(|| work(prefix)))
            .collect();
        Measure::of(format!("дополнение, {name}"), times, BUDGET, By::P99)
    };
    let phrase = |phrasing: &mut PhraseCache, prefix: &str| {
        let before = format!("    {prefix}");
        std::hint::black_box(phrases(&tabs, 0, phrasing, &before, prefix));
    };
    let warm = RefCell::new(PhraseCache::default());
    phrase(&mut warm.borrow_mut(), "pu");
    let near = RefCell::new(None);
    words(&tabs[0], "pu", &mut near.borrow_mut());

    vec![
        measure(
            "фразы, первая буква в строке",
            &|prefix| {
                phrase(&mut PhraseCache::default(), prefix);
            },
        ),
        measure("фразы, следующие буквы", &|prefix| {
            phrase(&mut warm.borrow_mut(), prefix);
        }),
        measure(
            "слова, первая буква в строке",
            &|prefix| {
                std::hint::black_box(words(&tabs[0], prefix, &mut None));
            },
        ),
        measure("слова, следующие буквы", &|prefix| {
            std::hint::black_box(words(&tabs[0], prefix, &mut near.borrow_mut()));
        }),
    ]
}

/// Класс PHP в `lines` строк: методы с телами.
fn php_class(lines: usize) -> String {
    let mut text = String::from("<?php\n\nclass Service\n{\n");
    for index in 0..lines / 6 {
        text.push_str(&format!(
            "    public function call{index}($argument)\n    {{\n        \
             return $this->repository->find($argument, {index});\n    }}\n\n"
        ));
    }
    text.push_str("}\n");

    text
}

/// Ранжирование файлов на каждую букву набора: файлы проекта `PEPE_RANK_PROJECT` (git ls-files),
/// без него - текущего каталога.
fn ranking() -> Vec<Measure> {
    let root = std::env::var("PEPE_RANK_PROJECT").unwrap_or_else(|_| ".".into());
    let listed = std::process::Command::new("git")
        .args(["-C", &root, "ls-files"])
        .output()
        .expect("git ls-files");
    let names: Vec<String> = (String::from_utf8_lossy(&listed.stdout).lines())
        .map(String::from)
        .collect();
    // Набор по буквам, как в строке ввода; последние два - без совпадений и с опечаткой.
    let typed = [
        "AccountService",
        "acsrv",
        "controller.php",
        "qqzzxxw",
        "Acountsrevice",
    ];

    (typed.iter())
        .map(|typed| {
            let times = (1..=typed.chars().count())
                .flat_map(|count| std::iter::repeat_n(count, 20))
                .map(|count| {
                    let part: String = typed.chars().take(count).collect();
                    time(|| _ = std::hint::black_box(rank(&names, &part, true, FILES)))
                })
                .collect();
            let name = format!("файлы, {} имён, {typed}", names.len());
            Measure::of(name, times, RANK, By::P99)
        })
        .collect()
}

/// Установленные грамматики (`tools/grammars.py`): загрузка с настоящего пути и первая
/// подсветка. Ошибка загрузки - превышение.
fn grammars() -> Vec<Measure> {
    let rust = include_str!("../../lib/src/lang/syntax/mod.rs");
    let all = Language::TABLE.iter().map(|&(language, _)| language);
    let (mut out, mut seen) = (Vec::new(), std::collections::HashSet::new());
    for language in all.chain([Language::Tsx]) {
        let Some((name, _)) = language
            .grammar_name()
            .filter(|(name, _)| seen.insert(*name))
        else {
            continue;
        };
        let text = if language == Language::Rust {
            rust
        } else {
            "x"
        };
        let mut loaded = Ok(());
        let spent = time(|| loaded = pepe_lib::lang::grammars::load(name).map(drop))
            + time(|| _ = std::hint::black_box(snippet_colors(language, text)));
        let spent = match loaded {
            Ok(()) => spent,
            Err(error) => {
                println!("грамматика {name}: {error}");
                f64::INFINITY
            }
        };
        let name = format!("грамматика {name}: загрузка и первая подсветка");
        out.push(Measure::of(name, vec![spent], GRAMMAR, By::P50));
    }

    out
}
