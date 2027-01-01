//! Сценарии серверов языка: запуск и остановка, готовность, вопросы и ответы, причины отказа,
//! отправка текстов.

use pepe_core::TextPosition;
use pepe_lib::{
    diag::Problem,
    infra::failure::Failure,
    lsp::{LocationKind, Progress, SignatureTrigger},
};
use pepe_ui::text::{Phrase, UiText, Wording};
use serde_json::{Value, json};

use super::{
    harness::{Harness, default_capabilities, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::{
        ComponentId, Reply,
        view::{WorkRank, WorkView},
    },
    servers::{
        msg::{
            HierarchyRequest, NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse,
            ServersMsg,
        },
        view::{
            FIRST_WORK_DELAY, LOST_EVENTS_DELAY, LanguageServer, LanguageServerView, Problems,
            ServerState, TYPING_DELAY,
        },
    },
    status::view::shown_work,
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

fn text_position(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

/// Спрашивает сервер о нынешней ревизии файла `name`.
fn ask_server(h: &mut Harness, name: &str, kind: QuestionKind) {
    let path = h.path(name);
    let revision = h.see::<Text>(&path).map_or(0, |text| text.revision());
    let question = ServerQuestion {
        path,
        revision,
        kind,
    };
    h.exec.send(ObserverProbeMsg::AskServer(question));
}

/// Все ответы, полученные тестовым компонентом, по порядку.
fn received_replies(h: &Harness) -> Vec<Reply<ServerResponse>> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |it| it.responses.clone())
}

fn refusal_reason(h: &Harness) -> Option<NoAnswerReason> {
    match received_replies(h).last()? {
        Reply::Answered(ServerResponse::Refused(reason)) => Some(reason.clone()),
        _ => None,
    }
}

fn server_view(h: &Harness, language: Language) -> Option<LanguageServerView> {
    h.see::<LanguageServer>(&language.module()).cloned()
}

fn rust_server_state(h: &Harness) -> Option<ServerState> {
    server_view(h, Language::Rust).map(|it| it.state)
}

/// Показанная работа: подпись и доля.
fn labeled_work(h: &Harness) -> Option<(UiText, Option<u64>)> {
    shown_work(&h.exec.views()).map(|work| (work.label, work.percent))
}

fn is_querying(h: &Harness) -> bool {
    let is_waiting =
        |work: &WorkView| work.label == UiText::WorkDefining && work.rank == WorkRank::Requested;

    h.query_works().contains(&UiText::WorkDefining)
        || h.works_of(ComponentId::Servers).iter().any(is_waiting)
}

fn send_progress(h: &mut Harness, kind: Progress, token: &str, percent: Option<u64>) {
    h.signal(|| ServerEvent::Progress(kind, token.into(), percent));
    h.receive_all();
}

/// Ответ поддельного сервера на `initialize`, где к обычным возможностям добавлены `extra`.
fn initialize_result_with(extra: Value) -> Value {
    let mut result = default_capabilities();
    let capabilities = result.pointer_mut("/result/capabilities").unwrap();
    let capabilities = capabilities.as_object_mut().unwrap();
    capabilities.extend(extra.as_object().unwrap().clone());

    result
}

fn open_rust_file(h: &mut Harness) {
    h.open("a.rs", false);
}

const DEFINITION_QUESTION: fn() -> QuestionKind =
    || QuestionKind::Locations(LocationKind::Definition, text_position(0, 0));

/// Чего сервер не умеет, о том его не спрашивают.
#[test]
fn server_is_not_asked_what_it_cannot_do() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(Some(json!({"result": {"capabilities": {}}})));
        h.configure(|_| {});
        open_rust_file(h);
        h.settle();
        let locations = [
            LocationKind::Definition,
            LocationKind::References,
            LocationKind::Implementation,
        ];
        let kinds = [
            QuestionKind::Hover(text_position(0, 0)),
            QuestionKind::Target(text_position(0, 0)),
            QuestionKind::Complete(text_position(0, 0)),
        ];
        let locations = locations.map(|kind| QuestionKind::Locations(kind, text_position(0, 0)));
        for kind in kinds.into_iter().chain(locations) {
            ask_server(h, "a.rs", kind.clone());
            assert_eq!(refusal_reason(h), Some(NoAnswerReason::Unable), "{kind:?}");
        }
    });
}

/// У каждого отказа своя причина.
#[test]
fn every_refusal_tells_why() {
    in_both_orders(FILES, |h| {
        h.configure(|_| {});
        for name in ["a.txt", "a.json"] {
            h.open(name, false);
            ask_server(h, name, QuestionKind::Hover(text_position(0, 0)));
            assert_eq!(refusal_reason(h), Some(NoAnswerReason::NoServer), "{name}");
        }
        assert_eq!(h.notice(), None);
        ask_server(h, "a.json", DEFINITION_QUESTION());
        let notice = h.notice().unwrap().0;
        assert_eq!(notice, "у языка json нет языкового сервера");

        ask_server(h, "b.rs", QuestionKind::Hover(text_position(0, 0)));
        assert_eq!(
            refusal_reason(h),
            Some(NoAnswerReason::Stale),
            "файл закрыт"
        );

        h.set_initialize_result(None);
        open_rust_file(h);
        for kind in [
            QuestionKind::Hover(text_position(0, 0)),
            QuestionKind::Target(text_position(0, 0)),
            QuestionKind::Complete(text_position(0, 0)),
            QuestionKind::Signature(SignatureTrigger::Manual, text_position(0, 0)),
            QuestionKind::Fixes(Vec::new(), text_position(0, 0)),
            QuestionKind::TypeHierarchy(HierarchyRequest::Outline(h.path("b.rs"))),
        ] {
            let reply_count = received_replies(h).len();
            ask_server(h, "a.rs", kind.clone());
            assert_eq!(received_replies(h).len(), reply_count + 1, "{kind:?}");
            assert_eq!(
                refusal_reason(h),
                Some(NoAnswerReason::NotReady),
                "{kind:?}"
            );
        }
        h.servers_ready();
        h.settle();
        for kind in [
            QuestionKind::Signature(SignatureTrigger::Manual, text_position(0, 0)),
            QuestionKind::Fixes(Vec::new(), text_position(0, 0)),
            QuestionKind::TypeHierarchy(HierarchyRequest::Outline(h.path("b.rs"))),
        ] {
            let reply_count = received_replies(h).len();
            ask_server(h, "a.rs", kind.clone());
            assert_eq!(received_replies(h).len(), reply_count + 1, "{kind:?}");
            assert_eq!(refusal_reason(h), Some(NoAnswerReason::Unable), "{kind:?}");
        }
        let path = h.path("a.rs");
        let revision = h.see::<Text>(&path).unwrap().revision();
        h.key("x");
        let kind = QuestionKind::Hover(text_position(0, 0));
        h.exec.send(ObserverProbeMsg::AskServer(ServerQuestion {
            path,
            revision,
            kind,
        }));
        assert_eq!(
            refusal_reason(h),
            Some(NoAnswerReason::Stale),
            "текст другой"
        );
    });
}

#[test]
fn only_the_signs_of_the_server_ask_for_the_parameters() {
    in_both_orders(FILES, |h| {
        let capabilities = json!({"signatureHelpProvider": {"triggerCharacters": ["("]}});
        h.set_initialize_result(Some(initialize_result_with(capabilities)));
        open_rust_file(h);
        ask_server(
            h,
            "a.rs",
            QuestionKind::Signature(SignatureTrigger::Typed("x".into()), text_position(0, 0)),
        );
        assert_eq!(refusal_reason(h), Some(NoAnswerReason::NotTrigger));
        for (trigger, trigger_kind, is_retrigger) in [
            (SignatureTrigger::Typed("(".into()), 2, false),
            (SignatureTrigger::Typed("(x".into()), 3, false),
            (SignatureTrigger::Manual, 1, false),
            (SignatureTrigger::Moved, 3, true),
        ] {
            ask_server(
                h,
                "a.rs",
                QuestionKind::Signature(trigger, text_position(0, 0)),
            );
            h.settle();
            let requests = h.take_requests("textDocument/signatureHelp");
            let context = &requests[0]["context"];
            assert_eq!(
                (&context["triggerKind"], &context["isRetrigger"]),
                (&json!(trigger_kind), &json!(is_retrigger))
            );
        }
    });
}

/// Причина отказа - текст для пользователя. Отказ не сохраняется, а сохранённого прежде ответа не
/// отменяет.
#[test]
fn error_of_the_server_is_not_remembered_and_does_not_follow_the_saved_answer() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        h.answers(DEFINITION, Err("занят"));
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        h.settle();
        assert_eq!(
            refusal_reason(h),
            Some(NoAnswerReason::Failed(Failure::new(
                UiText::ServerRefused,
                "занят"
            )))
        );
        h.answers(DEFINITION, Ok(json!([])));
        let reply_count = received_replies(h).len();
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        assert_eq!(received_replies(h).len(), reply_count, "отказ не помнится");
        h.settle();
        let is_fresh =
            |it: &Reply<ServerResponse>| matches!(it, Reply::Answered(ServerResponse::Fresh(_)));
        assert!(received_replies(h).last().is_some_and(is_fresh));

        h.answers(DEFINITION, Err("занят"));
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        h.settle();
        let is_cached =
            |it: &Reply<ServerResponse>| matches!(it, Reply::Answered(ServerResponse::Cached(_)));
        let replies = received_replies(h);
        assert_eq!(replies.len(), reply_count + 2, "{replies:?}");
        assert!(is_cached(&replies[reply_count + 1]));
    });
}

/// Ссылка под указателем и переход к определению пользуются одним сохранённым ответом. Новый ответ
/// приходит следом, только если он другой.
#[test]
fn saved_answer_comes_at_once_and_the_fresh_one_only_when_it_differs() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        let definition_at = |h: &Harness, line: usize| {
            let start = json!({"line": line, "character": 1});
            let uri = pepe_lib::lsp::uri(&h.path("b.rs"));

            json!([{"uri": uri, "range": {"start": start, "end": start}}])
        };
        h.answers(DEFINITION, Ok(definition_at(h, 3)));
        ask_server(h, "a.rs", QuestionKind::Target(text_position(0, 0)));
        h.settle();
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        let replies = received_replies(h);
        let Some(Reply::Answered(ServerResponse::Cached(answer))) = replies.last() else {
            panic!("{replies:?}");
        };
        assert_eq!(
            *answer.answer,
            ServerAnswer::Locations(vec![(h.path("b.rs"), 3, 1)])
        );
        let revision = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        assert_eq!(answer.revision, revision);
        h.settle();
        assert_eq!(received_replies(h).len(), replies.len(), "свежий тот же");
        h.answers(DEFINITION, Ok(definition_at(h, 4)));
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        h.settle();
        assert_eq!(
            received_replies(h).len(),
            replies.len() + 2,
            "сохранённый и свежий"
        );
        let Some(Reply::Answered(ServerResponse::Fresh(answer))) =
            received_replies(h).last().cloned()
        else {
            panic!("свежий - последним");
        };
        assert_eq!(
            *answer.answer,
            ServerAnswer::Locations(vec![(h.path("b.rs"), 4, 1)])
        );
    });
}

/// Ответы для дополнения, параметров вызова и исправлений не сохраняются: сервер спрашивают каждый
/// раз.
#[test]
fn answers_given_while_typing_are_not_saved() {
    in_both_orders(FILES, |h| {
        let capabilities = json!({"signatureHelpProvider": {}, "codeActionProvider": true});
        h.set_initialize_result(Some(initialize_result_with(capabilities)));
        open_rust_file(h);
        for kind in [
            QuestionKind::Complete(text_position(0, 0)),
            QuestionKind::Signature(SignatureTrigger::Manual, text_position(0, 0)),
            QuestionKind::Fixes(Vec::new(), text_position(0, 0)),
        ] {
            let reply_count = received_replies(h).len();
            for round in 1..=2 {
                ask_server(h, "a.rs", kind.clone());
                assert_eq!(
                    received_replies(h).len(),
                    reply_count + round - 1,
                    "{kind:?}"
                );
                h.settle();
                assert_eq!(received_replies(h).len(), reply_count + round, "{kind:?}");
            }
        }
    });
}

#[test]
fn fixes_are_asked_with_the_problems_and_finished_by_the_server() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(Some(initialize_result_with(
            json!({"codeActionProvider": true}),
        )));
        open_rust_file(h);
        let problem = Problem {
            start: text_position(0, 0),
            end: text_position(0, 5),
            is_error: true,
            message: "нет".into(),
            diagnostic: super::harness::sent_diagnostic("нет"),
        };
        let action = json!({"title": "исправить", "data": 1});
        h.answers("textDocument/codeAction", Ok(json!([action])));
        ask_server(
            h,
            "a.rs",
            QuestionKind::Fixes(vec![problem], text_position(0, 1)),
        );
        h.settle();
        let requests = h.take_requests("textDocument/codeAction");
        assert_eq!(requests[0]["context"]["diagnostics"][0]["message"], "нет");
        let Some(Reply::Answered(ServerResponse::Fresh(answer))) =
            received_replies(h).last().cloned()
        else {
            panic!("исправления");
        };
        let ServerAnswer::Fixes(actions) = &*answer.answer else {
            panic!("{answer:?}");
        };
        let lsp_types::CodeActionOrCommand::CodeAction(action) = &actions[0] else {
            panic!("{actions:?}");
        };
        let resolved_action = json!({"title": "исправить", "edit": {"changes": {}}});
        h.answers("codeAction/resolve", Ok(resolved_action));
        ask_server(h, "a.rs", QuestionKind::Resolve(Box::new(action.clone())));
        h.settle();
        assert_eq!(h.take_requests("codeAction/resolve")[0]["data"], 1);
        let Some(Reply::Answered(ServerResponse::Fresh(answer))) =
            received_replies(h).last().cloned()
        else {
            panic!("правки");
        };
        let has_edit = |action: &lsp_types::CodeAction| action.edit.is_some();
        assert!(
            matches!(&*answer.answer, ServerAnswer::ResolvedFix(Some(action)) if has_edit(action))
        );
    });
}

/// Если сервер умер, не ответив, причина отказа - `Died`. Если сброшен `Servers`, спросивший
/// получает `ServiceReset`.
#[test]
fn dead_server_and_panicked_servers_are_distinguished() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        h.work();
        h.servers_die();
        h.settle();
        assert_eq!(refusal_reason(h), Some(NoAnswerReason::Died));
    });
    in_both_orders(FILES, |h| {
        h.set_initialize_result(None);
        open_rust_file(h);
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        h.exec.panic_component(ComponentId::Servers);
        assert_eq!(received_replies(h), [Reply::ServiceReset]);
        h.set_initialize_result(Some(default_capabilities()));
        h.settle();
    });
}

/// Место в тексте передаётся серверу в единицах UTF-16. Использования спрашиваются без самого
/// определения.
#[test]
fn place_is_asked_in_the_units_of_the_protocol() {
    in_both_orders(&[("a.rs", "😀 имя\n")], |h| {
        open_rust_file(h);
        for (kind, method) in [
            (LocationKind::Definition, DEFINITION),
            (LocationKind::Implementation, "textDocument/implementation"),
            (LocationKind::References, "textDocument/references"),
        ] {
            ask_server(
                h,
                "a.rs",
                QuestionKind::Locations(kind, text_position(0, 2)),
            );
            h.settle();
            let requests = h.take_requests(method);
            assert_eq!(requests[0]["position"], json!({"line": 0, "character": 3}));
            let include_declaration = &requests[0]["context"]["includeDeclaration"];
            let is_references = kind == LocationKind::References;
            assert_eq!(
                *include_declaration,
                if is_references {
                    json!(false)
                } else {
                    Value::Null
                }
            );
        }
        // Место за концом текста паники не вызывает.
        ask_server(h, "a.rs", QuestionKind::Hover(text_position(9, 9)));
        h.settle();
        assert_eq!(
            h.take_requests(HOVER)[0]["position"],
            json!({"line": 9, "character": 0})
        );
    });
}

/// Вопрос о местах ждёт, пока сервер найдут и запустят, а он прочитает проект.
#[test]
fn question_about_places_waits_for_the_server_to_come_and_read_the_project() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(None);
        h.ask_open("a.rs", false);
        while rust_server_state(h).is_none() {
            let finished_works = h.run_works();
            h.finish(finished_works);
            h.exec.receive_background();
        }
        assert_eq!(rust_server_state(h), Some(ServerState::Preparing));
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        assert!(!is_querying(h), "сервер ещё ставится: горит его знак");
        h.settle();
        assert_eq!(rust_server_state(h), Some(ServerState::Running));
        assert_eq!(server_view(h, Language::Rust).unwrap().name, None);
        assert!(is_querying(h));
        h.servers_ready();
        h.receive_all();
        h.work();
        assert_eq!(h.take_requests(DEFINITION).len(), 1);
        assert!(is_querying(h), "вопрос у сервера");
        h.settle();
        assert!(!is_querying(h));
        assert_eq!(received_replies(h).len(), 1);

        send_progress(h, Progress::Begin, "чтение", None);
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        ask_server(h, "b.rs", DEFINITION_QUESTION());
        h.settle();
        assert!(h.take_requests(DEFINITION).is_empty());
    });
}

/// Сервер готов, но о чтении проекта сообщает чуть позже: просьба, которая его ждала, не уходит
/// раньше конца чтения, а если сервер ничего не читает - уходит по сроку.
#[test]
fn request_waits_for_the_first_reading_to_begin() {
    for reads_project in [true, false] {
        in_both_orders(FILES, |h| {
            h.set_initialize_result(None);
            open_rust_file(h);
            ask_server(h, "a.rs", DEFINITION_QUESTION());
            h.wait(100);
            h.servers_ready();
            h.settle();
            assert!(
                h.take_requests(DEFINITION).is_empty(),
                "чтение ещё может начаться"
            );
            if reads_project {
                send_progress(h, Progress::Begin, "чтение", None);
                h.advance_and_wake(2 * FIRST_WORK_DELAY);
                h.settle();
                assert!(h.take_requests(DEFINITION).is_empty());
                send_progress(h, Progress::End, "чтение", None);
            } else {
                h.advance_and_wake(FIRST_WORK_DELAY);
            }
            h.settle();
            assert_eq!(h.take_requests(DEFINITION).len(), 1, "{reads_project}");
        });
    }
}

/// События о файлах потеряны: что сменилось, серверу не назвать, и он запускается заново - один
/// раз, когда потери кончились.
#[test]
fn lost_events_start_the_server_anew() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        h.settle();
        let start_count = h.server_start_count();
        for _ in 0..3 {
            h.watch_lost();
            h.receive_all();
            h.advance_and_wake(LOST_EVENTS_DELAY / 2);
        }
        h.settle();
        assert_eq!(h.server_start_count(), start_count, "потери ещё идут");
        h.advance_and_wake(LOST_EVENTS_DELAY);
        h.settle();
        assert_eq!(h.server_start_count(), start_count + 1);
        h.wait(20_000);
        h.settle();
        assert_eq!(h.server_start_count(), start_count + 1);
    });
}

#[test]
fn newer_question_about_places_takes_the_place_of_the_waiting_one() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(None);
        open_rust_file(h);
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        ask_server(
            h,
            "a.rs",
            QuestionKind::Locations(LocationKind::References, text_position(1, 0)),
        );
        h.servers_ready();
        h.settle();
        assert!(h.take_requests(DEFINITION).is_empty());
        assert_eq!(h.take_requests("textDocument/references").len(), 1);
        assert_eq!(received_replies(h).len(), 1);
    });
}

/// Пока сервер впервые читает проект, вопросы обо всём проекте ждут или получают отказ, а
/// дополнение работает.
#[test]
fn first_reading_of_the_project_holds_the_questions_about_it() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        send_progress(h, Progress::Begin, "чтение", Some(10));
        assert_eq!(labeled_work(h), Some((UiText::WorkIndexing, Some(10))));
        assert!(!server_view(h, Language::Rust).unwrap().project_indexed);
        for kind in [
            QuestionKind::Hover(text_position(0, 0)),
            QuestionKind::Target(text_position(0, 0)),
        ] {
            let reply_count = received_replies(h).len();
            ask_server(h, "a.rs", kind);
            assert_eq!(received_replies(h).len(), reply_count + 1);
            assert_eq!(refusal_reason(h), Some(NoAnswerReason::NotReady));
        }
        ask_server(h, "a.rs", QuestionKind::Complete(text_position(0, 0)));
        h.settle();
        assert_eq!(h.take_requests("textDocument/completion").len(), 1);
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        h.settle();
        assert!(h.take_requests(DEFINITION).is_empty());
        assert_eq!(
            labeled_work(h),
            Some((UiText::WorkIndexing, Some(10))),
            "чтение важнее"
        );

        send_progress(h, Progress::Begin, "ещё", Some(50));
        assert_eq!(
            labeled_work(h),
            Some((UiText::WorkIndexing, Some(10))),
            "доля первой работы"
        );
        send_progress(h, Progress::Report, "чтение", None);
        assert_eq!(labeled_work(h), Some((UiText::WorkIndexing, Some(10))));
        send_progress(h, Progress::End, "чтение", None);
        h.work();
        assert_eq!(
            h.take_requests(DEFINITION).len(),
            1,
            "первое чтение кончилось"
        );
        assert!(server_view(h, Language::Rust).unwrap().project_indexed);
        // Следующая индексация вопросов уже не задерживает, а значок вопроса к серверу показан
        // вместо её значка.
        assert!(is_querying(h));
        assert_eq!(labeled_work(h), Some((UiText::WorkDefining, None)));
        h.settle();
        assert_eq!(labeled_work(h), Some((UiText::WorkReferencing, Some(50))));
        send_progress(h, Progress::Report, "ещё", Some(70));
        assert_eq!(labeled_work(h), Some((UiText::WorkReferencing, Some(70))));
        send_progress(h, Progress::End, "ещё", None);
        assert_eq!(labeled_work(h), None);
        ask_server(h, "a.rs", QuestionKind::Hover(text_position(0, 0)));
        h.settle();
        assert_eq!(refusal_reason(h), None);
    });
}

/// Подсказки в коде спрашиваются о той ревизии текста, которую уже получил сервер, и ответ называет
/// её.
#[test]
fn question_about_the_lines_is_asked_about_the_text_the_server_has() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        // Набраны пробелы, потому что на них дополнение не спрашивает сервер и не отправляет ему
        // текст.
        h.key(" ");
        ask_server(h, "a.rs", QuestionKind::Inlays(0..2));
        h.key(" ");
        h.settle();
        assert_eq!(received_replies(h), []);
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        let revision = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        let replies = received_replies(h);
        let [Reply::Answered(ServerResponse::Fresh(answer))] = &replies[..] else {
            panic!("{replies:?}");
        };
        assert_eq!(answer.revision, revision);
        let requests = h.take_requests("textDocument/inlayHint");
        assert_eq!(
            requests[0]["range"]["end"],
            json!({"line": 2, "character": 0})
        );

        // Дополнение отправило текст серверу, поэтому конца паузы в наборе ждать не нужно.
        h.key(" ");
        ask_server(h, "a.rs", QuestionKind::Complete(text_position(0, 0)));
        ask_server(h, "a.rs", QuestionKind::Inlays(0..1));
        h.settle();
        assert_eq!(received_replies(h).len(), 2);
    });
    in_both_orders(FILES, |h| {
        h.set_initialize_result(Some(json!({"result": {"capabilities": {}}})));
        open_rust_file(h);
        ask_server(h, "a.rs", QuestionKind::Inlays(0..2));
        assert_eq!(refusal_reason(h), Some(NoAnswerReason::Unable));
        h.servers_die();
        h.settle();
        ask_server(h, "a.rs", QuestionKind::Inlays(0..2));
        assert_eq!(
            refusal_reason(h),
            Some(NoAnswerReason::NotReady),
            "ждать некого"
        );
    });
}

/// Иерархия типов относится ко всему проекту, поэтому ради неё текст серверу не отправляется.
#[test]
fn hierarchy_does_not_send_the_text() {
    in_both_orders(FILES, |h| {
        h.set_initialize_result(Some(initialize_result_with(
            json!({"typeHierarchyProvider": true}),
        )));
        open_rust_file(h);
        h.take_notices();
        h.key(" ");
        let range =
            json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}});
        let item = json!({"name": "А", "kind": 5, "uri": "file:///b.rs", "range": range, "selectionRange": range});
        let type_item: lsp_types::TypeHierarchyItem = serde_json::from_value(item.clone()).unwrap();
        let path = h.path("b.rs");
        for (request, method) in [
            (
                HierarchyRequest::Prepare(path, text_position(0, 3)),
                "textDocument/prepareTypeHierarchy",
            ),
            (
                HierarchyRequest::Supertypes(Box::new(type_item.clone())),
                "typeHierarchy/supertypes",
            ),
            (
                HierarchyRequest::Subtypes(Box::new(type_item.clone())),
                "typeHierarchy/subtypes",
            ),
        ] {
            h.answers(method, Ok(json!([item])));
            // Об иерархии открытого текста спрашивает и `Nav`, поэтому его запрос забран заранее.
            h.take_requests(method);
            ask_server(h, "a.rs", QuestionKind::TypeHierarchy(request));
            h.settle();
            assert_eq!(h.take_requests(method).len(), 1);
            let Some(Reply::Answered(ServerResponse::Fresh(answer))) =
                received_replies(h).last().cloned()
            else {
                panic!("{method}");
            };
            assert_eq!(
                *answer.answer,
                ServerAnswer::TypeHierarchy(vec![type_item.clone()])
            );
        }
        assert!(h.take_notices().is_empty());
        ask_server(
            h,
            "a.rs",
            QuestionKind::TypeHierarchy(HierarchyRequest::Outline(h.path("b.rs"))),
        );
        h.settle();
        let requests = h.take_requests("textDocument/documentSymbol");
        let uri = json!(pepe_lib::lsp::uri(&h.path("b.rs")));
        assert_eq!(requests.last().unwrap()["textDocument"]["uri"], uri);
        assert!(
            h.take_notices().is_empty(),
            "закрытый текст серверу не отправлен"
        );
    });
}

/// JavaScript и TypeScript обслуживает один процесс, а язык указан у каждого текста.
#[test]
fn languages_of_one_server_share_the_process() {
    in_both_orders(&[("a.js", "a\n"), ("b.ts", "b\n"), ("c.tsx", "c\n")], |h| {
        h.configure(|_| {});
        for name in ["a.js", "b.ts", "c.tsx"] {
            h.open(name, false);
        }
        assert_eq!(
            (h.server_start_count(), h.servers()),
            (1, vec![Language::Javascript])
        );
        let mut notices = h.take_notices();
        notices.sort();
        assert_eq!(notices, ["open a.js", "open b.ts", "open c.tsx"]);
        h.configure(|it| it.languages[Language::Javascript.module()] = false);
        assert_eq!(h.server_start_count(), 1, "TypeScript он ещё нужен");
        assert_eq!(h.take_notices(), ["close a.js"]);
    });
}

/// При смене команды в настройках прежний процесс остановлен, а тексты открыты новому. Сервер,
/// который упал и ждал, тоже запущен.
#[test]
fn other_command_replaces_the_server_and_raises_the_panicked() {
    let python = Language::Python.module();
    for is_stopped in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.py", false);
            h.problems("a.py", &[0]);
            h.settle();
            open_rust_file(h);
            if is_stopped {
                h.servers_die();
                h.settle();
                assert_eq!(h.servers(), []);
            }
            h.take_notices();
            let start_count = h.server_start_count();
            h.other_command("другой");
            h.settle();
            let server_commands = &h
                .see::<crate::config::view::ToolCommands>(&())
                .unwrap()
                .servers;
            assert_eq!(server_commands[python].command, "другой");
            assert_eq!(h.server_start_count(), start_count + 1, "Rust прежний");
            let servers = h.servers();
            let python_count = servers.iter().filter(|it| **it == Language::Python).count();
            assert_eq!(python_count, 1, "прежний остановлен: {servers:?}");
            assert!(h.take_notices().contains(&"open a.py".into()));
            assert!(h.see::<Problems>(&h.path("a.py")).is_none());
            assert!(server_view(h, Language::Python).unwrap().name.is_some());
        });
    }
}

/// Сервер, упавший вскоре после запуска, запускают снова вопрос о местах и смена проекта.
#[test]
fn panicked_server_is_raised_by_the_request_and_by_another_project() {
    let ask: fn(&mut Harness) = |h| ask_server(h, "a.rs", DEFINITION_QUESTION());
    let change_project: fn(&mut Harness) = |h| {
        let root = h.path("другой");
        std::fs::create_dir_all(&root).unwrap();
        h.exec.set_project(root);
    };
    for (restart, is_answered) in [(ask, true), (change_project, false)] {
        in_both_orders(FILES, |h| {
            open_rust_file(h);
            h.servers_die();
            h.settle();
            let (message, _) = h.notice().unwrap();
            assert_eq!(
                message,
                "языковой сервер остановился: Ctrl+B запустит его заново"
            );
            assert_eq!(rust_server_state(h), Some(ServerState::Waits));
            ask_server(h, "a.rs", QuestionKind::Hover(text_position(0, 0)));
            assert_eq!(
                (refusal_reason(h), h.server_start_count()),
                (Some(NoAnswerReason::NotReady), 1)
            );
            restart(h);
            h.settle();
            assert_eq!(
                (h.server_start_count(), h.servers().len()),
                (2, 1),
                "{is_answered}"
            );
            if is_answered {
                let last = received_replies(h).last().cloned();
                assert!(matches!(
                    last,
                    Some(Reply::Answered(ServerResponse::Fresh(_)))
                ));
            }
        });
    }
}

#[test]
fn other_project_puts_the_servers_out_and_starts_them_there() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        let root = h.path("другой");
        std::fs::create_dir_all(&root).unwrap();
        h.exec.set_project(root.clone());
        h.settle();
        assert_eq!((h.server_start_count(), h.servers().len()), (2, 1));
        assert_eq!(h.starts().last().unwrap().root, root);
    });
}

/// Сервер ответил на `initialize` отказом или не запустился: причина показана, сам он снова не
/// запускается, а ждавший вопрос получает отказ.
#[test]
fn server_that_did_not_start_tells_why_and_waits_for_the_request() {
    let refusal = json!({"error": {"message": "нет лицензии"}});
    for (initialize_result, expected_message) in [
        (
            Some(refusal),
            "языковой сервер ответил отказом: Ctrl+B запустит его заново",
        ),
        (None, "не удалось запустить \"x\""),
    ] {
        in_both_orders(FILES, |h| {
            h.set_initialize_result(None);
            open_rust_file(h);
            ask_server(h, "a.rs", DEFINITION_QUESTION());
            match initialize_result.clone() {
                Some(refusal_result) => {
                    h.signal(|| ServerEvent::from_initialize(&mut refusal_result.clone()))
                }
                None => h.signal(|| ServerEvent::NotStarted(Phrase::NotStarted("x".into()).into())),
            }
            h.receive_all();
            h.fail_server_start(Language::Rust);
            assert_eq!(h.notice().unwrap().0, expected_message);
            assert_eq!(refusal_reason(h), Some(NoAnswerReason::Died));
            h.key("x");
            h.open("b.rs", false);
            assert_eq!((h.server_start_count(), h.servers().len()), (1, 0));
        });
    }
}

#[test]
fn server_that_lived_long_comes_back_by_itself_and_tells_so() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        h.wait(60_000);
        h.servers_die();
        h.settle();
        assert_eq!(
            h.notice().unwrap().0,
            "языковой сервер остановился и запущен заново"
        );
        assert_eq!(
            (h.server_start_count(), rust_server_state(h)),
            (2, Some(ServerState::Running))
        );
    });
}

/// Команда сервера не найдена: причина показана, а снова её ищут только по вопросу о местах.
#[test]
fn command_not_found_waits_for_the_request() {
    in_both_orders(FILES, |h| {
        h.no_server(Some("нет сети"));
        open_rust_file(h);
        assert_eq!(h.notice().unwrap().0, "языковой сервер не готов");
        assert_eq!(
            (h.server_start_count(), rust_server_state(h)),
            (0, Some(ServerState::Waits))
        );
        h.open("b.rs", false);
        assert_eq!(h.server_lookups().len(), 1, "открытие файла не ищет снова");
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        h.settle();
        assert_eq!(refusal_reason(h), Some(NoAnswerReason::NotReady));
        h.no_server(None);
        ask_server(h, "a.rs", DEFINITION_QUESTION());
        h.settle();
        assert_eq!(h.server_lookups().len(), 3);
        assert_eq!((refusal_reason(h), h.server_start_count()), (None, 1));
    });
}

/// Настройки сервера, при которых чужой код не собирается, действуют только у запроса на слияние.
#[test]
fn foreign_code_is_served_without_building_it() {
    for is_review in [false, true] {
        in_both_orders(FILES, |h| {
            if is_review {
                h.exec.send(ServersMsg::Review(true));
            }
            open_rust_file(h);
            let options = h.starts()[0].options.clone();
            assert_eq!(options.is_some(), is_review);
            let macros = options.map(|it| it["procMacro"]["enable"].clone());
            assert_eq!(macros, is_review.then_some(json!(false)));
        });
    }
}

/// "Сохранить как" - тоже запись: сервер, который проверяет код при записи, узнаёт о ней после того,
/// как открыл текст под новым путём.
#[test]
fn text_saved_as_another_file_is_reported_to_the_server() {
    in_both_orders(FILES, |h| {
        let capabilities =
            json!({"textDocumentSync": {"openClose": true, "change": 2, "save": true}});
        h.set_initialize_result(Some(initialize_result_with(capabilities)));
        open_rust_file(h);
        h.key("Ctrl+N");
        h.type_in("fn новая() {}");
        h.take_notices();
        h.answer_save_dialog(Ok(Some(h.path("new.rs"))));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.take_notices(), ["open new.rs", "save new.rs"]);
        h.type_in(" ");
        h.answer_save_dialog(Ok(Some(h.path("new.rs"))));
        h.key("Ctrl+Shift+S");
        h.settle();
        assert_eq!(
            h.take_notices(),
            ["change new.rs", "save new.rs"],
            "на то же место"
        );
    });
}

/// Серверу не отправляют слишком большой текст и файл, который не текст.
#[test]
fn server_is_not_shown_large_and_binary_files() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        h.take_notices();
        let large_text = "я".repeat(Language::Rust.served_limit() / 2 + 1);
        h.key("Ctrl+A");
        h.change_on_disk("a.rs", &large_text);
        h.settle();
        assert_eq!(h.take_notices(), ["close a.rs"], "вырос за порог");
        h.key("Ctrl+B");
        h.settle();
        let megabytes = Language::Rust.served_limit() >> 20;
        let reason = Phrase::FileTooLargeForServer(megabytes);
        let refusal = Wording::from(UiText::ServerNotAsked)
            .because(reason)
            .to_string();
        assert_eq!(h.notice().map(|(text, _)| text), Some(refusal.as_str()));
        std::fs::write(h.path("c.rs"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("c.rs", false);
        assert!(h.take_notices().is_empty());
        ask_server(h, "c.rs", QuestionKind::Hover(text_position(0, 0)));
        assert_eq!(refusal_reason(h), Some(NoAnswerReason::NoServer));
    });
}

/// Правка отправляется диапазоном, который сверяет поддельный сервер, а если сервер диапазонов не
/// принимает - целым текстом.
#[test]
fn edit_goes_as_a_range_where_the_server_takes_them() {
    in_both_orders(&[("a.rs", "😀 раз\nдва\n")], |h| {
        open_rust_file(h);
        h.key("Right");
        for key in [" ", "Enter", " ", "Backspace", "Down", " "] {
            h.key(key);
        }
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(h.changes_by_range(), [true]);
        h.change_on_disk("a.rs", "другой\n");
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
    });
    in_both_orders(FILES, |h| {
        h.set_initialize_result(Some(
            json!({"result": {"capabilities": {"textDocumentSync": 1}}}),
        ));
        open_rust_file(h);
        h.key("x");
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert_eq!(h.changes_by_range(), [false]);
    });
}

/// Вопрос о месте отправляет текст серверу сразу, а цвета и структуру файла спрашивают только после
/// паузы в наборе.
#[test]
fn text_sent_by_the_question_is_coloured_after_the_pause() {
    in_both_orders(FILES, |h| {
        let legend = json!({"tokenTypes": ["function"], "tokenModifiers": []});
        let capabilities = json!({"semanticTokensProvider": {"full": true, "legend": legend}});
        h.set_initialize_result(Some(initialize_result_with(capabilities)));
        let tokens_method = "textDocument/semanticTokens/full";
        h.answers(
            tokens_method,
            Ok(json!({"data": [0, 0, 5, 0, 0, 1, 0, 4, 0, 0]})),
        );
        open_rust_file(h);
        let token_spans = |h: &Harness| {
            let decorations = h.see::<Decorations>(&(ComponentId::Servers, h.path("a.rs")))?;
            let tokens = decorations.tokens.clone()?;

            Some(
                tokens
                    .iter()
                    .map(|it| (it.line, it.start, it.length))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(token_spans(h), Some(vec![(0, 0, 5), (1, 0, 4)]));
        assert_eq!(h.take_requests(tokens_method).len(), 1);
        h.take_notices();
        h.key("Enter");
        assert_eq!(
            token_spans(h),
            Some(vec![(1, 0, 5), (2, 0, 4)]),
            "едут за правкой"
        );
        ask_server(h, "a.rs", QuestionKind::Complete(text_position(0, 0)));
        h.settle();
        assert_eq!(h.take_notices(), [CHANGE]);
        assert!(h.take_requests(tokens_method).is_empty());
        h.key("x");
        h.work();
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(h.take_requests(tokens_method).len(), 1);
        // Ответ о прежнем тексте сдвинут к местам нынешнего.
        h.key("Enter");
        h.settle();
        assert_eq!(token_spans(h), Some(vec![(0, 0, 5)]));
        h.close("a.rs");
        h.exec.send(TextsMsg::CloseDiscarding {
            paths: vec![h.path("a.rs")],
        });
        assert_eq!(token_spans(h), None);
        h.settle();
    });
}

/// Замечания о закрытом файле тоже хранятся, пока сервер их не снимет.
#[test]
fn problems_of_a_closed_file_are_retained_until_the_server_takes_them_back() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        let path = h.path("b.rs");
        let problem = |line| Problem {
            start: text_position(line, 0),
            end: text_position(line, 2),
            is_error: false,
            message: "лишнее".into(),
            diagnostic: super::harness::sent_diagnostic("лишнее"),
        };
        let send_problems = |h: &mut Harness, problems: Vec<Problem>| {
            h.signal(|| ServerEvent::Problems {
                path: path.clone(),
                revision: None,
                problems: problems.clone(),
            });
            h.receive_all();
        };
        send_problems(h, vec![problem(0)]);
        assert_eq!(h.problem_messages("b.rs"), [(0, "лишнее".into())]);
        h.open("b.rs", false);
        h.key("Enter");
        assert_eq!(
            h.problem_messages("b.rs"),
            [(1, "лишнее".into())],
            "едет за правкой"
        );
        send_problems(h, Vec::new());
        assert!(h.see::<Problems>(&path).is_none());
        send_problems(h, vec![problem(0)]);
        h.exec.send(TextsMsg::CloseDiscarding {
            paths: vec![path.clone()],
        });
        assert!(h.see::<Problems>(&path).is_none(), "закрыт");
        h.settle();
    });
}

/// Структуру открытого файла спрашивают сразу, но только у сервера, который умеет её отдавать.
#[test]
fn outline_is_asked_only_where_the_server_gives_it() {
    in_both_orders(FILES, |h| {
        open_rust_file(h);
        assert!(h.outline("a.rs").is_some());
        assert!(server_view(h, Language::Rust).unwrap().symbols);
        h.set_initialize_result(Some(json!({"result": {"capabilities": {}}})));
        h.open("a.py", false);
        h.take_requests("textDocument/documentSymbol");
        assert_eq!(h.outline("a.py"), None);
        assert!(!server_view(h, Language::Python).unwrap().symbols);
    });
}

/// Язык выключили, пока искали команду сервера: найденный сервер не запускается.
#[test]
fn language_turned_off_while_the_server_is_looked_for() {
    in_both_orders(FILES, |h| {
        h.ask_open("a.rs", false);
        while rust_server_state(h) != Some(ServerState::Preparing) {
            let finished_works = h.run_works();
            h.finish(finished_works);
            h.exec.receive_background();
        }
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.settle();
        assert_eq!(h.server_start_count(), 0);
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.settle();
        assert_eq!(
            (h.server_start_count(), rust_server_state(h)),
            (1, Some(ServerState::Running))
        );
    });
}
