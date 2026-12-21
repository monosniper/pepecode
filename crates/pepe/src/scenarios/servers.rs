//! Серверы языка: запуск, готовность, вопросы и отказы, тексты, сказанное ими.

use pepe_core::Cursor;
use pepe_lib::{
    diag::Problem,
    lsp::{PlacesKind, Progress, SignatureTrigger},
};
use serde_json::{Value, json};

use super::{
    harness::{Harness, able, both},
    probes::{ObserverRecord, WitnessMsg},
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::{
        ComponentId, Reply,
        view::{Activity, WorkIndicator, WorkIndicators},
    },
    servers::{
        msg::{
            HierarchyRequest, NoAnswerReason, Question, QuestionKind, ServerResponse, ServersMsg,
        },
        view::{LanguageServer, LanguageServerView, Problems, ServerState},
    },
    system::{ServerAnswer, ServerEvent},
    texts::{
        msg::TextsMsg,
        view::{Decorations, Text},
    },
};

const FILES: &[(&str, &str)] = &[
    ("a.rs", "alpha\nbeta\n"),
    ("b.rs", "beta\n"),
    ("a.py", "имя\n"),
    ("a.json", "{}\n"),
    ("a.txt", "слово\n"),
];

const DEFINITION: &str = "textDocument/definition";
const HOVER: &str = "textDocument/hover";
const CHANGE: &str = "change a.rs";

fn at(line: usize, column: usize) -> Cursor {
    Cursor { line, column }
}

/// Вопрос о нынешнем тексте файла.
fn ask(h: &mut Harness, name: &str, kind: QuestionKind) {
    let path = h.path(name);
    let revision = h.see::<Text>(&path).map_or(0, |text| text.revision());
    let question = Question {
        path,
        revision,
        kind,
    };
    h.exec.send(WitnessMsg::AskNow(question));
}

/// Пришедшие ответы по порядку.
fn told(h: &Harness) -> Vec<Reply<ServerResponse>> {
    h.see::<ObserverRecord>(&())
        .map_or(Vec::new(), |it| it.told.clone())
}

fn refused(h: &Harness) -> Option<NoAnswerReason> {
    match told(h).last()? {
        Reply::Answered(ServerResponse::Refused(why)) => Some(why.clone()),
        _ => None,
    }
}

fn served(h: &Harness, language: Language) -> Option<LanguageServerView> {
    h.see::<LanguageServer>(&language.module()).cloned()
}

fn state(h: &Harness) -> Option<ServerState> {
    served(h, Language::Rust).map(|it| it.state)
}

fn activity(h: &Harness) -> Option<(WorkIndicator, Option<u64>)> {
    let lit = (*h.see::<Activity>(&ComponentId::Servers)?)?;

    Some((lit.indicator, lit.percent))
}

fn defining(h: &Harness) -> bool {
    let signs = h.see::<WorkIndicators>(&()).unwrap();

    signs
        .iter()
        .any(|(sign, _)| *sign == WorkIndicator::Defining)
        || activity(h).is_some_and(|(sign, _)| sign == WorkIndicator::Defining)
}

fn progress(h: &mut Harness, kind: Progress, token: &str, done: Option<u64>) {
    h.signal(|| ServerEvent::Progress(kind, token.into(), done));
    while h.exec.receive_background() {}
}

/// Возможности подложного сервера и ещё `more`.
fn able_to(more: Value) -> Value {
    let mut able = able();
    let all = able.pointer_mut("/result/capabilities").unwrap();
    let all = all.as_object_mut().unwrap();
    all.extend(more.as_object().unwrap().clone());

    able
}

fn text(h: &mut Harness) {
    h.open("a.rs", false);
}

const PLACE: fn() -> QuestionKind = || QuestionKind::Places(PlacesKind::Definition, at(0, 0));

/// Каждый отказ назван своим словом.
#[test]
fn every_refusal_tells_why() {
    both(FILES, |h| {
        h.configure(|_| {});
        for name in ["a.txt", "a.json"] {
            h.open(name, false);
            ask(h, name, QuestionKind::Hover(at(0, 0)));
            assert_eq!(refused(h), Some(NoAnswerReason::NoServer), "{name}");
        }
        assert_eq!(h.notice(), None);
        ask(h, "a.json", PLACE());
        let notice = h.notice().unwrap().0;
        assert_eq!(notice, "у языка json нет языкового сервера");

        ask(h, "b.rs", QuestionKind::Hover(at(0, 0)));
        assert_eq!(refused(h), Some(NoAnswerReason::Stale), "файл закрыт");

        h.greeting(None);
        text(h);
        for kind in [
            QuestionKind::Hover(at(0, 0)),
            QuestionKind::Target(at(0, 0)),
            QuestionKind::Complete(at(0, 0)),
            QuestionKind::Signature(SignatureTrigger::Manual, at(0, 0)),
            QuestionKind::Fixes(Vec::new(), at(0, 0)),
            QuestionKind::TypeHierarchy(HierarchyRequest::Outline(h.path("b.rs"))),
        ] {
            let before = told(h).len();
            ask(h, "a.rs", kind.clone());
            assert_eq!(told(h).len(), before + 1, "{kind:?}");
            assert_eq!(refused(h), Some(NoAnswerReason::NotReady), "{kind:?}");
        }
        h.servers_ready();
        h.settle();
        for kind in [
            QuestionKind::Signature(SignatureTrigger::Manual, at(0, 0)),
            QuestionKind::Fixes(Vec::new(), at(0, 0)),
            QuestionKind::TypeHierarchy(HierarchyRequest::Outline(h.path("b.rs"))),
        ] {
            let before = told(h).len();
            ask(h, "a.rs", kind.clone());
            assert_eq!(told(h).len(), before + 1, "{kind:?}");
            assert_eq!(refused(h), Some(NoAnswerReason::Unable), "{kind:?}");
        }
        let path = h.path("a.rs");
        let revision = h.see::<Text>(&path).unwrap().revision();
        h.key("x");
        let kind = QuestionKind::Hover(at(0, 0));
        h.exec.send(WitnessMsg::AskNow(Question {
            path,
            revision,
            kind,
        }));
        assert_eq!(refused(h), Some(NoAnswerReason::Stale), "текст другой");
    });
}

#[test]
fn only_the_signs_of_the_server_ask_for_the_parameters() {
    both(FILES, |h| {
        let signs = json!({"signatureHelpProvider": {"triggerCharacters": ["("]}});
        h.greeting(Some(able_to(signs)));
        text(h);
        ask(
            h,
            "a.rs",
            QuestionKind::Signature(SignatureTrigger::Typed('x'), at(0, 0)),
        );
        assert_eq!(refused(h), Some(NoAnswerReason::NotTrigger));
        for (call, kind, again) in [
            (SignatureTrigger::Typed('('), 2, false),
            (SignatureTrigger::Manual, 1, false),
            (SignatureTrigger::Moved, 3, true),
        ] {
            ask(h, "a.rs", QuestionKind::Signature(call, at(0, 0)));
            h.settle();
            let heard = h.heard("textDocument/signatureHelp");
            let context = &heard[0]["context"];
            assert_eq!(
                (&context["triggerKind"], &context["isRetrigger"]),
                (&json!(kind), &json!(again))
            );
        }
    });
}

/// Сказанное отказом - слова для пользователя; сохранённого ответа отказ не снимает и не помнится.
#[test]
fn error_of_the_server_is_not_remembered_and_does_not_follow_the_saved_answer() {
    both(FILES, |h| {
        text(h);
        h.answers(DEFINITION, Err("языковой сервер: занят"));
        ask(h, "a.rs", PLACE());
        h.settle();
        assert_eq!(
            refused(h),
            Some(NoAnswerReason::Failed("языковой сервер: занят".into()))
        );
        h.answers(DEFINITION, Ok(json!([])));
        let before = told(h).len();
        ask(h, "a.rs", PLACE());
        assert_eq!(told(h).len(), before, "отказ не помнится");
        h.settle();
        let fresh =
            |it: &Reply<ServerResponse>| matches!(it, Reply::Answered(ServerResponse::Fresh(_)));
        assert!(told(h).last().is_some_and(fresh));

        h.answers(DEFINITION, Err("занят"));
        ask(h, "a.rs", PLACE());
        h.settle();
        let cached =
            |it: &Reply<ServerResponse>| matches!(it, Reply::Answered(ServerResponse::Cached(_)));
        let all = told(h);
        assert_eq!(all.len(), before + 2, "{all:?}");
        assert!(cached(&all[before + 1]));
    });
}

/// Ссылка под указателем и переход к определению спрашивают одно: ответ общий. Свежий - следом,
/// только если он другой.
#[test]
fn saved_answer_comes_at_once_and_the_fresh_one_only_when_it_differs() {
    both(FILES, |h| {
        text(h);
        let place = |h: &Harness, line: usize| {
            let start = json!({"line": line, "character": 1});
            let uri = pepe_lib::lsp::uri(&h.path("b.rs"));

            json!([{"uri": uri, "range": {"start": start, "end": start}}])
        };
        h.answers(DEFINITION, Ok(place(h, 3)));
        ask(h, "a.rs", QuestionKind::Target(at(0, 0)));
        h.settle();
        ask(h, "a.rs", PLACE());
        let all = told(h);
        let Some(Reply::Answered(ServerResponse::Cached(said))) = all.last() else {
            panic!("{all:?}");
        };
        assert_eq!(
            *said.found,
            ServerAnswer::Places(vec![(h.path("b.rs"), 3, 1)])
        );
        let revision = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        assert_eq!(said.revision, revision);
        h.settle();
        assert_eq!(told(h).len(), all.len(), "свежий тот же");
        h.answers(DEFINITION, Ok(place(h, 4)));
        ask(h, "a.rs", PLACE());
        h.settle();
        assert_eq!(told(h).len(), all.len() + 2, "сохранённый и свежий");
        let Some(Reply::Answered(ServerResponse::Fresh(said))) = told(h).last().cloned() else {
            panic!("свежий - последним");
        };
        assert_eq!(
            *said.found,
            ServerAnswer::Places(vec![(h.path("b.rs"), 4, 1)])
        );
    });
}

/// Набор, параметры вызова и исправления спрашивают каждый раз.
#[test]
fn answers_given_while_typing_are_not_saved() {
    both(FILES, |h| {
        let more = json!({"signatureHelpProvider": {}, "codeActionProvider": true});
        h.greeting(Some(able_to(more)));
        text(h);
        for kind in [
            QuestionKind::Complete(at(0, 0)),
            QuestionKind::Signature(SignatureTrigger::Manual, at(0, 0)),
            QuestionKind::Fixes(Vec::new(), at(0, 0)),
        ] {
            let before = told(h).len();
            for round in 1..=2 {
                ask(h, "a.rs", kind.clone());
                assert_eq!(told(h).len(), before + round - 1, "{kind:?}");
                h.settle();
                assert_eq!(told(h).len(), before + round, "{kind:?}");
            }
        }
    });
}

#[test]
fn fixes_are_asked_with_the_problems_and_finished_by_the_server() {
    both(FILES, |h| {
        h.greeting(Some(able_to(json!({"codeActionProvider": true}))));
        text(h);
        let problem = Problem {
            start: at(0, 0),
            end: at(0, 5),
            error: true,
            message: "нет".into(),
            code: None,
        };
        let action = json!({"title": "исправить", "data": 1});
        h.answers("textDocument/codeAction", Ok(json!([action])));
        ask(h, "a.rs", QuestionKind::Fixes(vec![problem], at(0, 1)));
        h.settle();
        let heard = h.heard("textDocument/codeAction");
        assert_eq!(heard[0]["context"]["diagnostics"][0]["message"], "нет");
        let Some(Reply::Answered(ServerResponse::Fresh(said))) = told(h).last().cloned() else {
            panic!("исправления");
        };
        let ServerAnswer::Fixes(actions) = &*said.found else {
            panic!("{said:?}");
        };
        let lsp_types::CodeActionOrCommand::CodeAction(action) = &actions[0] else {
            panic!("{actions:?}");
        };
        let done = json!({"title": "исправить", "edit": {"changes": {}}});
        h.answers("codeAction/resolve", Ok(done));
        ask(h, "a.rs", QuestionKind::Resolve(Box::new(action.clone())));
        h.settle();
        assert_eq!(h.heard("codeAction/resolve")[0]["data"], 1);
        let Some(Reply::Answered(ServerResponse::Fresh(said))) = told(h).last().cloned() else {
            panic!("правки");
        };
        let edit = |action: &lsp_types::CodeAction| action.edit.is_some();
        assert!(matches!(&*said.found, ServerAnswer::ResolvedFix(Some(action)) if edit(action)));
    });
}

/// Сервер умер, не ответив; сброс `Servers` отвечает сам исполнитель.
#[test]
fn dead_server_and_fallen_servers_are_told_apart() {
    both(FILES, |h| {
        text(h);
        ask(h, "a.rs", PLACE());
        h.work();
        h.servers_die();
        h.settle();
        assert_eq!(refused(h), Some(NoAnswerReason::Died));
    });
    both(FILES, |h| {
        h.greeting(None);
        text(h);
        ask(h, "a.rs", PLACE());
        h.exec.panic_component(ComponentId::Servers);
        assert_eq!(told(h), [Reply::ServiceReset]);
        h.greeting(Some(able()));
        h.settle();
    });
}

/// Место в тексте - в единицах UTF-16; использования - без самого определения.
#[test]
fn place_is_asked_in_the_units_of_the_protocol() {
    both(&[("a.rs", "😀 имя\n")], |h| {
        text(h);
        for (method, name) in [
            (PlacesKind::Definition, DEFINITION),
            (PlacesKind::Implementation, "textDocument/implementation"),
            (PlacesKind::References, "textDocument/references"),
        ] {
            ask(h, "a.rs", QuestionKind::Places(method, at(0, 2)));
            h.settle();
            let heard = h.heard(name);
            assert_eq!(heard[0]["position"], json!({"line": 0, "character": 3}));
            let declared = &heard[0]["context"]["includeDeclaration"];
            let used = method == PlacesKind::References;
            assert_eq!(*declared, if used { json!(false) } else { Value::Null });
        }
        // Место за концом текста - не паника.
        ask(h, "a.rs", QuestionKind::Hover(at(9, 9)));
        h.settle();
        assert_eq!(
            h.heard(HOVER)[0]["position"],
            json!({"line": 9, "character": 0})
        );
    });
}

/// Вопрос о местах ждёт, пока сервер найдётся, запустится и прочтёт проект.
#[test]
fn question_about_places_waits_for_the_server_to_come_and_read_the_project() {
    both(FILES, |h| {
        h.greeting(None);
        h.ask_open("a.rs", false);
        while state(h).is_none() {
            let done = h.start();
            h.finish(done);
            h.exec.receive_background();
        }
        assert_eq!(state(h), Some(ServerState::Preparing));
        ask(h, "a.rs", PLACE());
        assert!(!defining(h), "сервер ещё ставится: горит его знак");
        h.settle();
        assert_eq!(state(h), Some(ServerState::Running));
        assert_eq!(served(h, Language::Rust).unwrap().name, None);
        assert!(defining(h));
        h.servers_ready();
        while h.exec.receive_background() {}
        h.work();
        assert_eq!(h.heard(DEFINITION).len(), 1);
        assert!(defining(h), "вопрос у сервера");
        h.settle();
        assert!(!defining(h));
        assert_eq!(told(h).len(), 1);

        progress(h, Progress::Begin, "чтение", None);
        ask(h, "a.rs", PLACE());
        ask(h, "b.rs", PLACE());
        h.settle();
        assert!(h.heard(DEFINITION).is_empty());
    });
}

#[test]
fn newer_question_about_places_takes_the_place_of_the_waiting_one() {
    both(FILES, |h| {
        h.greeting(None);
        text(h);
        ask(h, "a.rs", PLACE());
        ask(
            h,
            "a.rs",
            QuestionKind::Places(PlacesKind::References, at(1, 0)),
        );
        h.servers_ready();
        h.settle();
        assert!(h.heard(DEFINITION).is_empty());
        assert_eq!(h.heard("textDocument/references").len(), 1);
        assert_eq!(told(h).len(), 1);
    });
}

/// Пока сервер читает проект, ответов обо всём проекте нет, а дополнение есть.
#[test]
fn first_reading_of_the_project_holds_the_questions_about_it() {
    both(FILES, |h| {
        text(h);
        progress(h, Progress::Begin, "чтение", Some(10));
        assert_eq!(activity(h), Some((WorkIndicator::Indexing, Some(10))));
        assert!(!served(h, Language::Rust).unwrap().project_indexed);
        for kind in [
            QuestionKind::Hover(at(0, 0)),
            QuestionKind::Target(at(0, 0)),
        ] {
            let before = told(h).len();
            ask(h, "a.rs", kind);
            assert_eq!(told(h).len(), before + 1);
            assert_eq!(refused(h), Some(NoAnswerReason::NotReady));
        }
        ask(h, "a.rs", QuestionKind::Complete(at(0, 0)));
        h.settle();
        assert_eq!(h.heard("textDocument/completion").len(), 1);
        ask(h, "a.rs", PLACE());
        h.settle();
        assert!(h.heard(DEFINITION).is_empty());
        assert_eq!(
            activity(h),
            Some((WorkIndicator::Indexing, Some(10))),
            "чтение важнее"
        );

        progress(h, Progress::Begin, "ещё", Some(50));
        assert_eq!(
            activity(h),
            Some((WorkIndicator::Indexing, Some(30))),
            "среднее"
        );
        progress(h, Progress::Report, "чтение", None);
        assert_eq!(activity(h), Some((WorkIndicator::Indexing, Some(30))));
        progress(h, Progress::End, "чтение", None);
        h.work();
        assert_eq!(h.heard(DEFINITION).len(), 1, "первое чтение кончилось");
        assert!(served(h, Language::Rust).unwrap().project_indexed);
        // Дальнейшая индексация вопросов не держит, а знак вопроса важнее её знака.
        assert!(defining(h));
        assert_eq!(activity(h), None);
        h.settle();
        assert_eq!(activity(h), Some((WorkIndicator::Referencing, Some(50))));
        progress(h, Progress::Report, "ещё", Some(70));
        assert_eq!(activity(h), Some((WorkIndicator::Referencing, Some(70))));
        progress(h, Progress::End, "ещё", None);
        assert_eq!(activity(h), None);
        ask(h, "a.rs", QuestionKind::Hover(at(0, 0)));
        h.settle();
        assert_eq!(refused(h), None);
    });
}

/// Вопрос о подсказках в коде - о тексте, который сервер узнал, и ответ называет его.
#[test]
fn question_about_the_lines_is_asked_about_the_text_the_server_has() {
    both(FILES, |h| {
        text(h);
        // Пробелы: текст серверу досылает только свой вопрос, не дополнение.
        h.key(" ");
        ask(h, "a.rs", QuestionKind::Inlays(0..2));
        h.key(" ");
        h.settle();
        assert_eq!(told(h), []);
        h.wait(300);
        h.settle();
        let revision = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        let all = told(h);
        let [Reply::Answered(ServerResponse::Fresh(said))] = &all[..] else {
            panic!("{all:?}");
        };
        assert_eq!(said.revision, revision);
        let heard = h.heard("textDocument/inlayHint");
        assert_eq!(heard[0]["range"]["end"], json!({"line": 2, "character": 0}));

        // Текст уже у сервера - ждать нечего, хотя пауза набора ещё идёт.
        h.key(" ");
        ask(h, "a.rs", QuestionKind::Complete(at(0, 0)));
        ask(h, "a.rs", QuestionKind::Inlays(0..1));
        h.settle();
        assert_eq!(told(h).len(), 2);
    });
    both(FILES, |h| {
        h.greeting(Some(json!({"result": {"capabilities": {}}})));
        text(h);
        ask(h, "a.rs", QuestionKind::Inlays(0..2));
        assert_eq!(refused(h), Some(NoAnswerReason::Unable));
        h.servers_die();
        h.settle();
        ask(h, "a.rs", QuestionKind::Inlays(0..2));
        assert_eq!(refused(h), Some(NoAnswerReason::NotReady), "ждать некого");
    });
}

/// Иерархия - о проекте: текст серверу не досылается.
#[test]
fn hierarchy_does_not_send_the_text() {
    both(FILES, |h| {
        h.greeting(Some(able_to(json!({"typeHierarchyProvider": true}))));
        text(h);
        h.notes();
        h.key(" ");
        let range =
            json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}});
        let item = json!({"name": "А", "kind": 5, "uri": "file:///b.rs", "range": range, "selectionRange": range});
        let typed: lsp_types::TypeHierarchyItem = serde_json::from_value(item.clone()).unwrap();
        let file = h.path("b.rs");
        for (step, method) in [
            (
                HierarchyRequest::Prepare(file, at(0, 3)),
                "textDocument/prepareTypeHierarchy",
            ),
            (
                HierarchyRequest::Supertypes(Box::new(typed.clone())),
                "typeHierarchy/supertypes",
            ),
            (
                HierarchyRequest::Subtypes(Box::new(typed.clone())),
                "typeHierarchy/subtypes",
            ),
        ] {
            h.answers(method, Ok(json!([item])));
            // Иерархию открытого текста спрашивает и `Nav`: его вопрос забран до просьбы.
            h.heard(method);
            ask(h, "a.rs", QuestionKind::TypeHierarchy(step));
            h.settle();
            assert_eq!(h.heard(method).len(), 1);
            let Some(Reply::Answered(ServerResponse::Fresh(said))) = told(h).last().cloned() else {
                panic!("{method}");
            };
            assert_eq!(
                *said.found,
                ServerAnswer::TypeHierarchy(vec![typed.clone()])
            );
        }
        assert!(h.notes().is_empty());
        ask(
            h,
            "a.rs",
            QuestionKind::TypeHierarchy(HierarchyRequest::Outline(h.path("b.rs"))),
        );
        h.settle();
        let asked = h.heard("textDocument/documentSymbol");
        let uri = json!(pepe_lib::lsp::uri(&h.path("b.rs")));
        assert_eq!(asked.last().unwrap()["textDocument"]["uri"], uri);
    });
}

/// JavaScript и TypeScript обслуживает один процесс, язык называет каждый текст.
#[test]
fn languages_of_one_server_share_the_process() {
    both(&[("a.js", "a\n"), ("b.ts", "b\n"), ("c.tsx", "c\n")], |h| {
        h.configure(|_| {});
        for name in ["a.js", "b.ts", "c.tsx"] {
            h.open(name, false);
        }
        assert_eq!((h.started(), h.servers()), (1, vec![Language::JavaScript]));
        let mut notes = h.notes();
        notes.sort();
        assert_eq!(notes, ["open a.js", "open b.ts", "open c.tsx"]);
        h.configure(|it| it.languages[Language::JavaScript.module()] = false);
        assert_eq!(h.started(), 1, "TypeScript он ещё нужен");
        assert_eq!(h.notes(), ["close a.js"]);
    });
}

/// Другая команда в настройках: прежний процесс погашен, тексты - новому; отложенный поднят.
#[test]
fn other_command_replaces_the_server_and_raises_the_fallen() {
    let python = Language::Python.module();
    for fallen in [false, true] {
        both(FILES, |h| {
            h.open("a.py", false);
            h.problems("a.py", &[0]);
            h.settle();
            text(h);
            if fallen {
                h.servers_die();
                h.settle();
                assert_eq!(h.servers(), []);
            }
            h.notes();
            let before = h.started();
            h.other_command("другой");
            h.settle();
            let custom = &h
                .see::<crate::config::view::ToolCommands>(&())
                .unwrap()
                .servers;
            assert_eq!(custom[python].command, "другой");
            assert_eq!(h.started(), before + 1, "Rust прежний");
            assert!(h.notes().contains(&"open a.py".into()));
            assert!(h.see::<Problems>(&h.path("a.py")).is_none());
            assert!(served(h, Language::Python).unwrap().name.is_some());
        });
    }
}

/// Упавший при запуске сервер поднимают просьба о местах и смена проекта.
#[test]
fn fallen_server_is_raised_by_the_request_and_by_another_project() {
    let raise: [fn(&mut Harness); 2] = [
        |h| ask(h, "a.rs", PLACE()),
        |h| {
            let root = h.path("другой");
            std::fs::create_dir_all(&root).unwrap();
            h.exec.set_project(root);
        },
    ];
    for (case, raise) in raise.into_iter().enumerate() {
        for reversed in [false, true] {
            let mut h = Harness::new(FILES, reversed);
            text(&mut h);
            h.servers_die();
            h.settle();
            let (words, _) = h.notice().unwrap();
            assert_eq!(
                words,
                "языковой сервер остановился: Ctrl+B запустит его заново"
            );
            assert_eq!(state(&h), Some(ServerState::Waits));
            ask(&mut h, "a.rs", QuestionKind::Hover(at(0, 0)));
            assert_eq!(
                (refused(&h), h.started()),
                (Some(NoAnswerReason::NotReady), 1)
            );
            raise(&mut h);
            h.settle();
            assert_eq!((h.started(), h.servers().len()), (2, 1), "{case}");
            if case == 0 {
                let last = told(&h).last().cloned();
                assert!(matches!(
                    last,
                    Some(Reply::Answered(ServerResponse::Fresh(_)))
                ));
            }
        }
    }
}

#[test]
fn other_project_puts_the_servers_out_and_starts_them_there() {
    for reversed in [false, true] {
        let mut h = Harness::new(FILES, reversed);
        text(&mut h);
        let root = h.path("другой");
        std::fs::create_dir_all(&root).unwrap();
        h.exec.set_project(root.clone());
        h.settle();
        assert_eq!((h.started(), h.servers().len()), (2, 1));
        assert_eq!(h.starts().last().unwrap().root, root);
    }
}

/// Сервер ответил на приветствие отказом или не запустился: причина сказана, сам он не
/// поднимается, ждавшему - отказ.
#[test]
fn server_that_did_not_start_tells_why_and_waits_for_the_request() {
    let refusal = json!({"error": {"message": "нет лицензии"}});
    for (greeting, words) in [
        (
            Some(refusal),
            "языковой сервер: нет лицензии: Ctrl+B запустит его заново",
        ),
        (None, "не удалось запустить"),
    ] {
        both(FILES, |h| {
            h.greeting(None);
            text(h);
            ask(h, "a.rs", PLACE());
            match greeting.clone() {
                Some(said) => h.signal(|| ServerEvent::from_initialize(&mut said.clone())),
                None => h.signal(|| ServerEvent::NotStarted("не удалось запустить".into())),
            }
            while h.exec.receive_background() {}
            h.fallen(Language::Rust);
            assert_eq!(h.notice().unwrap().0, words);
            assert_eq!(refused(h), Some(NoAnswerReason::Died));
            h.key("x");
            h.open("b.rs", false);
            assert_eq!((h.started(), h.servers().len()), (1, 0));
        });
    }
}

#[test]
fn server_that_lived_long_comes_back_by_itself_and_tells_so() {
    both(FILES, |h| {
        text(h);
        h.wait(60_000);
        h.servers_die();
        h.settle();
        assert_eq!(
            h.notice().unwrap().0,
            "языковой сервер остановился и запущен заново"
        );
        assert_eq!((h.started(), state(h)), (2, Some(ServerState::Running)));
    });
}

/// Команды нет: причина сказана, сервер ждёт просьбы и по ней ищется снова.
#[test]
fn command_not_found_waits_for_the_request() {
    both(FILES, |h| {
        h.no_server(Some("нет сети"));
        text(h);
        assert_eq!(h.notice().unwrap().0, "нет сети");
        assert_eq!((h.started(), state(h)), (0, Some(ServerState::Waits)));
        h.open("b.rs", false);
        assert_eq!(h.provided().len(), 1, "открытие файла не ищет снова");
        ask(h, "a.rs", PLACE());
        h.settle();
        assert_eq!(refused(h), Some(NoAnswerReason::NotReady));
        h.no_server(None);
        ask(h, "a.rs", PLACE());
        h.settle();
        assert_eq!(h.provided().len(), 3);
        assert_eq!((refused(h), h.started()), (None, 1));
    });
}

/// Настройки сервера для чужого кода - только в окне просмотра.
#[test]
fn foreign_code_is_served_without_building_it() {
    for review in [false, true] {
        both(FILES, |h| {
            if review {
                h.exec.send(ServersMsg::Review);
            }
            text(h);
            let options = h.starts()[0].options.clone();
            assert_eq!(options.is_some(), review);
            let macros = options.map(|it| it["procMacro"]["enable"].clone());
            assert_eq!(macros, review.then_some(json!(false)));
        });
    }
}

/// Большой текст и нетекст серверу не показывают.
#[test]
fn server_is_not_shown_what_is_not_parsed() {
    both(FILES, |h| {
        text(h);
        h.notes();
        let big = "я".repeat(Language::Rust.limit() / 2 + 1);
        h.key("Ctrl+A");
        h.change_on_disk("a.rs", &big);
        h.settle();
        assert_eq!(h.notes(), ["close a.rs"], "вырос за порог");
        std::fs::write(h.path("c.rs"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("c.rs", false);
        assert!(h.notes().is_empty());
        ask(h, "c.rs", QuestionKind::Hover(at(0, 0)));
        assert_eq!(refused(h), Some(NoAnswerReason::NoServer));
    });
}

/// Правка уходит диапазоном (его сверяет подложной сервер), целиком - когда он их не принимает.
#[test]
fn edit_goes_as_a_range_where_the_server_takes_them() {
    both(&[("a.rs", "😀 раз\nдва\n")], |h| {
        text(h);
        h.key("Right");
        for key in [" ", "Enter", " ", "Backspace", "Down", " "] {
            h.key(key);
        }
        h.wait(300);
        h.settle();
        assert_eq!(h.ranges(), [true]);
        h.change_on_disk("a.rs", "другой\n");
        h.wait(300);
        h.settle();
    });
    both(FILES, |h| {
        h.greeting(Some(
            json!({"result": {"capabilities": {"textDocumentSync": 1}}}),
        ));
        text(h);
        h.key("x");
        h.wait(300);
        h.settle();
        assert_eq!(h.ranges(), [false]);
    });
}

/// Вопрос у места досылает текст, а токены и строение спрашиваются после паузы.
#[test]
fn text_sent_by_the_question_is_coloured_after_the_pause() {
    both(FILES, |h| {
        let legend = json!({"tokenTypes": ["function"], "tokenModifiers": []});
        let more = json!({"semanticTokensProvider": {"full": true, "legend": legend}});
        h.greeting(Some(able_to(more)));
        let tokens = "textDocument/semanticTokens/full";
        h.answers(tokens, Ok(json!({"data": [0, 0, 5, 0, 0, 1, 0, 4, 0, 0]})));
        text(h);
        let seen = |h: &Harness| {
            let decor = h.see::<Decorations>(&(ComponentId::Servers, h.path("a.rs")))?;
            let tokens = decor.tokens.clone()?;

            Some(
                tokens
                    .iter()
                    .map(|it| (it.line, it.start, it.length))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(seen(h), Some(vec![(0, 0, 5), (1, 0, 4)]));
        assert_eq!(h.heard(tokens).len(), 1);
        h.notes();
        h.key("Enter");
        assert_eq!(seen(h), Some(vec![(1, 0, 5), (2, 0, 4)]), "едут за правкой");
        ask(h, "a.rs", QuestionKind::Complete(at(0, 0)));
        h.settle();
        assert_eq!(h.notes(), [CHANGE]);
        assert!(h.heard(tokens).is_empty());
        h.key("x");
        h.work();
        h.wait(300);
        h.work();
        assert_eq!(h.heard(tokens).len(), 1);
        // Ответ о прежнем тексте встаёт на места нынешнего.
        h.key("Enter");
        h.settle();
        assert_eq!(seen(h), Some(vec![(0, 0, 5)]));
        h.close("a.rs");
        h.exec.send(TextsMsg::CloseDiscarding {
            paths: vec![h.path("a.rs")],
        });
        assert_eq!(seen(h), None);
        h.settle();
    });
}

/// Замечания приходят и к закрытому файлу: их видно в дереве.
#[test]
fn problems_of_a_closed_file_are_kept_until_the_server_takes_them_back() {
    both(FILES, |h| {
        text(h);
        let path = h.path("b.rs");
        let problem = |line| Problem {
            start: at(line, 0),
            end: at(line, 2),
            error: false,
            message: "лишнее".into(),
            code: None,
        };
        let say = |h: &mut Harness, problems: Vec<Problem>| {
            h.signal(|| ServerEvent::Problems {
                path: path.clone(),
                revision: None,
                problems: problems.clone(),
            });
            while h.exec.receive_background() {}
        };
        say(h, vec![problem(0)]);
        assert_eq!(h.noted("b.rs"), [(0, "лишнее".into())]);
        h.open("b.rs", false);
        h.key("Enter");
        assert_eq!(h.noted("b.rs"), [(1, "лишнее".into())], "едет за правкой");
        say(h, Vec::new());
        assert!(h.see::<Problems>(&path).is_none());
        say(h, vec![problem(0)]);
        h.exec.send(TextsMsg::CloseDiscarding {
            paths: vec![path.clone()],
        });
        assert!(h.see::<Problems>(&path).is_none(), "закрыт");
        h.settle();
    });
}

/// Строение открытого файла приходит без вопроса; сервер, который его не даёт, не спрошен.
#[test]
fn outline_is_asked_only_where_the_server_gives_it() {
    both(FILES, |h| {
        text(h);
        assert!(h.outline("a.rs").is_some());
        assert!(served(h, Language::Rust).unwrap().symbols);
        h.greeting(Some(json!({"result": {"capabilities": {}}})));
        h.open("a.py", false);
        h.heard("textDocument/documentSymbol");
        assert_eq!(h.outline("a.py"), None);
        assert!(!served(h, Language::Python).unwrap().symbols);
    });
}

/// Языка выключили во время поиска команды: найденный сервер не запускается.
#[test]
fn language_turned_off_while_the_server_is_looked_for() {
    both(FILES, |h| {
        h.ask_open("a.rs", false);
        while state(h) != Some(ServerState::Preparing) {
            let done = h.start();
            h.finish(done);
            h.exec.receive_background();
        }
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.settle();
        assert_eq!(h.started(), 0);
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.settle();
        assert_eq!((h.started(), state(h)), (1, Some(ServerState::Running)));
    });
}
