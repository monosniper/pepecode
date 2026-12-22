//! Разбор: цвета и свёртки сдвигаются вслед за правками, показанное разбирается первым, куски
//! файлов без вкладки.

use std::{path::Path, sync::Arc};

use pepe_lib::lang::syntax::parse;
use pepe_ui::{draw::TextDecorations, syntax::FileHighlight};

use super::{
    harness::{Harness, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::{
        ComponentId, Reply,
        work::{FinishedWork, RunnableWork, WorkQueue},
    },
    highlighting::msg::{FileColorsRequest, HighlightingMsg},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Decorations, Text, Viewport},
    },
};

const CODE: &str = "fn a() {\n    b();\n}\nfn c() {\n    d();\n}\n";

fn decorations<'a>(h: &'a Harness, name: &str) -> Option<&'a TextDecorations> {
    h.see::<Decorations>(&(ComponentId::Highlighting, h.path(name)))
}

/// Цвета строки: текст участка за участком.
fn spans(h: &Harness, name: &str, line: usize) -> Vec<String> {
    let text = h.see::<Text>(&h.path(name)).unwrap().snapshot.line(line);
    let tints = decorations(h, name).and_then(|decor| decor.syntax_colors.clone());
    let line = tints.map_or(Arc::from([]), |tints| Arc::clone(&tints[line]));

    line.iter()
        .map(|&(from, to, _)| text[from as usize..to as usize].to_owned())
        .collect()
}

fn folds(h: &Harness, name: &str) -> Vec<(usize, usize)> {
    decorations(h, name).map_or(Vec::new(), |decor| decor.foldable.to_vec())
}

/// Цвета всего текста `text`, разобранного отдельно.
fn fresh(language: Language, text: &str) -> FileHighlight {
    let parsed = parse(&mut Default::default(), language, text.as_bytes());

    parsed.unwrap().colors
}

/// Взятые работы: разбор и остальное.
fn take(h: &mut Harness) -> (Vec<RunnableWork>, Vec<RunnableWork>) {
    let works = h.exec.take_works().into_iter();

    works.partition(|work| work.queue() == WorkQueue::Highlight)
}

fn run(h: &Harness, works: Vec<RunnableWork>) -> Vec<FinishedWork> {
    works.into_iter().map(|work| work.run(&*h.system)).collect()
}

/// Всё, кроме разбора, - до тишины; разборы - взятыми.
fn all_but_parsing(h: &mut Harness) -> Vec<RunnableWork> {
    let mut held = Vec::new();
    loop {
        let (parses, rest) = take(h);
        held.extend(parses);
        if rest.is_empty() && !h.exec.receive_background() {
            return held;
        }
        let done = run(h, rest);
        h.finish(done);
    }
}

#[test]
fn colours_and_folds_follow_the_edit_until_the_fresh_answer() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
        let (one, other) = (spans(h, "a.rs", 1), spans(h, "a.rs", 3));
        assert!(one.contains(&"b".into()) && other.contains(&"fn".into()));
        // Строка вставлена выше: старое сдвигается вниз, у вставленного цвета нет.
        h.key("Enter");
        let parses = all_but_parsing(h);
        assert_eq!(folds(h, "a.rs"), [(1, 2), (4, 5)]);
        assert_eq!((spans(h, "a.rs", 2), spans(h, "a.rs", 4)), (one, other));
        assert!(spans(h, "a.rs", 0).is_empty());
        // Набранное цвета не берёт, остаток строки сдвигается с текстом.
        h.key("x");
        assert!(h.text("a.rs").starts_with("\nxfn a"));
        assert_eq!(spans(h, "a.rs", 1)[0], "fn");
        let done = run(h, parses);
        h.finish(done);
        // Ответ о прежней ревизии догоняет нынешнюю.
        assert_eq!(folds(h, "a.rs"), [(1, 2), (4, 5)]);
        h.settle();
        let text = h.text("a.rs");
        let tints = decorations(h, "a.rs")
            .unwrap()
            .syntax_colors
            .clone()
            .unwrap();
        assert_eq!(*tints, fresh(Language::Rust, &text));
    });
}

#[test]
fn answer_about_an_older_text_is_shown_moved() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.ask_open("a.rs", false);
        let parses = all_but_parsing(h);
        assert_eq!(parses.len(), 1);
        h.key("Enter");
        assert!(take(h).0.is_empty(), "текст разбирается: второй ждёт");
        let done = run(h, parses);
        h.finish(done);
        assert_eq!(folds(h, "a.rs"), [(1, 2), (4, 5)]);
        assert!(spans(h, "a.rs", 1).contains(&"fn".into()));
        h.parsed();
        h.settle();
        assert_eq!(h.parsed(), ["a.rs"], "нынешний - следом");
    });
}

/// Просьба открыть `names` разом, показать - `shown`.
fn session(h: &mut Harness, names: &[String], shown: &str) {
    for name in names {
        let show = name == shown;
        h.exec.send(TextsMsg::Open {
            path: h.path(name),
            at: None,
            how: OpenParams {
                show,
                ..OpenParams::default()
            },
        });
    }
}

fn names(count: usize) -> Vec<String> {
    (0..count).map(|at| format!("f{at:02}.rs")).collect()
}

/// Очереди работ шагают, пока разбирать есть что; тексты в порядке готовности, по шагам.
fn steps(h: &mut Harness) -> Vec<Vec<String>> {
    let mut order = Vec::new();
    loop {
        let done = h.run_works();
        if done.is_empty() && !h.exec.receive_background() {
            return order;
        }
        h.finish(done);
        order.push(h.parsed());
    }
}

#[test]
fn shown_file_is_coloured_first() {
    // Показанный сеанс открывает первым: остальные прочитаны после него.
    let names = names(30);
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, CODE)).collect();
    in_both_orders(&files, |h| {
        session(h, &names, "f00.rs");
        let order = steps(h);
        assert!(order.iter().all(|step| step.len() <= 4), "{order:?}");
        let order = order.concat();
        assert_eq!(order[0], "f00.rs", "{order:?}");
        assert_eq!(order.len(), 30, "каждый - один раз");
        assert!(names.iter().all(|name| decorations(h, name).is_some()));
    });
}

#[test]
fn tab_shown_later_is_coloured_next() {
    let names = names(12);
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, CODE)).collect();
    in_both_orders(&files, |h| {
        session(h, &names, "f00.rs");
        let held = all_but_parsing(h);
        assert_eq!(held.len(), 4, "остальные ждут");
        let done = run(h, held);
        let first = h.parsed();
        let late: Vec<&String> = names.iter().filter(|it| !first.contains(it)).collect();
        for name in [late[0], late[7], late[3]] {
            h.ask_open(name, false);
        }
        h.finish(done);
        let next = steps(h).concat();
        assert_eq!(next[..3], [late[3], late[7], late[0]].map(Clone::clone));
        assert_eq!(next.len(), 8, "{next:?}");
    });
}

#[test]
fn text_with_the_keys_goes_before_the_neighbour() {
    in_both_orders(&[("a.rs", CODE), ("b.rs", CODE)], |h| {
        for (name, aside) in [("a.rs", false), ("b.rs", true)] {
            h.open(name, aside);
        }
        h.parsed();
        // Грамматики поставлены: спрошены оба.
        for key in ["a.rs", "b.rs"] {
            h.click(&h.text_area(key), 0, 0);
            h.exec.send(HighlightingMsg::Restart);
            assert_eq!(h.run_works().len(), 2);
            assert_eq!(h.parsed()[0], key);
            h.settle();
            h.parsed();
        }
    });
}

#[test]
fn language_switched_off_takes_the_colours_away() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        assert!(decorations(h, "a.rs").is_none());
        h.parsed();
        h.key("x");
        h.settle();
        assert!(h.parsed().is_empty() && decorations(h, "a.rs").is_none());
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        let done = h.run_works();
        // Выключен посреди разбора: ответа не ждут.
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.finish(done);
        assert!(decorations(h, "a.rs").is_none());
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.settle();
        assert!(spans(h, "a.rs", 1).contains(&"b".into()));
    });
}

#[test]
fn missing_grammar_leaves_the_text_plain_until_it_is_installed() {
    in_both_orders(&[("a.rs", CODE), ("b.rs", CODE)], |h| {
        h.no_grammar(Language::Rust);
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.key("x");
        h.settle();
        assert!(decorations(h, "a.rs").is_none() && decorations(h, "b.rs").is_none());
        let failures = || h.see::<ObserverLog>(&()).unwrap().failures.clone();
        assert_eq!(failures(), ["грамматики нет"], "сказано один раз");
        h.exec.send(HighlightingMsg::Restart);
        h.settle();
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
        assert_eq!(folds(h, "b.rs"), [(0, 1), (3, 4)]);
    });
}

#[test]
fn installation_during_a_parse_does_not_trust_its_answer() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.no_grammar(Language::Rust);
        h.ask_open("a.rs", false);
        let parses = all_but_parsing(h);
        let done = run(h, parses);
        h.exec.send(HighlightingMsg::Restart);
        h.finish(done);
        h.settle();
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
    });
}

#[test]
fn panicked_parse_is_reported_and_the_next_edit_is_parsed() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.key("¶");
        h.settle();
        h.key("Ctrl+S");
        h.settle();
        let failures = h.see::<ObserverLog>(&()).unwrap().failures.len();
        assert_eq!(failures, 1, "запись его не повторяет");
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)], "известное цело");
        h.key("Backspace");
        h.settle();
        let tints = decorations(h, "a.rs")
            .unwrap()
            .syntax_colors
            .clone()
            .unwrap();
        assert_eq!(*tints, fresh(Language::Rust, CODE));
    });
}

#[test]
fn colours_of_a_closed_text_are_dropped() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.ask_open("a.rs", false);
        let parses = all_but_parsing(h);
        h.close("a.rs");
        h.ask_open("a.rs", false);
        let again = all_but_parsing(h);
        assert_eq!(again.len(), 1, "прежний разбор нового не держит");
        let done = run(h, parses);
        h.finish(done);
        assert!(decorations(h, "a.rs").is_none());
        let done = run(h, again);
        h.finish(done);
        assert!(decorations(h, "a.rs").is_some());
        h.close("a.rs");
        assert!(decorations(h, "a.rs").is_none());
    });
}

#[test]
fn text_from_the_disk_keeps_the_colours_until_its_own() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.rewrite("a.rs", "// один\nfn e() {\n    f();\n}\n");
        h.watched(&["a.rs"]);
        while h.exec.receive_background() {}
        let parses = all_but_parsing(h);
        assert_eq!(h.text("a.rs").lines().count(), 4);
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
        let done = run(h, parses);
        h.finish(done);
        assert_eq!(folds(h, "a.rs"), [(1, 2)]);
    });
}

#[test]
fn moved_file_is_parsed_in_its_own_language() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.rename("a.rs", "a.txt");
        h.settle();
        assert!(decorations(h, "a.rs").is_none() && decorations(h, "a.txt").is_none());
        h.rename("a.txt", "b.rs");
        h.settle();
        assert_eq!(folds(h, "b.rs"), [(0, 1), (3, 4)]);
    });
}

#[test]
fn text_over_the_limit_is_not_parsed() {
    let long = format!("// {}\n", "x".repeat(Language::Rust.limit() - 4));
    assert_eq!(long.len(), Language::Rust.limit());
    in_both_orders(&[("a.rs", &long)], |h| {
        h.open("a.rs", false);
        assert_eq!(h.parsed(), ["a.rs"]);
        h.key("x");
        h.settle();
        assert!(h.parsed().is_empty() && decorations(h, "a.rs").is_none());
        h.key("Backspace");
        h.settle();
        assert_eq!(h.parsed(), ["a.rs"]);
    });
}

#[test]
fn panicked_owner_keeps_the_colours_and_parses_again() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.panic_at(
            ComponentId::Highlighting,
            crate::exec::ComponentCall::Changed,
            0,
        );
        h.parsed();
        h.key("x");
        h.assert_panicked();
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
        h.settle();
        assert_eq!(h.parsed(), ["a.rs"]);
        let tints = decorations(h, "a.rs")
            .unwrap()
            .syntax_colors
            .clone()
            .unwrap();
        assert_eq!(*tints, fresh(Language::Rust, &h.text("a.rs")));
    });
}

#[test]
fn saving_and_moving_the_caret_parse_nothing() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.key("x");
        h.settle();
        h.parsed();
        for key in ["Ctrl+S", "Down", "Right"] {
            h.key(key);
            h.settle();
        }
        assert!(h.parsed().is_empty());
    });
}

#[test]
fn folded_lines_hide_and_come_back() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        let area = h.text_area("a.rs");
        let shown = |h: &Harness| h.rows(&area).len();
        let (path, before) = (h.path("a.rs"), shown(h));
        let fold = |path: &Path| TextsMsg::Fold {
            path: path.to_owned(),
            head: 3,
            last: 4,
        };
        h.exec.send(fold(&path));
        let rows = h.rows(&area);
        assert!(!rows.iter().any(|row| row.1.contains("d();")), "{rows:?}");
        assert!(rows.iter().any(|row| row.1.contains("b();")));
        // Правка выше: свёрнутое и место свёртки сдвигаются вместе.
        h.key("Enter");
        assert_eq!(folds(h, "a.rs"), [(1, 2), (4, 5)]);
        assert!(!h.rows(&area).iter().any(|row| row.1.contains("d();")));
        h.key("Backspace");
        h.exec.send(fold(&path));
        assert_eq!(shown(h), before);
    });
}

fn tint(h: &mut Harness, name: &str, from_tabs: bool) {
    let path = h.path(name);
    h.exec
        .send(ObserverProbeMsg::AskFileColors(FileColorsRequest {
            path,
            from_tabs,
        }));
}

/// Ответы на вопросы о кусках: число строк с цветами; `None` - цветов нет.
fn tinted(h: &Harness) -> Vec<Option<usize>> {
    let answers = h.see::<ObserverLog>(&()).unwrap().tints.iter();
    let lines = answers.map(|it| match it {
        Reply::Answered(colors) => colors.as_ref().map(|it| it.len()),
        other => panic!("{other:?}"),
    });

    lines.collect()
}

#[test]
fn pieces_of_a_file_on_disk_are_parsed_once_until_it_changes() {
    let long = "// раз\n".repeat(Language::Rust.limit() / 10 + 1);
    in_both_orders(&[("a.rs", CODE), ("b.txt", "b"), ("long.rs", &long)], |h| {
        for name in ["b.txt", "нет.rs", "long.rs"] {
            tint(h, name, false);
            h.settle();
        }
        assert_eq!(tinted(h), [None, None, None]);
        assert!(h.parsed().is_empty());
        for _ in 0..2 {
            tint(h, "a.rs", false);
            h.settle();
        }
        assert_eq!(tinted(h)[3..], [Some(7), Some(7)]);
        assert_eq!(h.parsed(), ["a.rs"]);
        // Файл сменился: сначала прежние, затем свои.
        h.rewrite("a.rs", "fn e() {}\n");
        tint(h, "a.rs", false);
        h.settle();
        assert_eq!(tinted(h)[5..], [Some(7), Some(2)]);
        h.parsed();
        // Грамматики поставлены: прежние цвета не в счёт.
        h.exec.send(HighlightingMsg::Restart);
        tint(h, "a.rs", false);
        h.settle();
        assert_eq!((h.parsed().len(), tinted(h).len()), (1, 8));
    });
}

#[test]
fn pieces_of_an_open_text_take_its_colours() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.parsed();
        tint(h, "a.rs", false);
        assert_eq!(tinted(h), [Some(7)], "на диске то же");
        h.key("Enter");
        h.settle();
        h.parsed();
        tint(h, "a.rs", true);
        assert_eq!(tinted(h), [Some(7), Some(8)], "куски из вкладки");
        assert!(h.parsed().is_empty());
        tint(h, "a.rs", false);
        h.settle();
        assert_eq!(tinted(h)[2..], [Some(7)], "куски с диска");
        assert_eq!(h.parsed(), ["a.rs"]);
    });
}

#[test]
fn pieces_do_not_outrun_the_shown_text() {
    let names = names(8);
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, CODE)).collect();
    in_both_orders(&files, |h| {
        h.open("f00.rs", false);
        h.parsed();
        // Пробел: дополнение не спрашивает сервер, правка ждёт паузы набора.
        h.key(" ");
        for name in &names[1..] {
            tint(h, name, false);
        }
        assert_eq!(h.run_works().len(), 4);
        // Показанный, затем последний спрошенный.
        assert_eq!(h.parsed()[..2], ["f00.rs", "f07.rs"]);
        h.settle();
    });
}

/// Курсор остался за верхом экрана: свернуть - не повод прокручивать к нему.
#[test]
fn folding_does_not_scroll_to_the_caret() {
    in_both_orders(&[("a.rs", &CODE.repeat(20))], |h| {
        h.open("a.rs", false);
        h.wheel(h.at(&h.text_area("a.rs"), 1, 1), 5.0);
        h.wait(2000);
        let path = h.path("a.rs");
        let top = |h: &Harness| h.see::<Viewport>(&path).unwrap().top;
        let before = top(h);
        assert!(before > 5.0);
        h.exec.send(TextsMsg::Fold {
            path: path.clone(),
            head: 18,
            last: 19,
        });
        assert_eq!(top(h), before);
    });
}
