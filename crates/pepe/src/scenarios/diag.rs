//! Замечания, проверки, исправления: замечания серверов и своих проверок у текста и у имён,
//! подсказка замечания под указателем, отметки у полосы, очередь проверок, Alt+Enter.

use std::time::Duration;

use pepe_core::TextPosition;
use pepe_lib::{
    config::settings::Check,
    diag::{Problem, checks::EDIT_PAUSE},
    editor::scroll::{BAR_FADE, BAR_VISIBLE_TIME},
    lsp,
};
use pepe_ui::{
    draw::{Item, TextDecorations},
    text::{UiText, t},
};
use serde_json::{Value, json};

use super::harness::{self, Harness, default_capabilities, in_both_orders};
use crate::{
    config::msg::ConfigMsg,
    diag::view::HoveredProblem,
    exec::{
        ComponentId,
        view::{AreaId, AreaKey},
    },
    files::view::{FileDecorations, FileDecorationsView, TREE},
    panes::view::tab_bar_area,
    system::ServerEvent,
    texts::{
        msg::TextsMsg,
        view::{Caret, Decorations, Text},
    },
};

const FILES: &[(&str, &str)] = &[
    ("a.rs", "fn a() {\n    b();\n}\n"),
    ("b.rs", "TODO b\n"),
    ("a.txt", "слово\n"),
    ("упадёт.rs", "TODO c\n"),
];

const ACTION: &str = "textDocument/codeAction";

fn at(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

/// Оформление замечаний текста `name`.
fn decorations(h: &Harness, name: &str) -> TextDecorations {
    let id = (ComponentId::Diag, h.path(name));

    h.see::<Decorations>(&id).cloned().unwrap_or_default()
}

/// Подчёркнутые места текста `name`: строка, начало, конец, ошибка ли.
fn underlined(h: &Harness, name: &str) -> Vec<(usize, usize, usize, bool)> {
    decorations(h, name).problems.to_vec()
}

/// Файлы с волной под именем: имя и ошибка ли.
fn flagged(h: &Harness) -> Vec<(String, bool)> {
    let Some(FileDecorationsView::Problems(list)) = h.see::<FileDecorations>(&ComponentId::Diag)
    else {
        return Vec::new();
    };
    let name = |path: &std::path::PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();

    list.iter()
        .map(|(path, error)| (name(path), *error))
        .collect()
}

fn fault(h: &Harness) -> Option<(String, bool)> {
    h.see::<HoveredProblem>(&())
        .map(|fault| (fault.text.clone(), fault.is_error))
}

/// Ошибка сервера в строке `line` от `from` до `to` (в UTF-16).
fn problem(line: usize, (from, to): (usize, usize), message: &str) -> Problem {
    Problem {
        start: at(line, from),
        end: at(line, to),
        is_error: true,
        message: message.into(),
        code: None,
    }
}

/// Сервер сказал замечания `problems` о нынешнем тексте `name`.
fn say(h: &mut Harness, name: &str, problems: &[Problem]) {
    let path = h.path(name);
    let revision = h.see::<Text>(&path).map(|text| text.revision());
    h.signal(|| ServerEvent::Problems {
        path: path.clone(),
        revision,
        problems: problems.to_vec(),
    });
    while h.exec.receive_background() {}
}

/// Своя проверка `.rs`: строки с `TODO`.
fn checking(h: &mut Harness, whole: bool) {
    h.configure(|settings| {
        settings.checks.push(Check {
            name: "todo".into(),
            command: "grep -Hn TODO".into(),
            extensions: vec!["rs".into()],
            enabled: true,
        });
        settings.whole_project = whole;
    });
}

/// Набор затих, проверка прошла.
fn checks_off(h: &mut Harness) {
    h.advance_and_wake(EDIT_PAUSE);
    h.settle();
}

#[test]
fn problems_of_the_server_are_underlined_marked_and_flag_the_name() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        say(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        assert_eq!(underlined(h, "a.rs"), [(1, 4, 5, true)]);
        let starts = decorations(h, "a.rs").problem_lines;
        assert_eq!((starts[0].line, &*starts[0].text), (1, "не найдено b"));
        assert_eq!(flagged(h), [("a.rs".into(), true)]);
        say(h, "a.rs", &[]);
        assert!(underlined(h, "a.rs").is_empty());
        assert!(flagged(h).is_empty());
    });
}

#[test]
fn places_of_the_server_are_shown_in_characters() {
    in_both_orders(&[("a.rs", "let ё😀 = x;\n")], |h| {
        h.open("a.rs", false);
        // 😀 - две единицы UTF-16.
        say(h, "a.rs", &[problem(0, (10, 11), "x")]);
        assert_eq!(underlined(h, "a.rs"), [(0, 9, 10, true)]);
    });
}

#[test]
fn problems_follow_the_edits() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        say(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        h.key("Enter");
        assert_eq!(underlined(h, "a.rs"), [(2, 4, 5, true)]);
        h.key("Ctrl+Z");
        assert_eq!(underlined(h, "a.rs"), [(1, 4, 5, true)]);
    });
}

/// Замечания о прежнем открытии текста: журнал нынешнего их ревизию не помнит - мест нет, а не
/// прежние места.
#[test]
fn problems_about_a_closed_opening_wait_for_fresh_ones() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let path = h.path("a.rs");
        let old = h.see::<Text>(&path).map(|text| text.revision());
        h.exec.send(TextsMsg::CloseDiscarding {
            paths: vec![path.clone()],
        });
        h.open("a.rs", false);
        h.signal(|| ServerEvent::Problems {
            path: path.clone(),
            revision: old,
            problems: vec![problem(1, (4, 5), "не найдено b")],
        });
        while h.exec.receive_background() {}
        assert!(underlined(h, "a.rs").is_empty());
        say(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        assert_eq!(underlined(h, "a.rs"), [(1, 4, 5, true)]);
    });
}

#[test]
fn dead_server_takes_its_problems_away() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        say(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        h.servers_die();
        h.settle();
        assert!(underlined(h, "a.rs").is_empty());
        assert!(flagged(h).is_empty());
    });
}

#[test]
fn own_check_runs_when_typing_is_quiet_on_the_copy_of_the_text() {
    in_both_orders(FILES, |h| {
        checking(h, false);
        assert_eq!(h.check_job_count(), 1, "область проекта");
        h.open("a.rs", false);
        checks_off(h);
        assert!(underlined(h, "a.rs").is_empty());
        assert_eq!(h.check_job_count(), 2, "открытый файл проверен с диска");
        h.key("Ctrl+Home");
        h.type_in("// TODO");
        h.key("Enter");
        h.advance_and_wake(EDIT_PAUSE / 2);
        h.settle();
        assert_eq!(h.check_job_count(), 2, "набор не затих");
        checks_off(h);
        assert_eq!(h.check_job_count(), 3);
        assert_eq!(underlined(h, "a.rs"), [(0, 0, usize::MAX, false)]);
        let starts = decorations(h, "a.rs").problem_lines;
        assert_eq!(&*starts[0].text, "todo: // TODO");
        assert_eq!(flagged(h), [("a.rs".into(), false)]);
        h.key("Ctrl+Home");
        h.key("Enter");
        assert_eq!(underlined(h, "a.rs")[0].0, 1, "едет за правкой");
    });
}

#[test]
fn checks_of_former_settings_are_dropped() {
    in_both_orders(FILES, |h| {
        checking(h, false);
        h.open("a.rs", false);
        h.key("Ctrl+Home");
        h.type_in("// TODO");
        h.advance_and_wake(EDIT_PAUSE);
        let done = h.run_works();
        // Новые проверки файлов `.rs` не берут.
        h.configure(|settings| {
            settings.checks.push(Check {
                name: "todo".into(),
                command: "grep -Hn TODO".into(),
                extensions: vec!["py".into()],
                enabled: true,
            });
        });
        h.finish(done);
        h.settle();
        assert!(underlined(h, "a.rs").is_empty());
        assert!(flagged(h).is_empty());
    });
}

#[test]
fn own_problems_of_a_closed_file_stay_in_the_tree_and_the_server_ones_go() {
    in_both_orders(FILES, |h| {
        checking(h, false);
        h.open("b.rs", false);
        h.type_in(" ");
        h.key("Ctrl+S");
        checks_off(h);
        assert_eq!(flagged(h), [("b.rs".into(), false)]);
        h.key("Ctrl+W");
        h.settle();
        assert_eq!(
            flagged(h),
            [("b.rs".into(), false)],
            "замечания о файле на диске"
        );
        h.open("a.rs", false);
        say(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        assert_eq!(flagged(h), [("a.rs".into(), true), ("b.rs".into(), false)]);
        h.key("Ctrl+W");
        h.settle();
        assert_eq!(flagged(h), [("b.rs".into(), false)]);
    });
}

#[test]
fn foreign_change_on_the_disk_checks_the_changed_file() {
    in_both_orders(FILES, |h| {
        checking(h, true);
        h.settle();
        h.rewrite("b.rs", "x\nTODO c\n");
        h.watched(&["b.rs"]);
        h.settle();
        assert_eq!(flagged(h), [("b.rs".into(), false)]);
        h.open("b.rs", false);
        assert_eq!(underlined(h, "b.rs"), [(1, 0, usize::MAX, false)]);
    });
}

#[test]
fn lost_check_frees_the_queue() {
    in_both_orders(FILES, |h| {
        checking(h, false);
        h.open("b.rs", false);
        h.open("упадёт.rs", false);
        checks_off(h);
        let step = Duration::from_millis(100);
        h.type_in("x");
        h.advance_and_wake(step);
        h.open("b.rs", false);
        h.type_in("y");
        // Прогон `упадёт.rs` начат, `b.rs` ждёт его.
        h.advance_and_wake(EDIT_PAUSE - step / 2);
        h.advance_and_wake(step);
        h.settle();
        assert_eq!(flagged(h), [("b.rs".into(), false)]);
    });
}

#[test]
fn tip_shows_the_problems_under_the_pointer_and_a_key_takes_it_off() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        say(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        h.point("a.rs", 1, 4);
        h.settle();
        assert_eq!(fault(h), Some(("не найдено b".into(), true)));
        h.point("a.rs", 1, 6);
        h.settle();
        assert_eq!(fault(h), None);
        h.point("a.rs", 1, 4);
        h.settle();
        h.key("Right");
        assert_eq!(fault(h), None);
    });
}

/// Окошко замечания без подсказки о слове стоит под началом слова под указателем; не на
/// слове - у указателя.
#[test]
fn tip_stands_under_the_start_of_the_pointed_word() {
    in_both_orders(&[("a.rs", "fn a() {\n    beta(gamma);\n}\n")], |h| {
        // Подсказки о слове нет: окошко - одно замечание.
        h.answers_with("textDocument/hover", |_| Value::Null);
        h.open("a.rs", false);
        say(h, "a.rs", &[problem(1, (0, 16), "не найдено beta")]);
        let card = |h: &Harness| {
            let tip = AreaKey {
                component: ComponentId::Hints,
                area: AreaId::InfoPopup,
            };
            crate::exec::place_of(&h.exec, &tip).filter(|it| !it.is_empty())
        };
        let area = h.text_area("a.rs");
        let (start, pointer) = (h.at(&area, 1, 4), h.at(&area, 1, 7));
        h.point("a.rs", 1, 7);
        h.settle();
        assert!(fault(h).is_some());
        let under_word = card(h).expect("окошко");
        assert!(
            under_word.x <= start.x && start.x - under_word.x < 8.0,
            "{under_word:?} {start:?}"
        );
        assert!(under_word.y > pointer.y);
        // Другое слово того же замечания: окошко - под его началом.
        let gamma = h.at(&area, 1, 9);
        h.point("a.rs", 1, 11);
        h.settle();
        let under_gamma = card(h).expect("окошко");
        assert!(
            under_gamma.x <= gamma.x && gamma.x - under_gamma.x < 8.0,
            "{under_gamma:?} {gamma:?}"
        );
        // Тот же текст окошко не двигает: сперва указатель уходит с замечания.
        h.point("a.rs", 2, 0);
        h.settle();
        assert!(fault(h).is_none());
        let space = h.at(&area, 1, 1);
        h.point("a.rs", 1, 1);
        h.settle();
        assert!(fault(h).is_some());
        let at_pointer = card(h).expect("окошко");
        assert!(
            (at_pointer.x - space.x).abs() < 0.01,
            "у указателя: {at_pointer:?} {space:?}"
        );
    });
}

#[test]
fn mark_of_the_line_tells_its_problems_and_takes_the_caret_to_the_first_error() {
    let long: String = (0..100).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.rs", &long)], |h| {
        h.open("a.rs", false);
        let warning = Problem {
            is_error: false,
            ..problem(60, (1, 2), "второе")
        };
        say(h, "a.rs", &[warning, problem(60, (3, 4), "первое")]);
        let mark = h.problem_mark("a.rs", 60);
        h.exec.move_pointer(mark);
        h.settle();
        assert_eq!(fault(h), Some(("первое · второе".into(), true)));
        h.click_at(mark, crate::exec::input::Button::Left);
        h.settle();
        let caret = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
        assert_eq!(caret, at(60, 3));
    });
}

/// Сервер Rust отдаёт исправления; курсор - у замечания.
fn fixable(h: &mut Harness) {
    let mut able = default_capabilities();
    let all = able.pointer_mut("/result/capabilities").unwrap();
    all["codeActionProvider"] = json!(true);
    h.set_initialize_result(Some(able));
    h.open("a.rs", false);
    say(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
    h.click(&h.text_area("a.rs"), 1, 4);
}

/// Исправление `title` вставляет `text` в начало файла `name`; `edit: false` - правки нет.
fn fix(h: &Harness, title: &str, text: &str, edit: bool) -> Value {
    let uri = lsp::uri(&h.path("a.rs"));
    let at = json!({"line": 0, "character": 0});
    let insert = json!({"range": {"start": at, "end": at}, "newText": text});
    let changes = json!({"changes": {uri.as_str(): [insert]}});

    match edit {
        true => json!({"title": title, "kind": "quickfix", "edit": changes}),
        false => json!({"title": title, "kind": "quickfix", "data": changes}),
    }
}

#[test]
fn alt_enter_asks_the_server_with_its_problems_and_the_selected_fix_edits_the_text() {
    in_both_orders(FILES, |h| {
        fixable(h);
        let answer = json!([fix(h, "Объявить b", "fn b() {}\n", true), {"title": "Другое", "kind": "refactor"}]);
        h.answers(ACTION, Ok(answer));
        h.key("Alt+Enter");
        h.settle();
        let heard = h.take_requests(ACTION);
        assert_eq!(
            heard[0]["context"]["diagnostics"][0]["message"],
            "не найдено b"
        );
        assert!(h.popup(AreaId::Menu), "одно исправление - тоже список");
        assert_eq!(
            h.text("a.rs"),
            "fn a() {\n    b();\n}\n",
            "само не применяется"
        );
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "fn b() {}\nfn a() {\n    b();\n}\n");
        h.key("Ctrl+Z");
        assert_eq!(
            h.text("a.rs"),
            "fn a() {\n    b();\n}\n",
            "одним шагом отмены"
        );
    });
}

#[test]
fn fix_without_its_edit_is_finished_by_the_server() {
    in_both_orders(FILES, |h| {
        fixable(h);
        h.answers(ACTION, Ok(json!([fix(h, "Объявить b", "", false)])));
        let done = json!({"title": "Объявить b", "edit": fix(h, "", "fn b() {}\n", true)["edit"]});
        h.answers("codeAction/resolve", Ok(done));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.take_requests("codeAction/resolve").len(), 1);
        assert_eq!(h.text("a.rs"), "fn b() {}\nfn a() {\n    b();\n}\n");
    });
}

#[test]
fn fix_of_the_former_text_is_dropped() {
    in_both_orders(FILES, |h| {
        fixable(h);
        h.answers(
            ACTION,
            Ok(json!([fix(h, "Объявить b", "fn b() {}\n", true)])),
        );
        h.key("Alt+Enter");
        h.type_in("y");
        h.settle();
        assert!(!h.popup(AreaId::Menu), "ответ о прежнем тексте");
        assert_eq!(h.text("a.rs"), "fn a() {\n    yb();\n}\n");
    });
}

#[test]
fn selected_fix_of_the_former_text_is_not_applied() {
    in_both_orders(FILES, |h| {
        fixable(h);
        h.answers(ACTION, Ok(json!([fix(h, "Объявить b", "", false)])));
        h.answers("codeAction/resolve", Err("занят"));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "fn a() {\n    b();\n}\n");
    });
}

#[test]
fn alt_enter_without_a_language_asks_nobody() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Alt+Enter");
        h.settle();
        assert!(h.take_requests(ACTION).is_empty());
        assert!(!h.popup(AreaId::Menu));
    });
}

/// Подсказка переходов у курсора: её строки.
fn tip_at_the_caret(h: &Harness) -> Vec<String> {
    let tip = AreaKey {
        component: ComponentId::Nav,
        area: AreaId::InfoPopup,
    };
    let drawn = h.exec.drawn(&tip).flat_map(harness::lines);

    drawn.map(|(_, text)| text).collect()
}

/// Исправлять нечего - подсказка у курсора: у текста без языка и у пустого ответа
/// сервера; клавиша её убирает.
#[test]
fn nothing_to_fix_is_reported_at_the_caret() {
    in_both_orders(FILES, |h| {
        let nothing = vec![t(UiText::NothingToFix).to_owned()];
        h.open("a.txt", false);
        h.key("Alt+Enter");
        h.settle();
        assert_eq!(tip_at_the_caret(h), nothing);
        h.key("Right");
        h.settle();
        assert!(tip_at_the_caret(h).is_empty(), "клавиша гасит");
        fixable(h);
        h.answers(ACTION, Ok(json!([])));
        h.key("Alt+Enter");
        h.settle();
        assert_eq!(tip_at_the_caret(h), nothing);
    });
}

#[test]
fn reset_keeps_the_problems_and_the_queue() {
    in_both_orders(FILES, |h| {
        checking(h, false);
        h.open("b.rs", false);
        h.type_in("x");
        h.advance_and_wake(EDIT_PAUSE);
        h.exec.panic_component(ComponentId::Diag);
        h.settle();
        assert_eq!(flagged(h), [("b.rs".into(), false)], "итог прогона дошёл");
        h.exec.send(ConfigMsg::Settings(Box::default()));
        h.settle();
        assert!(flagged(h).is_empty());
    });
}

/// Волн под именами в полосе вкладок и в дереве.
fn waves(h: &Harness) -> (usize, usize) {
    let count = |area| {
        let wave = |item: &&Item| matches!(item, Item::Squiggle { .. });
        let lists = h.exec.drawn(&area);

        lists
            .map(|list| list.items().iter().filter(wave).count())
            .sum()
    };

    (count(tab_bar_area(false)), count(TREE))
}

#[test]
fn names_with_problems_are_waved_in_the_tabs_and_the_tree() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("Alt+1");
        h.settle();
        assert_eq!(waves(h), (0, 0));
        say(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        h.settle();
        assert_eq!(waves(h), (1, 1));
    });
}

#[test]
fn error_mark_is_over_the_warning_mark_next_to_it() {
    let long: String = (0..100).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.rs", &long)], |h| {
        h.open("a.rs", false);
        let warning = Problem {
            is_error: false,
            ..problem(60, (1, 2), "предупреждение")
        };
        say(h, "a.rs", &[warning, problem(61, (3, 4), "ошибка")]);
        assert_eq!(flagged(h), [("a.rs".into(), true)]);
        let mark = h.problem_mark("a.rs", 60);
        let both = crate::exec::view::Point {
            y: mark.y + 2.0,
            ..mark
        };
        h.click_at(both, crate::exec::input::Button::Left);
        h.settle();
        let caret = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
        assert_eq!(caret, at(61, 3));
    });
}

#[test]
fn check_waits_for_the_typing_and_not_for_other_changes_of_the_text() {
    in_both_orders(FILES, |h| {
        checking(h, false);
        h.open("a.rs", false);
        checks_off(h);
        let before = h.check_job_count();
        h.type_in("x");
        h.advance_and_wake(EDIT_PAUSE / 2);
        h.key("Alt+Z");
        h.advance_and_wake(EDIT_PAUSE / 2);
        h.settle();
        assert_eq!(h.check_job_count(), before + 1);
    });
}

#[test]
fn fixes_are_asked_with_the_problems_under_the_cursor_in_the_units_of_the_server() {
    in_both_orders(&[("a.rs", "😀 b();\n")], |h| {
        let mut able = default_capabilities();
        let all = able.pointer_mut("/result/capabilities").unwrap();
        all["codeActionProvider"] = json!(true);
        h.set_initialize_result(Some(able));
        h.open("a.rs", false);
        // `b` - третья единица UTF-16 и второй символ.
        say(h, "a.rs", &[problem(0, (3, 4), "нет b")]);
        h.key("Right");
        h.key("Right");
        h.answers(ACTION, Ok(json!([])));
        h.key("Alt+Enter");
        h.settle();
        let heard = h.take_requests(ACTION);
        assert_eq!(heard[0]["context"]["diagnostics"][0]["message"], "нет b");
    });
}

#[test]
fn tip_stays_where_it_came_while_its_text_is_the_same_and_not_past_the_line() {
    in_both_orders(FILES, |h| {
        checking(h, false);
        h.open("b.rs", false);
        h.type_in(" ");
        checks_off(h);
        h.point("b.rs", 0, 2);
        h.settle();
        let first = h.see::<HoveredProblem>(&()).map(|fault| fault.at);
        assert!(first.is_some());
        h.point("b.rs", 0, 3);
        h.settle();
        assert_eq!(h.see::<HoveredProblem>(&()).map(|fault| fault.at), first);
        h.point("b.rs", 0, 7);
        h.settle();
        assert_eq!(fault(h), None, "за концом строки");
    });
}

#[test]
fn edits_of_one_place_go_in_the_order_of_the_server() {
    in_both_orders(FILES, |h| {
        fixable(h);
        let uri = lsp::uri(&h.path("a.rs"));
        let at = json!({"line": 0, "character": 0});
        let insert = |text: &str| json!({"range": {"start": at, "end": at}, "newText": text});
        let changes = json!({"changes": {uri.as_str(): [insert("A\n"), insert("B\n")]}});
        let fix = json!({"title": "Две строки", "kind": "quickfix", "edit": changes});
        h.answers(ACTION, Ok(json!([fix])));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "A\nB\nfn a() {\n    b();\n}\n");
    });
}

#[test]
fn mark_of_the_line_is_a_part_of_the_bar_and_shows_it() {
    let long: String = (0..100).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.rs", &long)], |h| {
        h.open("a.rs", false);
        say(h, "a.rs", &[problem(60, (1, 2), "ошибка")]);
        h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE);
        let bar = |h: &Harness| {
            let pill = |item: &Item| matches!(item, Item::Pill { .. });
            let area = h.text_area("a.rs");
            let mut lists = h.exec.drawn(&area);

            lists.any(|list| list.items().iter().any(pill))
        };
        assert!(!bar(h), "полоса спрятана");
        h.exec.move_pointer(h.problem_mark("a.rs", 60));
        h.settle();
        h.wait(300);
        assert!(bar(h));
    });
}
