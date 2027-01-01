//! Замечания серверов и своих проверок: где они показаны у текста и у имён файлов, подсказка под
//! указателем, отметки у полосы прокрутки, очередь проверок и исправления по Alt+Enter.

use std::time::Duration;

use pepe_core::{Command, TextPosition};
use pepe_lib::{
    config::settings::Check,
    diag::{Problem, checks::EDIT_PAUSE},
    editor::scroll::{BAR_FADE, BAR_VISIBLE_TIME},
    lsp,
};
use pepe_ui::{
    draw::{
        Item, TextDecorations,
        parts::{StatusSlot, Tone},
    },
    text::{Phrase, UiText, Wording, t},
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
    status::view::{STATUS_AREA, shown_part},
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

fn position(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

/// Оформление замечаний текста `name`.
fn decorations(h: &Harness, file_name: &str) -> TextDecorations {
    let id = (ComponentId::Diag, h.path(file_name));

    h.see::<Decorations>(&id).cloned().unwrap_or_default()
}

/// Подчёркнутые места текста `name`: строка, начало, конец и признак ошибки.
fn underlined_ranges(h: &Harness, file_name: &str) -> Vec<(usize, usize, usize, bool)> {
    decorations(h, file_name).problems.to_vec()
}

/// Файлы, под именем которых нарисована волна, и признак ошибки у каждого.
fn flagged_files(h: &Harness) -> Vec<(String, bool)> {
    let Some(FileDecorationsView::Problems(problems)) =
        h.see::<FileDecorations>(&ComponentId::Diag)
    else {
        return Vec::new();
    };
    let file_name =
        |path: &std::path::PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();

    problems
        .iter()
        .map(|(path, is_error)| (file_name(path), *is_error))
        .collect()
}

fn hovered_problem(h: &Harness) -> Option<(String, bool)> {
    h.see::<HoveredProblem>(&())
        .map(|problem| (problem.text.clone(), problem.is_error))
}

/// Ошибка сервера в строке `line`; начало и конец - в единицах UTF-16.
pub(super) fn problem(line: usize, (from, to): (usize, usize), message: &str) -> Problem {
    Problem {
        start: position(line, from),
        end: position(line, to),
        is_error: true,
        message: message.into(),
        diagnostic: super::harness::sent_diagnostic(message),
    }
}

/// Сервер присылает замечания `problems` о нынешнем тексте `name`.
pub(super) fn send_problems(h: &mut Harness, file_name: &str, problems: &[Problem]) {
    let path = h.path(file_name);
    let revision = h.see::<Text>(&path).map(|text| text.revision());
    h.signal(|| ServerEvent::Problems {
        path: path.clone(),
        revision,
        problems: problems.to_vec(),
    });
    h.receive_all();
}

/// Включает свою проверку, которая находит в файлах `.rs` строки с `TODO`.
fn enable_todo_check(h: &mut Harness, is_whole_project: bool) {
    h.configure(|settings| {
        settings.checks.push(Check {
            name: "todo".into(),
            command: "grep -Hn TODO".into(),
            extensions: vec!["rs".into()],
            enabled: true,
        });
        settings.whole_project = is_whole_project;
    });
}

/// Ждёт паузу после набора и выполняет начатые проверки.
fn finish_checks(h: &mut Harness) {
    h.advance_and_wake(EDIT_PAUSE);
    h.settle();
}

#[test]
fn problems_of_the_server_are_underlined_marked_and_flag_the_name() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        send_problems(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        assert_eq!(underlined_ranges(h, "a.rs"), [(1, 4, 5, true)]);
        let problem_lines = decorations(h, "a.rs").problem_lines;
        assert_eq!(
            (problem_lines[0].line, &*problem_lines[0].text),
            (1, "не найдено b")
        );
        assert_eq!(flagged_files(h), [("a.rs".into(), true)]);
        send_problems(h, "a.rs", &[]);
        assert!(underlined_ranges(h, "a.rs").is_empty());
        assert!(flagged_files(h).is_empty());
    });
}

#[test]
fn places_of_the_server_are_shown_in_characters() {
    in_both_orders(&[("a.rs", "let ё😀 = x;\n")], |h| {
        h.open("a.rs", false);
        // 😀 - две единицы UTF-16.
        send_problems(h, "a.rs", &[problem(0, (10, 11), "x")]);
        assert_eq!(underlined_ranges(h, "a.rs"), [(0, 9, 10, true)]);
    });
}

#[test]
fn problems_follow_the_edits() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        send_problems(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        h.key("Enter");
        assert_eq!(underlined_ranges(h, "a.rs"), [(2, 4, 5, true)]);
        h.key("Ctrl+Z");
        assert_eq!(underlined_ranges(h, "a.rs"), [(1, 4, 5, true)]);
    });
}

/// Замечания относятся к прежнему открытию файла, и история правок нынешнего текста не знает их
/// ревизии: подчёркивать нечего, пока сервер не пришлёт новые.
#[test]
fn problems_about_a_closed_opening_wait_for_fresh_ones() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let path = h.path("a.rs");
        let closed_revision = h.see::<Text>(&path).map(|text| text.revision());
        h.exec.send(TextsMsg::CloseDiscarding {
            paths: vec![path.clone()],
        });
        h.open("a.rs", false);
        h.signal(|| ServerEvent::Problems {
            path: path.clone(),
            revision: closed_revision,
            problems: vec![problem(1, (4, 5), "не найдено b")],
        });
        h.receive_all();
        assert!(underlined_ranges(h, "a.rs").is_empty());
        send_problems(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        assert_eq!(underlined_ranges(h, "a.rs"), [(1, 4, 5, true)]);
    });
}

#[test]
fn dead_server_takes_its_problems_away() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        send_problems(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        h.servers_die();
        h.settle();
        assert!(underlined_ranges(h, "a.rs").is_empty());
        assert!(flagged_files(h).is_empty());
    });
}

#[test]
fn own_check_runs_when_typing_is_quiet_on_the_copy_of_the_text() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        assert_eq!(h.check_job_count(), 1, "область проекта");
        h.open("a.rs", false);
        finish_checks(h);
        assert!(underlined_ranges(h, "a.rs").is_empty());
        assert_eq!(h.check_job_count(), 2, "открытый файл проверен с диска");
        h.key("Ctrl+Home");
        h.type_in("// TODO");
        h.key("Enter");
        h.advance_and_wake(EDIT_PAUSE / 2);
        h.settle();
        assert_eq!(h.check_job_count(), 2, "набор не затих");
        finish_checks(h);
        assert_eq!(h.check_job_count(), 3);
        assert_eq!(underlined_ranges(h, "a.rs"), [(0, 0, usize::MAX, false)]);
        let problem_lines = decorations(h, "a.rs").problem_lines;
        assert_eq!(&*problem_lines[0].text, "todo: // TODO");
        assert_eq!(flagged_files(h), [("a.rs".into(), false)]);
        h.key("Ctrl+Home");
        h.key("Enter");
        assert_eq!(underlined_ranges(h, "a.rs")[0].0, 1, "едет за правкой");
    });
}

/// При закрытии окна начатая проверка останавливается: окно ждёт только уборки её копий.
#[test]
fn closed_window_does_not_wait_for_the_check() {
    in_both_orders(FILES, |h| {
        h.configure(|settings| {
            settings.checks.push(Check {
                name: "след".into(),
                command: "touch след; :".into(),
                extensions: vec!["rs".into()],
                enabled: true,
            });
        });
        let trace = h.path("след");
        h.open("a.rs", false);
        finish_checks(h);
        assert!(trace.exists());
        std::fs::remove_file(&trace).unwrap();
        h.key("x");
        h.advance_and_wake(EDIT_PAUSE);
        h.exec.send(crate::session::msg::SessionMsg::Exit(
            crate::exec::AfterExit::Quit,
        ));
        assert!(!h.exec.should_close(), "копию ещё не убрали");
        h.settle();
        assert!(h.exec.should_close());
        assert!(!trace.exists());
    });
}

#[test]
fn checks_of_former_settings_are_dropped() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        h.open("a.rs", false);
        h.key("Ctrl+Home");
        h.type_in("// TODO");
        h.advance_and_wake(EDIT_PAUSE);
        let finished_works = h.run_works();
        // Новые проверки файлов `.rs` не берут.
        h.configure(|settings| {
            settings.checks.push(Check {
                name: "todo".into(),
                command: "grep -Hn TODO".into(),
                extensions: vec!["py".into()],
                enabled: true,
            });
        });
        h.finish(finished_works);
        h.settle();
        assert!(underlined_ranges(h, "a.rs").is_empty());
        assert!(flagged_files(h).is_empty());
    });
}

#[test]
fn own_problems_of_a_closed_file_stay_in_the_tree_and_the_server_ones_go() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        h.open("b.rs", false);
        h.type_in(" ");
        h.key("Ctrl+S");
        finish_checks(h);
        assert_eq!(flagged_files(h), [("b.rs".into(), false)]);
        h.key("Ctrl+W");
        h.settle();
        assert_eq!(
            flagged_files(h),
            [("b.rs".into(), false)],
            "замечания о файле на диске"
        );
        h.open("a.rs", false);
        send_problems(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        assert_eq!(
            flagged_files(h),
            [("a.rs".into(), true), ("b.rs".into(), false)]
        );
        h.key("Ctrl+W");
        h.settle();
        assert_eq!(flagged_files(h), [("b.rs".into(), false)]);
    });
}

#[test]
fn foreign_change_on_the_disk_checks_the_changed_file() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, true);
        h.settle();
        h.rewrite("b.rs", "x\nTODO c\n");
        h.watched(&["b.rs"]);
        h.settle();
        assert_eq!(flagged_files(h), [("b.rs".into(), false)]);
        h.open("b.rs", false);
        assert_eq!(underlined_ranges(h, "b.rs"), [(1, 0, usize::MAX, false)]);
    });
}

#[test]
fn lost_check_frees_the_queue() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        h.open("b.rs", false);
        h.open("упадёт.rs", false);
        finish_checks(h);
        let typing_pause = Duration::from_millis(100);
        h.type_in("x");
        h.advance_and_wake(typing_pause);
        h.open("b.rs", false);
        h.type_in("y");
        // Прогон `упадёт.rs` начат, `b.rs` ждёт его.
        h.advance_and_wake(EDIT_PAUSE - typing_pause / 2);
        h.advance_and_wake(typing_pause);
        h.settle();
        assert_eq!(flagged_files(h), [("b.rs".into(), false)]);
    });
}

#[test]
fn tip_shows_the_problems_under_the_pointer_and_a_key_takes_it_off() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        send_problems(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        h.point("a.rs", 1, 4);
        h.settle();
        assert_eq!(hovered_problem(h), Some(("не найдено b".into(), true)));
        h.point("a.rs", 1, 6);
        h.settle();
        assert_eq!(hovered_problem(h), None);
        h.point("a.rs", 1, 4);
        h.settle();
        h.key("Right");
        assert_eq!(hovered_problem(h), None);
    });
}

/// Когда подсказки о слове нет, окошко замечания стоит под началом слова под указателем, а если
/// указатель не на слове - у самого указателя.
#[test]
fn tip_stands_under_the_start_of_the_pointed_word() {
    in_both_orders(&[("a.rs", "fn a() {\n    beta(gamma);\n}\n")], |h| {
        // Сервер не даёт подсказки о слове, и в окошке будет только замечание.
        h.answers_with("textDocument/hover", |_| Value::Null);
        h.open("a.rs", false);
        send_problems(h, "a.rs", &[problem(1, (0, 16), "не найдено beta")]);
        let tip_place = |h: &Harness| {
            let tip = AreaKey {
                component: ComponentId::Hints,
                area: AreaId::InfoPopup,
            };
            crate::exec::place_of(&h.exec, &tip).filter(|it| !it.is_empty())
        };
        let area = h.text_area("a.rs");
        let (beta_start, pointer) = (h.at(&area, 1, 4), h.at(&area, 1, 7));
        h.point("a.rs", 1, 7);
        h.settle();
        assert!(hovered_problem(h).is_some());
        let beta_tip = tip_place(h).expect("окошко");
        assert!(
            beta_tip.x <= beta_start.x && beta_start.x - beta_tip.x < 8.0,
            "{beta_tip:?} {beta_start:?}"
        );
        assert!(beta_tip.y > pointer.y);
        // Указатель на другом слове того же замечания: окошко переходит под начало этого слова.
        let gamma_start = h.at(&area, 1, 9);
        h.point("a.rs", 1, 11);
        h.settle();
        let gamma_tip = tip_place(h).expect("окошко");
        assert!(
            gamma_tip.x <= gamma_start.x && gamma_start.x - gamma_tip.x < 8.0,
            "{gamma_tip:?} {gamma_start:?}"
        );
        // Пока текст окошка прежний, оно не двигается, поэтому сначала указатель уходит с
        // замечания.
        h.point("a.rs", 2, 0);
        h.settle();
        assert!(hovered_problem(h).is_none());
        let space_point = h.at(&area, 1, 1);
        h.point("a.rs", 1, 1);
        h.settle();
        assert!(hovered_problem(h).is_some());
        let space_tip = tip_place(h).expect("окошко");
        assert!(
            (space_tip.x - space_point.x).abs() < 0.01,
            "у указателя: {space_tip:?} {space_point:?}"
        );
    });
}

#[test]
fn mark_of_the_line_tells_its_problems_and_takes_the_caret_to_the_first_error() {
    let long_text: String = (0..100).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.rs", &long_text)], |h| {
        h.open("a.rs", false);
        let warning = Problem {
            is_error: false,
            ..problem(60, (1, 2), "второе")
        };
        send_problems(h, "a.rs", &[warning, problem(60, (3, 4), "первое")]);
        let mark = h.problem_mark("a.rs", 60);
        h.exec.move_pointer(mark);
        h.settle();
        assert_eq!(hovered_problem(h), Some(("первое · второе".into(), true)));
        h.click_at(mark, crate::exec::input::Button::Left);
        h.settle();
        let caret = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
        assert_eq!(caret, position(60, 3));
    });
}

/// Сервер Rust умеет исправлять, а курсор стоит на замечании.
fn place_caret_at_fixable_problem(h: &mut Harness) {
    let mut initialize_result = default_capabilities();
    let capabilities = initialize_result
        .pointer_mut("/result/capabilities")
        .unwrap();
    capabilities["codeActionProvider"] = json!(true);
    h.set_initialize_result(Some(initialize_result));
    h.open("a.rs", false);
    send_problems(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
    h.click(&h.text_area("a.rs"), 1, 4);
}

/// Исправление `title` вставляет `new_text` в начало файла `a.rs`. Без `has_edit` правки в ответе
/// нет: её отдаёт `codeAction/resolve`.
fn fix_json(h: &Harness, title: &str, new_text: &str, has_edit: bool) -> Value {
    let uri = lsp::uri(&h.path("a.rs"));
    let position = json!({"line": 0, "character": 0});
    let text_edit = json!({"range": {"start": position, "end": position}, "newText": new_text});
    let changes = json!({"changes": {uri.as_str(): [text_edit]}});

    match has_edit {
        true => json!({"title": title, "kind": "quickfix", "edit": changes}),
        false => json!({"title": title, "kind": "quickfix", "data": changes}),
    }
}

#[test]
fn alt_enter_asks_the_server_with_its_problems_and_the_selected_fix_edits_the_text() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        let answer = json!([fix_json(h, "Объявить b", "fn b() {}\n", true), {"title": "Другое", "kind": "refactor"}]);
        h.answers(ACTION, Ok(answer));
        h.key("Alt+Enter");
        h.settle();
        let requests = h.take_requests(ACTION);
        assert_eq!(
            requests[0]["context"]["diagnostics"][0]["message"],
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
        place_caret_at_fixable_problem(h);
        h.answers(ACTION, Ok(json!([fix_json(h, "Объявить b", "", false)])));
        let resolved_action =
            json!({"title": "Объявить b", "edit": fix_json(h, "", "fn b() {}\n", true)["edit"]});
        h.answers("codeAction/resolve", Ok(resolved_action));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.take_requests("codeAction/resolve").len(), 1);
        assert_eq!(h.text("a.rs"), "fn b() {}\nfn a() {\n    b();\n}\n");
    });
}

/// Сервер вернул выбранное исправление без правок: об этом сказано, а не ничего не случилось.
#[test]
fn resolved_fix_without_edits_is_reported() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        h.answers(ACTION, Ok(json!([fix_json(h, "Объявить b", "", false)])));
        h.answers("codeAction/resolve", Ok(json!({"title": "Объявить b"})));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(caret_tip_lines(h), [t(UiText::NothingToFix)]);
    });
}

/// Исправление меняет и закрытый файл: открытый не тронут, а у курсора сказано почему.
#[test]
fn fix_of_several_files_is_not_applied_by_half() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        let mut fix = fix_json(h, "Вынести", "fn b() {}\n", true);
        let other_file = lsp::uri(&h.path("a.txt"));
        let changes = fix["edit"]["changes"].as_object_mut().unwrap();
        let edits = changes.values().next().unwrap().clone();
        changes.insert(other_file.as_str().into(), edits);
        h.answers(ACTION, Ok(json!([fix])));
        let texts = |h: &Harness| (h.text("a.rs"), h.on_disk("a.txt"));
        let texts_before = texts(h);
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(texts(h), texts_before);
        assert_eq!(caret_tip_lines(h), [t(UiText::FixChangesOtherFiles)]);
    });
}

/// Сервер кодирует адрес файла по-своему: исправление всё равно относится к нему.
#[test]
fn fix_with_another_spelling_of_the_address_is_applied() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        let fix = fix_json(h, "Объявить b", "fn b() {}\n", true).to_string();
        assert!(fix.contains("a.rs"), "{fix}");
        let fix: Value = serde_json::from_str(&fix.replace("a.rs", "%61.rs")).unwrap();
        h.answers(ACTION, Ok(json!([fix])));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "fn b() {}\nfn a() {\n    b();\n}\n");
    });
}

#[test]
fn fix_of_the_former_text_is_dropped() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        h.answers(
            ACTION,
            Ok(json!([fix_json(h, "Объявить b", "fn b() {}\n", true)])),
        );
        h.key("Alt+Enter");
        h.type_in("y");
        h.settle();
        assert!(!h.take_requests(ACTION).is_empty(), "вопрос ушёл");
        assert!(!h.popup(AreaId::Menu), "ответ о прежнем тексте");
        assert_eq!(h.text("a.rs"), "fn a() {\n    yb();\n}\n");
    });
}

#[test]
fn selected_fix_refused_by_the_server_is_not_applied() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        h.answers(ACTION, Ok(json!([fix_json(h, "Объявить b", "", false)])));
        h.answers("codeAction/resolve", Err("занят"));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.take_requests("codeAction/resolve").len(), 1);
        assert_eq!(h.text("a.rs"), "fn a() {\n    b();\n}\n");
        assert_eq!(h.notice().unwrap().0, t(UiText::ServerRefused));
        assert!(caret_tip_lines(h).is_empty());
    });
}

/// Пока список исправлений открыт, текст изменился: правки действия, присланного для прежнего
/// текста, не спрашиваются.
#[test]
fn fix_selected_after_a_change_of_the_text_is_not_resolved() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        h.answers(ACTION, Ok(json!([fix_json(h, "Объявить b", "", false)])));
        h.key("Alt+Enter");
        h.settle();
        assert!(h.popup(AreaId::Menu));
        let path = h.path("a.rs");
        let revision = h.see::<Text>(&path).unwrap().revision();
        let start = position(0, 0);
        h.exec.send(TextsMsg::Edit {
            path,
            revision,
            command: Command::ReplaceElsewhere(vec![(start, start, "// \n".into())]),
            reveal: false,
        });
        h.settle();
        h.key("Enter");
        h.settle();
        assert!(h.take_requests("codeAction/resolve").is_empty());
        assert_eq!(h.text("a.rs"), "// \nfn a() {\n    b();\n}\n");
    });
}

/// Пока сервер готовил выбранное исправление, текст изменили: оно не для этого текста.
#[test]
fn selected_fix_of_the_former_text_is_not_applied() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        h.answers(ACTION, Ok(json!([fix_json(h, "Объявить b", "", false)])));
        let resolved_action =
            json!({"title": "Объявить b", "edit": fix_json(h, "", "fn b() {}\n", true)["edit"]});
        h.answers("codeAction/resolve", Ok(resolved_action));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        h.work();
        assert_eq!(h.take_requests("codeAction/resolve").len(), 1);
        h.type_in("y");
        h.settle();
        assert_eq!(h.text("a.rs"), "fn a() {\n    yb();\n}\n");
    });
}

#[test]
fn alt_enter_without_a_language_asks_nobody() {
    in_both_orders(FILES, |h| {
        // Сервер запущен и исправления даёт: не спрошен он только о тексте без языка.
        place_caret_at_fixable_problem(h);
        h.answers(ACTION, Ok(json!([])));
        h.key("Alt+Enter");
        h.settle();
        assert_eq!(h.take_requests(ACTION).len(), 1);
        h.open("a.txt", false);
        h.key("Alt+Enter");
        h.settle();
        assert!(h.take_requests(ACTION).is_empty());
        assert!(!h.popup(AreaId::Menu));
    });
}

/// Строки подсказки компонента переходов у курсора.
fn caret_tip_lines(h: &Harness) -> Vec<String> {
    let tip = AreaKey {
        component: ComponentId::Nav,
        area: AreaId::InfoPopup,
    };
    let lines = h.exec.drawn(&tip).flat_map(harness::lines);

    lines.map(|(_, text)| text).collect()
}

/// Когда исправлять нечего - у текста нет языка или ответ сервера пуст, - об этом говорит подсказка
/// у курсора; клавиша её убирает.
#[test]
fn nothing_to_fix_is_reported_at_the_caret() {
    in_both_orders(FILES, |h| {
        let nothing_to_fix = vec![t(UiText::NothingToFix).to_owned()];
        h.open("a.txt", false);
        h.key("Alt+Enter");
        h.settle();
        assert_eq!(caret_tip_lines(h), nothing_to_fix);
        h.key("Right");
        h.settle();
        assert!(caret_tip_lines(h).is_empty(), "клавиша гасит");
        place_caret_at_fixable_problem(h);
        h.answers(ACTION, Ok(json!([])));
        h.key("Alt+Enter");
        h.settle();
        assert_eq!(caret_tip_lines(h), nothing_to_fix);
    });
}

#[test]
fn refusal_to_fix_names_the_reason_of_the_server() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        h.answers(ACTION, Err("разбор не удался"));
        h.key("Alt+Enter");
        h.settle();
        assert_eq!(h.notice().unwrap().0, t(UiText::ServerRefused));
        assert!(caret_tip_lines(h).is_empty());
        h.key("Ctrl+Alt+E");
        h.settle();
        let output = AreaKey {
            component: ComponentId::Status,
            area: AreaId::Output,
        };
        let texts: Vec<String> = h.rows(&output).into_iter().map(|it| it.1).collect();
        assert!(texts.contains(&"разбор не удался".into()), "{texts:?}");
    });
}

#[test]
fn reset_keeps_the_problems_and_the_queue() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        h.open("b.rs", false);
        h.type_in("x");
        h.advance_and_wake(EDIT_PAUSE);
        h.exec.panic_component(ComponentId::Diag);
        h.settle();
        assert_eq!(
            flagged_files(h),
            [("b.rs".into(), false)],
            "итог прогона дошёл"
        );
        h.exec.send(ConfigMsg::Settings(Box::default()));
        h.settle();
        assert!(flagged_files(h).is_empty());
    });
}

/// Сколько волн нарисовано под именами в полосе вкладок и в дереве.
fn count_waves(h: &Harness) -> (usize, usize) {
    let count = |area| {
        let is_wave = |item: &&Item| matches!(item, Item::Squiggle { .. });
        let draw_lists = h.exec.drawn(&area);

        draw_lists
            .map(|list| list.items().iter().filter(is_wave).count())
            .sum()
    };

    (count(h.tab_bar(0)), count(TREE))
}

#[test]
fn names_with_problems_are_waved_in_the_tabs_and_the_tree() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("Alt+1");
        h.settle();
        assert_eq!(count_waves(h), (0, 0));
        send_problems(h, "a.rs", &[problem(1, (4, 5), "не найдено b")]);
        h.settle();
        assert_eq!(count_waves(h), (1, 1));
    });
}

#[test]
fn error_mark_is_over_the_warning_mark_next_to_it() {
    let long_text: String = (0..100).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.rs", &long_text)], |h| {
        h.open("a.rs", false);
        let warning = Problem {
            is_error: false,
            ..problem(60, (1, 2), "предупреждение")
        };
        send_problems(h, "a.rs", &[warning, problem(61, (3, 4), "ошибка")]);
        assert_eq!(flagged_files(h), [("a.rs".into(), true)]);
        let mark = h.problem_mark("a.rs", 60);
        let overlap_point = crate::exec::view::Point {
            y: mark.y + 2.0,
            ..mark
        };
        h.click_at(overlap_point, crate::exec::input::Button::Left);
        h.settle();
        let caret = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
        assert_eq!(caret, position(61, 3));
    });
}

#[test]
fn check_waits_for_the_typing_and_not_for_other_changes_of_the_text() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        h.open("a.rs", false);
        finish_checks(h);
        let check_count = h.check_job_count();
        h.type_in("x");
        h.advance_and_wake(EDIT_PAUSE / 2);
        assert_eq!(h.check_job_count(), check_count, "пауза ещё не прошла");
        h.key("Alt+Z");
        h.advance_and_wake(EDIT_PAUSE / 2);
        h.settle();
        assert_eq!(h.check_job_count(), check_count + 1);
    });
}

#[test]
fn fixes_are_asked_with_the_problems_under_the_cursor_in_the_units_of_the_server() {
    in_both_orders(&[("a.rs", "😀 b();\n")], |h| {
        let mut initialize_result = default_capabilities();
        let capabilities = initialize_result
            .pointer_mut("/result/capabilities")
            .unwrap();
        capabilities["codeActionProvider"] = json!(true);
        h.set_initialize_result(Some(initialize_result));
        h.open("a.rs", false);
        // `b` - третья единица UTF-16 и второй символ.
        send_problems(h, "a.rs", &[problem(0, (3, 4), "нет b")]);
        h.key("Right");
        h.key("Right");
        h.answers(ACTION, Ok(json!([])));
        h.key("Alt+Enter");
        h.settle();
        let requests = h.take_requests(ACTION);
        let problems = requests[0]["context"]["diagnostics"].as_array().unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        let problem = &problems[0];
        assert_eq!(problem["message"], "нет b");
        let place = |character: usize| json!({"line": 0, "character": character});
        assert_eq!(
            problem["range"],
            json!({"start": place(3), "end": place(4)})
        );
    });
}

#[test]
fn tip_stays_where_it_came_while_its_text_is_the_same_and_not_past_the_line() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        h.open("b.rs", false);
        h.type_in(" ");
        finish_checks(h);
        h.point("b.rs", 0, 2);
        h.settle();
        let first_position = h.see::<HoveredProblem>(&()).map(|problem| problem.at);
        assert!(first_position.is_some());
        h.point("b.rs", 0, 3);
        h.settle();
        assert_eq!(
            h.see::<HoveredProblem>(&()).map(|problem| problem.at),
            first_position
        );
        h.point("b.rs", 0, 7);
        h.settle();
        assert_eq!(hovered_problem(h), None, "за концом строки");
    });
}

#[test]
fn edits_of_one_place_go_in_the_order_of_the_server() {
    in_both_orders(FILES, |h| {
        place_caret_at_fixable_problem(h);
        let uri = lsp::uri(&h.path("a.rs"));
        let position = json!({"line": 0, "character": 0});
        let text_edit =
            |text: &str| json!({"range": {"start": position, "end": position}, "newText": text});
        let changes = json!({"changes": {uri.as_str(): [text_edit("A\n"), text_edit("B\n")]}});
        let action = json!({"title": "Две строки", "kind": "quickfix", "edit": changes});
        h.answers(ACTION, Ok(json!([action])));
        h.key("Alt+Enter");
        h.settle();
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "A\nB\nfn a() {\n    b();\n}\n");
    });
}

#[test]
fn mark_of_the_line_is_a_part_of_the_bar_and_shows_it() {
    let long_text: String = (0..100).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.rs", &long_text)], |h| {
        h.open("a.rs", false);
        send_problems(h, "a.rs", &[problem(60, (1, 2), "ошибка")]);
        h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE);
        let is_bar_drawn = |h: &Harness| {
            let is_pill = |item: &Item| matches!(item, Item::Pill { .. });
            let area = h.text_area("a.rs");
            let mut lists = h.exec.drawn(&area);

            lists.any(|list| list.items().iter().any(is_pill))
        };
        assert!(!is_bar_drawn(h), "полоса спрятана");
        h.exec.move_pointer(h.problem_mark("a.rs", 60));
        h.settle();
        h.wait(300);
        assert!(is_bar_drawn(h));
    });
}

/// Включает проверку `failing`, которая ищет `TODO`, а при файле `broken` в проекте падает, и
/// исправную проверку `other`.
fn enable_failing_check(h: &mut Harness) {
    let check = |name: &str, command: &str| Check {
        name: name.into(),
        command: command.into(),
        extensions: vec!["rs".into()],
        enabled: true,
    };
    h.configure(|settings| {
        settings.checks = vec![
            check(
                "failing",
                "if [ -e broken ]; then echo 'нет памяти' >&2; exit 255; fi; grep -Hn TODO",
            ),
            check("other", "grep -Hn FIXME"),
        ];
    });
}

#[test]
fn broken_check_keeps_its_problems_and_says_why_once() {
    in_both_orders(FILES, |h| {
        enable_failing_check(h);
        h.open("b.rs", false);
        h.key("Ctrl+Home");
        h.type_in("x");
        finish_checks(h);
        let messages = |h: &Harness| -> Vec<String> {
            let problem_lines = decorations(h, "b.rs").problem_lines;
            problem_lines.iter().map(|it| it.text.to_string()).collect()
        };
        assert_eq!(messages(h), ["failing: xTODO b"]);
        h.rewrite("broken", "");
        h.key("Ctrl+Home");
        h.key("Enter");
        h.key("Up");
        h.type_in("FIXME");
        finish_checks(h);
        assert_eq!(messages(h), ["other: FIXME", "failing: xTODO b"]);
        assert_eq!(
            underlined_ranges(h, "b.rs")
                .iter()
                .map(|it| it.0)
                .collect::<Vec<_>>(),
            [0, 1],
            "прежнее замечание едет за правками"
        );
        let failure = Wording::from(Phrase::CheckNotRun("failing".into()))
            .because(Phrase::ExitCode(255))
            .to_string();
        assert_eq!(h.notice(), Some((failure.as_str(), Tone::Error)));
        h.type_in("y");
        finish_checks(h);
        assert_eq!(h.notice(), None, "о том же сбое уже сказано");
        assert_eq!(
            messages(h),
            ["other: FIXMEy", "failing: xTODO b"],
            "исправная проверка обновляет свои замечания"
        );
        std::fs::remove_file(h.path("broken")).unwrap();
        h.key("Down");
        h.type_in("z");
        finish_checks(h);
        assert_eq!(
            messages(h),
            ["other: FIXMEy", "failing: xTODO zb"],
            "починенная проверка обновляет замечания снова"
        );
        h.key("Up");
        h.rewrite("broken", "");
        h.type_in("y");
        finish_checks(h);
        assert_eq!(h.notice(), Some((failure.as_str(), Tone::Error)));
    });
}

#[test]
fn remarks_about_the_text_edited_since_are_moved_to_their_lines() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        h.open("b.rs", false);
        h.key("Ctrl+Home");
        h.type_in("x");
        h.advance_and_wake(EDIT_PAUSE);
        let finished_works = h.run_works();
        h.key("Ctrl+Home");
        h.key("Enter");
        h.key("Enter");
        h.finish(finished_works);
        assert_eq!(underlined_ranges(h, "b.rs"), [(2, 0, usize::MAX, false)]);
    });
}

/// Git не ответил, и какие файлы изменены, неизвестно: замечания закрытого файла остаются.
#[test]
fn unknown_scope_keeps_the_problems_of_closed_files() {
    in_both_orders(FILES, |h| {
        enable_todo_check(h, false);
        h.open("b.rs", false);
        h.type_in(" ");
        finish_checks(h);
        h.exec.send(TextsMsg::CloseDiscarding {
            paths: vec![h.path("b.rs")],
        });
        h.settle();
        assert_eq!(flagged_files(h), [("b.rs".into(), false)]);
        let repository = h.path(".git");
        std::fs::create_dir(&repository).unwrap();
        h.watched(&["x.rs"]);
        h.settle();
        assert_eq!(flagged_files(h), [("b.rs".into(), false)], "git сломан");
        std::fs::remove_dir(&repository).unwrap();
        h.watched(&["x.rs"]);
        h.settle();
        assert!(flagged_files(h).is_empty(), "git нет, и область пуста");
    });
}

/// Замечание на три строки - одно замечание и в строке статуса.
#[test]
fn problem_of_several_lines_is_counted_once() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let long_problem = Problem {
            end: position(2, 1),
            ..problem(0, (0, 1), "на весь текст")
        };
        send_problems(h, "a.rs", &[long_problem]);
        assert_eq!(underlined_ranges(h, "a.rs").len(), 3);
        assert_eq!(decorations(h, "a.rs").problem_counts, (1, 0));
        let texts: Vec<_> = h.rows(&STATUS_AREA).into_iter().map(|it| it.1).collect();
        assert!(texts.contains(&"1".to_owned()), "{texts:?}");
        assert!(!texts.contains(&"3".to_owned()), "{texts:?}");
        let warning = |line| Problem {
            is_error: false,
            ..problem(line, (0, 1), "предупреждение")
        };
        let problems = [problem(0, (0, 1), "ошибка"), warning(1), warning(2)];
        send_problems(h, "a.rs", &problems);
        let counts = [StatusSlot::Errors, StatusSlot::Warnings].map(|slot| {
            let part = shown_part(&h.exec.views(), slot);

            part.map(|part| part.text.to_string())
        });
        assert_eq!(counts, [Some("1".to_owned()), Some("2".to_owned())]);
    });
}
