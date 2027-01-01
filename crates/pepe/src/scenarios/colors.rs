//! Подсветка: цвета и свёртки сдвигаются вслед за правкой, показанный файл разбирается первым,
//! цвета кусков файлов приходят и без вкладки.

use std::{path::Path, sync::Arc};

use pepe_lib::{config::settings, lang::syntax::parse};
use pepe_ui::{
    draw::{TextDecorations, parts::Tone},
    syntax::FileHighlight,
    text::{UiText, t},
};

use super::{
    harness::{HEIGHT, Harness, WIDTH, in_both_orders},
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

/// Куски строки, у которых есть цвет.
fn spans(h: &Harness, name: &str, line: usize) -> Vec<String> {
    let text = h.see::<Text>(&h.path(name)).unwrap().snapshot.line(line);
    let colors = decorations(h, name).and_then(|decorations| decorations.syntax_colors.clone());
    let line_colors = colors.map_or(Arc::from([]), |colors| Arc::clone(&colors[line]));

    line_colors
        .iter()
        .map(|&(start, end, _)| text[start as usize..end as usize].to_owned())
        .collect()
}

fn folds(h: &Harness, name: &str) -> Vec<(usize, usize)> {
    decorations(h, name).map_or(Vec::new(), |decorations| decorations.foldable.to_vec())
}

/// Цвета текста `text`, который разобрали отдельно от редактора.
fn parse_colors(language: Language, text: &str) -> FileHighlight {
    let parsed = parse(&mut Default::default(), language, text.as_bytes());

    parsed.unwrap().colors
}

/// Взятые работы: сначала разборы, затем остальные.
fn take_parses(h: &mut Harness) -> (Vec<RunnableWork>, Vec<RunnableWork>) {
    let works = h.exec.take_works().into_iter();

    works.partition(|work| work.queue() == WorkQueue::Highlight)
}

fn run_works(h: &Harness, works: Vec<RunnableWork>) -> Vec<FinishedWork> {
    works.into_iter().map(|work| work.run(&*h.system)).collect()
}

/// Доводит до конца всё, кроме разборов; разборы возвращает невыполненными.
fn work_without_parses(h: &mut Harness) -> Vec<RunnableWork> {
    let mut waiting_parses = Vec::new();
    loop {
        let (parses, rest) = take_parses(h);
        waiting_parses.extend(parses);
        if rest.is_empty() && !h.exec.receive_background() {
            return waiting_parses;
        }
        let finished_works = run_works(h, rest);
        h.finish(finished_works);
    }
}

/// Буква не двигает ни свёрток, ни имён в других строках: списки остаются теми же. Имя на
/// правленой строке сдвигается, а новая строка двигает всё ниже себя.
#[test]
fn letter_leaves_the_lists_of_the_whole_file_alone() {
    let source = "trait A {}\nfn a() {\n    b();\n}\n";
    in_both_orders(&[("a.rs", source)], |h| {
        h.open("a.rs", false);
        let lists = |h: &Harness| {
            let decorations = decorations(h, "a.rs").unwrap();

            (
                Arc::clone(&decorations.foldable),
                Arc::clone(&decorations.interface_names),
            )
        };
        let name_positions = |h: &Harness| {
            let names = lists(h).1;

            (names.iter().map(|name| (name.line, name.column))).collect::<Vec<_>>()
        };
        let (old_folds, old_names) = lists(h);
        assert_eq!(
            (old_folds.to_vec(), name_positions(h)),
            (vec![(1, 2)], vec![(0, 6)])
        );
        h.key("Down");
        h.key("x");
        let (folds, names) = lists(h);
        assert!(Arc::ptr_eq(&folds, &old_folds) && Arc::ptr_eq(&names, &old_names));
        h.key("Up");
        h.key("Home");
        h.key("x");
        assert_eq!(name_positions(h), [(0, 7)]);
        h.key("Home");
        h.key("Enter");
        assert_eq!(
            (lists(h).0.to_vec(), name_positions(h)),
            (vec![(2, 3)], vec![(1, 7)])
        );
    });
}

/// Строка и границы её цвета прежние, сменился только вид: ключевое слово стало комментарием.
#[test]
fn word_that_became_a_comment_is_repainted() {
    in_both_orders(&[("a.rs", "\nfn\n")], |h| {
        h.open("a.rs", false);
        let color_of_word = |h: &Harness| {
            let colors = decorations(h, "a.rs").and_then(|it| it.syntax_colors.clone());

            colors.map(|colors| colors[1].to_vec())
        };
        let keyword = color_of_word(h).unwrap();
        h.type_in("/*");
        h.settle();
        let comment = color_of_word(h).unwrap();
        assert_eq!((spans(h, "a.rs", 1), comment.len()), (vec!["fn".into()], 1));
        assert_ne!(keyword, comment);
    });
}

/// Правленый текст разбирается от прежнего дерева, и цвета его те же, что у разобранного целиком.
#[test]
fn edits_are_parsed_from_the_previous_tree() {
    let source = "#[derive(\n    Debug,\n)]\nstruct A;\n\nfn a() {\n    b(1);\n}\n";
    in_both_orders(&[("a.rs", source)], |h| {
        h.open("a.rs", false);
        assert_eq!(h.partial_parse_count(), 0);
        let same_as_whole = |h: &Harness| {
            let decorations = decorations(h, "a.rs").unwrap();
            let full_parse = parse(
                &mut Default::default(),
                Language::Rust,
                h.text("a.rs").as_bytes(),
            );
            let full_parse = full_parse.unwrap();
            assert_eq!(
                **decorations.syntax_colors.as_ref().unwrap(),
                full_parse.colors
            );
            assert_eq!(*decorations.foldable, full_parse.folds);
        };
        let steps: [&[&str]; 6] = [
            &["Right", "Right", "x"],
            &["Ctrl+End", "/", "*"],
            &["Ctrl+Z", "Ctrl+Z"],
            &["Ctrl+Home", "/", "*", "Enter"],
            &["*", "/", "Ctrl+Alt+Down", "y"],
            &["Backspace", "Ctrl+Z", "Ctrl+Z"],
        ];
        for keys in steps {
            for key in keys {
                h.key(key);
            }
            h.settle();
            same_as_whole(h);
        }
        assert!(h.partial_parse_count() >= steps.len());
        let count = h.partial_parse_count();
        h.grammars_restored();
        h.settle();
        assert_eq!(h.partial_parse_count(), count, "грамматики сменились");
        same_as_whole(h);
    });
}

/// Цвет вида подсветки есть только в теме, а не в списке рисования: кадр всё равно меняется.
#[test]
fn new_colour_of_a_syntax_kind_repaints_the_text() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        let frame = |h: &mut Harness| {
            let size = (WIDTH as usize, HEIGHT as usize);
            let mut pixels = vec![0; size.0 * size.1];
            h.exec.raster(&mut pixels, size);

            pixels
        };
        h.open("a.rs", false);
        let old_frame = frame(h);
        let (settings, problems) = settings::parse("color.keyword.function = #ff0000\n");
        assert!(problems.is_empty(), "{problems:?}");
        h.exec.send(ConfigMsg::Settings(Box::new(settings)));
        assert!(frame(h) != old_frame);
    });
}

#[test]
fn colours_and_folds_follow_the_edit_until_the_fresh_answer() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
        let (first_colors, second_colors) = (spans(h, "a.rs", 1), spans(h, "a.rs", 3));
        assert!(first_colors.contains(&"b".into()) && second_colors.contains(&"fn".into()));
        // Строка вставлена сверху: прежние цвета сдвигаются вниз, у вставленной цвета нет.
        h.key("Enter");
        let parses = work_without_parses(h);
        assert_eq!(folds(h, "a.rs"), [(1, 2), (4, 5)]);
        assert_eq!(
            (spans(h, "a.rs", 2), spans(h, "a.rs", 4)),
            (first_colors, second_colors)
        );
        assert!(spans(h, "a.rs", 0).is_empty());
        // Набранный символ цвета не получает, остаток строки сдвигается вместе с текстом.
        h.key("x");
        assert!(h.text("a.rs").starts_with("\nxfn a"));
        assert_eq!(spans(h, "a.rs", 1)[0], "fn");
        let finished_works = run_works(h, parses);
        h.finish(finished_works);
        // Ответ относится к прежней ревизии и сдвигается к нынешней.
        assert_eq!(folds(h, "a.rs"), [(1, 2), (4, 5)]);
        h.settle();
        let text = h.text("a.rs");
        let colors = decorations(h, "a.rs")
            .unwrap()
            .syntax_colors
            .clone()
            .unwrap();
        assert_eq!(*colors, parse_colors(Language::Rust, &text));
    });
}

#[test]
fn answer_about_an_older_text_is_shown_moved() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.ask_open("a.rs", false);
        let parses = work_without_parses(h);
        assert_eq!(parses.len(), 1);
        h.key("Enter");
        assert!(
            take_parses(h).0.is_empty(),
            "текст разбирается: второй ждёт"
        );
        let finished_works = run_works(h, parses);
        h.finish(finished_works);
        assert_eq!(folds(h, "a.rs"), [(1, 2), (4, 5)]);
        assert!(spans(h, "a.rs", 1).contains(&"fn".into()));
        h.parsed();
        h.settle();
        assert_eq!(h.parsed(), ["a.rs"], "нынешний - следом");
    });
}

/// Просит открыть все файлы `names` сразу и показать `shown_name`.
fn open_files(h: &mut Harness, names: &[String], shown_name: &str) {
    for name in names {
        let show = name == shown_name;
        h.exec.send(TextsMsg::Open {
            path: h.path(name),
            at: None,
            params: OpenParams {
                show,
                ..OpenParams::default()
            },
        });
    }
}

fn file_names(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("f{index:02}.rs")).collect()
}

/// Исполняет работы круг за кругом, пока есть что разбирать. Возвращает имена разобранных файлов по
/// кругам.
fn parsed_by_rounds(h: &mut Harness) -> Vec<Vec<String>> {
    let mut rounds = Vec::new();
    loop {
        let finished_works = h.run_works();
        if finished_works.is_empty() && !h.exec.receive_background() {
            return rounds;
        }
        h.finish(finished_works);
        rounds.push(h.parsed());
    }
}

#[test]
fn shown_file_is_coloured_first() {
    // Сеанс открывает показанный файл первым, остальные читаются после него.
    let names = file_names(30);
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, CODE)).collect();
    in_both_orders(&files, |h| {
        open_files(h, &names, "f00.rs");
        let rounds = parsed_by_rounds(h);
        assert!(rounds.iter().all(|round| round.len() <= 4), "{rounds:?}");
        let order = rounds.concat();
        assert_eq!(order[0], "f00.rs", "{order:?}");
        assert_eq!(order.len(), 30, "каждый - один раз");
        assert!(names.iter().all(|name| decorations(h, name).is_some()));
    });
}

#[test]
fn tab_shown_later_is_coloured_next() {
    let names = file_names(12);
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, CODE)).collect();
    in_both_orders(&files, |h| {
        open_files(h, &names, "f00.rs");
        let parses = work_without_parses(h);
        assert_eq!(parses.len(), 4, "остальные ждут");
        let finished_works = run_works(h, parses);
        let parsed_first = h.parsed();
        let waiting: Vec<&String> = names
            .iter()
            .filter(|it| !parsed_first.contains(it))
            .collect();
        for name in [waiting[0], waiting[7], waiting[3]] {
            h.ask_open(name, false);
        }
        h.finish(finished_works);
        let parsed_next = parsed_by_rounds(h).concat();
        assert_eq!(
            parsed_next[..3],
            [waiting[3], waiting[7], waiting[0]].map(Clone::clone)
        );
        assert_eq!(parsed_next.len(), 8, "{parsed_next:?}");
    });
}

#[test]
fn text_with_the_keys_goes_before_the_neighbour() {
    in_both_orders(&[("a.rs", CODE), ("b.rs", CODE)], |h| {
        for (name, is_aside) in [("a.rs", false), ("b.rs", true)] {
            h.open(name, is_aside);
        }
        h.parsed();
        // После установки грамматик о цветах спрашивают оба текста.
        for name in ["a.rs", "b.rs"] {
            h.click(&h.text_area(name), 0, 0);
            h.grammars_restored();
            assert_eq!(h.run_works().len(), 2);
            assert_eq!(h.parsed()[0], name);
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
        let finished_works = h.run_works();
        // Язык выключен посреди разбора: ответ уже не нужен.
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.finish(finished_works);
        assert!(decorations(h, "a.rs").is_none());
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.settle();
        assert!(spans(h, "a.rs", 1).contains(&"b".into()));
    });
}

#[test]
fn missing_grammar_leaves_the_text_plain_until_it_is_restored() {
    in_both_orders(&[("a.rs", CODE), ("b.rs", CODE)], |h| {
        h.no_grammar(Language::Rust);
        h.open("a.rs", false);
        h.open("b.rs", false);
        assert_eq!(h.notice(), Some((t(UiText::NoGrammar), Tone::Error)));
        h.key("x");
        h.settle();
        assert_eq!(h.notice(), None, "сказано один раз");
        for name in ["a.rs", "b.rs"] {
            assert!(decorations(h, name).is_none() || spans(h, name, 1).is_empty());
        }
        h.exec.send(HighlightingMsg::CheckGrammars);
        h.settle();
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
        assert_eq!(folds(h, "b.rs"), [(0, 1), (3, 4)]);
    });
}

/// Повреждённый набор восстанавливается в фоне: ход видно в строке состояния, а окошка и сообщений
/// нет. Целый набор только сверяется.
#[test]
fn broken_grammars_are_restored_in_the_background() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.exec.send(HighlightingMsg::CheckGrammars);
        h.settle();
        assert_eq!((h.grammar_restores(), h.notice()), (0, None));
        h.no_grammar(Language::Rust);
        h.exec.send(HighlightingMsg::CheckGrammars);
        h.ask_open("a.rs", false);
        let finished_works = h.run_works();
        assert!(!h.query_works().contains(&UiText::WorkRestoringGrammars));
        h.finish(finished_works);
        assert!(h.query_works().contains(&UiText::WorkRestoringGrammars));
        h.settle();
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
        assert_eq!((h.title(), h.notice()), (None, None));
        assert_eq!((h.grammar_restores(), h.query_works()), (1, vec![]));
    });
}

/// Набор не восстановить: об этом говорит одно сообщение, а не каждый файл, и окошка нет.
#[test]
fn grammars_that_cannot_be_restored_are_reported_once() {
    in_both_orders(&[("a.rs", CODE), ("b.rs", CODE)], |h| {
        h.no_grammar(Language::Rust);
        h.refuse_grammar_restore(UiText::ReinstallEditor.into());
        h.exec.send(HighlightingMsg::CheckGrammars);
        h.open("a.rs", false);
        let expected_text = "подсветка выключена (Rust): переустановите PepeCode";
        assert_eq!(h.notice(), Some((expected_text, Tone::Error)));
        assert_eq!(h.title(), None);
        h.key("x");
        h.open("b.rs", false);
        h.settle();
        assert_eq!((h.notice(), h.title()), (None, None));
        assert_eq!(h.grammar_restores(), 1);
    });
}

/// Разбор отказал, пока набор сверялся, а набор цел: ошибка не теряется.
#[test]
fn failure_during_the_check_is_told_after_it() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.refuse_parse(Language::Rust);
        h.ask_open("a.rs", false);
        let parses = work_without_parses(h);
        let finished_works = run_works(h, parses);
        h.exec.send(HighlightingMsg::CheckGrammars);
        h.finish(finished_works);
        assert_eq!(h.notice(), None, "сверка ещё идёт");
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::NoGrammar), Tone::Error)));
        assert_eq!(h.grammar_restores(), 0);
    });
}

/// Сверку, прерванную сбросом, начинают снова.
#[test]
fn check_goes_on_after_the_reset() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.refuse_parse(Language::Rust);
        h.exec.send(HighlightingMsg::CheckGrammars);
        h.exec.panic_component(ComponentId::Highlighting);
        h.open("a.rs", false);
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::NoGrammar), Tone::Error)));
        assert_eq!(h.grammar_restores(), 0);
    });
}

/// Первым разобран текст для сравнения: о сбое грамматики скажет вкладка, а не он.
#[test]
fn missing_grammar_is_reported_after_a_foreign_text_too() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.no_grammar(Language::Rust);
        let path = h.path("a.rs");
        let old_text = pepe_core::Buffer::decoded(&path, CODE.as_bytes(), None).snapshot();
        h.exec
            .send(ObserverProbeMsg::AskFileColors(FileColorsRequest {
                path,
                from_tabs: false,
                text: Some(old_text),
            }));
        h.settle();
        assert_eq!(h.notice(), None);
        h.open("a.rs", false);
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::NoGrammar), Tone::Error)));
    });
}

#[test]
fn restoring_during_a_parse_does_not_trust_its_answer() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.no_grammar(Language::Rust);
        h.ask_open("a.rs", false);
        let parses = work_without_parses(h);
        let finished_works = run_works(h, parses);
        h.grammars_restored();
        h.finish(finished_works);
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
        assert_eq!(h.notice(), Some((t(UiText::HighlightStopped), Tone::Error)));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.notice(), None, "запись его не повторяет");
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)], "известное цело");
        h.key("Backspace");
        h.settle();
        let colors = decorations(h, "a.rs")
            .unwrap()
            .syntax_colors
            .clone()
            .unwrap();
        assert_eq!(*colors, parse_colors(Language::Rust, CODE));
    });
}

#[test]
fn colours_of_a_closed_text_are_dropped() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.ask_open("a.rs", false);
        let parses = work_without_parses(h);
        h.close("a.rs");
        h.ask_open("a.rs", false);
        let new_parses = work_without_parses(h);
        assert_eq!(new_parses.len(), 1, "прежний разбор нового не держит");
        let finished_works = run_works(h, parses);
        h.finish(finished_works);
        assert!(decorations(h, "a.rs").is_none());
        let finished_works = run_works(h, new_parses);
        h.finish(finished_works);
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
        h.receive_all();
        let parses = work_without_parses(h);
        assert_eq!(h.text("a.rs").lines().count(), 4);
        assert_eq!(folds(h, "a.rs"), [(0, 1), (3, 4)]);
        let finished_works = run_works(h, parses);
        h.finish(finished_works);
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
        let colors = decorations(h, "a.rs")
            .unwrap()
            .syntax_colors
            .clone()
            .unwrap();
        assert_eq!(*colors, parse_colors(Language::Rust, &h.text("a.rs")));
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
        let row_count = |h: &Harness| h.rows(&area).len();
        let (path, count_before) = (h.path("a.rs"), row_count(h));
        let fold = |path: &Path| TextsMsg::Fold {
            path: path.to_owned(),
            head: 3,
            last: 4,
        };
        h.exec.send(fold(&path));
        let rows = h.rows(&area);
        assert!(!rows.iter().any(|row| row.1.contains("d();")), "{rows:?}");
        assert!(rows.iter().any(|row| row.1.contains("b();")));
        // Правка выше свёртки сдвигает и саму свёртку, и её место.
        h.key("Enter");
        assert_eq!(folds(h, "a.rs"), [(1, 2), (4, 5)]);
        assert!(!h.rows(&area).iter().any(|row| row.1.contains("d();")));
        h.key("Backspace");
        h.exec.send(fold(&path));
        assert_eq!(row_count(h), count_before);
    });
}

fn ask_colors(h: &mut Harness, name: &str, from_tabs: bool) {
    let path = h.path(name);
    h.exec
        .send(ObserverProbeMsg::AskFileColors(FileColorsRequest {
            path,
            from_tabs,
            text: None,
        }));
}

/// По каждому ответу о цветах кусков - число строк с цветами; `None` - цветов нет.
fn answered_line_counts(h: &Harness) -> Vec<Option<usize>> {
    let answers = h.see::<ObserverLog>(&()).unwrap().tints.iter();
    let lines = answers.map(|it| match it {
        Reply::Answered(colors) => colors.as_ref().map(|it| it.len()),
        other => panic!("{other:?}"),
    });

    lines.collect()
}

/// Язык файла, которого не видно по имени, узнаётся по прочитанному, а чужой текст - по нему самому.
#[test]
fn pieces_are_colored_by_the_language_of_their_text() {
    in_both_orders(&[("a.tpl", "{\"a\": 1}"), ("b.tpl", "слова")], |h| {
        for name in ["a.tpl", "b.tpl"] {
            ask_colors(h, name, false);
            h.settle();
        }
        let path = h.path("b.tpl");
        let text = pepe_core::Buffer::decoded(&path, b"{{ .a }}", None).snapshot();
        h.exec
            .send(ObserverProbeMsg::AskFileColors(FileColorsRequest {
                path,
                from_tabs: false,
                text: Some(text),
            }));
        h.settle();
        assert_eq!(answered_line_counts(h), [Some(1), None, Some(1)]);
    });
}

#[test]
fn pieces_of_a_file_on_disk_are_parsed_once_until_it_changes() {
    let long = "// раз\n".repeat(Language::Rust.limit() / 10 + 1);
    in_both_orders(&[("a.rs", CODE), ("b.txt", "b"), ("long.rs", &long)], |h| {
        for name in ["b.txt", "нет.rs", "long.rs"] {
            ask_colors(h, name, false);
            h.settle();
        }
        assert_eq!(answered_line_counts(h), [None, None, None]);
        assert!(h.parsed().is_empty());
        for _ in 0..2 {
            ask_colors(h, "a.rs", false);
            h.settle();
        }
        assert_eq!(answered_line_counts(h)[3..], [Some(7), Some(7)]);
        assert_eq!(h.parsed(), ["a.rs"]);
        // Файл изменился: сначала приходят прежние цвета, затем новые.
        h.rewrite("a.rs", "fn e() {}\n");
        ask_colors(h, "a.rs", false);
        h.settle();
        assert_eq!(answered_line_counts(h)[5..], [Some(7), Some(2)]);
        assert_eq!(h.parsed(), ["a.rs"]);
        // После установки грамматик прежние цвета не годятся.
        h.grammars_restored();
        ask_colors(h, "a.rs", false);
        h.settle();
        assert_eq!(h.parsed(), ["a.rs"]);
        assert_eq!(answered_line_counts(h)[7..], [Some(2)]);
    });
}

#[test]
fn pieces_of_an_open_text_take_its_colours() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.parsed();
        ask_colors(h, "a.rs", false);
        assert_eq!(answered_line_counts(h), [Some(7)], "на диске то же");
        h.key("Enter");
        h.settle();
        h.parsed();
        ask_colors(h, "a.rs", true);
        assert_eq!(
            answered_line_counts(h),
            [Some(7), Some(8)],
            "куски из вкладки"
        );
        assert!(h.parsed().is_empty());
        ask_colors(h, "a.rs", false);
        h.settle();
        assert_eq!(answered_line_counts(h)[2..], [Some(7)], "куски с диска");
        assert_eq!(h.parsed(), ["a.rs"]);
    });
}

#[test]
fn pieces_do_not_outrun_the_shown_text() {
    let names = file_names(8);
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, CODE)).collect();
    in_both_orders(&files, |h| {
        h.open("f00.rs", false);
        h.parsed();
        // После пробела дополнение не спрашивает сервер, а разбор ждёт паузы набора.
        h.key(" ");
        for name in &names[1..] {
            ask_colors(h, name, false);
        }
        let finished_works = h.run_works();
        assert_eq!(
            finished_works.len(),
            WorkQueue::Highlight.limit(),
            "разборов не больше, чем идёт одновременно"
        );
        // Сначала разбирается показанный файл, затем тот, о котором спросили последним.
        assert_eq!(h.parsed()[..2], ["f00.rs", "f07.rs"]);
        h.finish(finished_works);
        h.settle();
        let line_count = CODE.split('\n').count();
        assert_eq!(
            answered_line_counts(h),
            vec![Some(line_count); 7],
            "ответ о каждом"
        );
    });
}

/// Свёртка не прокручивает текст к курсору, который остался выше экрана.
#[test]
fn folding_does_not_scroll_to_the_caret() {
    in_both_orders(&[("a.rs", &CODE.repeat(20))], |h| {
        h.open("a.rs", false);
        h.wheel(h.at(&h.text_area("a.rs"), 1, 1), 5.0);
        h.wait(2000);
        let path = h.path("a.rs");
        let top = |h: &Harness| h.see::<Viewport>(&path).unwrap().top;
        let top_before = top(h);
        assert!(top_before > 5.0);
        let shows_line = |h: &Harness, line: usize| {
            let rows = &h.see::<Viewport>(&path).unwrap().rows;

            rows.iter().any(|row| row.line == line)
        };
        assert!(shows_line(h, 19));
        h.exec.send(TextsMsg::Fold {
            path: path.clone(),
            head: 18,
            last: 19,
        });
        assert!(!shows_line(h, 19), "строка свёрнута");
        assert_eq!(top(h), top_before);
    });
}
