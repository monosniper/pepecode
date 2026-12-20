//! Инструмент замеров времени (`pepe --measure`, feature `measure`, вне набора тестов): кадр
//! редактора, поднятые поверхности, перенос строк, дополнение, ранжирование файлов, грамматики;
//! окном без дисплея (`app::timing`) - запуск до первого кадра, прокрутка колесом, набор.
//! Печатает таблицу "замер - p50/p99 - порог - итог"; код выхода 1 при превышении порога.
//! `PEPE_MEASURE=frames,live` - только эти группы.

use std::{cell::RefCell, process::ExitCode};

use pepe_core::{Command, Cursor};
use pepe_ui::measure::{
    self, BUDGET, By, COMPLETED, GRAMMAR, Measure, RANK, RANKED, WRAP, php_class, time, wrap_text,
};
use pepe_ui::paint::measure::{editor, floats, frames};

use crate::app::harness as app;
use crate::lang::syntax::{Language, snippet_colors};
use pepe_lib::lang::hints::completion::words::{PhraseCache, phrases, words};
use pepe_lib::search::files::FILES;
use pepe_lib::search::fuzzy::rank;

pub fn run() -> ExitCode {
    measure::run(&[
        ("frames", || {
            both(
                functions(frames(), &["правка", "правка при сдвиге"]),
                app::edits(),
            )
        }),
        ("floats", floats),
        ("wrap", || both(app::wrap(), functions(wrap(), &[""]))),
        ("completion", completion),
        ("ranking", || {
            both(app::ranking(), functions(ranking(), &[""]))
        }),
        ("grammars", || {
            both(app::grammars(), functions(grammars(), &[""]))
        }),
        ("live", app::rows),
    ])
}

/// Строки `first`, затем `then`.
fn both(mut first: Vec<Measure>, then: Vec<Measure>) -> Vec<Measure> {
    first.extend(then);
    first
}

/// Строки `rows`, чьё имя кончается одним из `ends`, - замеры функцией без окна: их имена
/// отдают тем же замерам окном без дисплея, как у `pepe-next --measure`.
fn functions(rows: Vec<Measure>, ends: &[&str]) -> Vec<Measure> {
    (rows.into_iter())
        .map(|mut row| {
            if ends.iter().any(|end| row.name.ends_with(end)) {
                row.name = format!("функция: {}", row.name);
            }
            row
        })
        .collect()
}

/// Перенос строк на файле в 300 тыс. строк, каждая десятая - длинная.
fn wrap() -> Vec<Measure> {
    let text = wrap_text();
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
    let snapshot = editor.buffer().snapshot();
    let (path, line) = (editor.buffer().path().to_owned(), cursor.line);
    let texts = [&snapshot];
    let typed = COMPLETED;
    let measure = |name: &str, work: &dyn Fn(&str)| {
        let times = (typed.iter())
            .flat_map(|prefix| std::iter::repeat_n(prefix, 50))
            .map(|prefix| time(|| work(prefix)))
            .collect();
        Measure::of(format!("дополнение, {name}"), times, BUDGET, By::P99)
    };
    // Найденное для того же набранного помнится целиком: каждый замер ищет заново.
    let phrase = |phrasing: &mut PhraseCache, prefix: &str| {
        let before = format!("    {prefix}");
        let key = (path.clone(), snapshot.revision(), line, prefix.to_owned());
        phrasing.last = None;
        std::hint::black_box(phrases((&texts, &path, line), phrasing, key, &before));
    };
    let warm = RefCell::new(PhraseCache::default());
    phrase(&mut warm.borrow_mut(), "pu");
    words(&snapshot, line, "pu", &mut warm.borrow_mut());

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
                let cold = &mut PhraseCache::default();
                std::hint::black_box(words(&snapshot, line, prefix, cold));
            },
        ),
        measure("слова, следующие буквы", &|prefix| {
            std::hint::black_box(words(&snapshot, line, prefix, &mut warm.borrow_mut()));
        }),
    ]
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
    let typed = RANKED;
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
