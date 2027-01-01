//! Наведение: когда подсказка спрашивается у сервера, как показывается сохранённый ответ, когда
//! вопрос отменяется и когда ответ устаревает.

use pepe_lib::hints::hover::HOVER_RETRY_DELAYS;
use serde_json::{Value, json};

use super::harness::{Harness, in_both_orders};
use crate::{
    disk::msg::Overwrite,
    exec::{
        ComponentCall, ComponentId,
        input::{Button, HitSpot, Input},
        view::Point,
        work::WorkQueue,
    },
    layout::view::WINDOW_BACKGROUND,
    servers::view::{TEXT_READ_TIME, TYPING_DELAY},
    texts::{msg::TextsMsg, view::Text},
};

const FILES: &[(&str, &str)] = &[
    ("a.rs", "alpha beta\ngamma\n"),
    ("b.rs", "b\n"),
    ("c.txt", "c"),
];

/// Получает подсказку о первом слове, уводит указатель на пустое место и возвращает её текст.
fn take_hint(h: &mut Harness) -> String {
    h.open("a.rs", false);
    h.point("a.rs", 0, 0);
    assert_eq!(h.hint(), None, "первый ответ ждёт сервер");
    h.settle();
    let hint = h.hint().unwrap();
    h.point("a.rs", 5, 0);
    assert_eq!(h.hint(), None);

    hint
}

#[test]
fn second_hover_is_answered_at_once_and_then_by_the_fresh_one() {
    in_both_orders(FILES, |h| {
        let saved_hint = take_hint(h);
        h.set_reply_mark("!");
        h.point("a.rs", 0, 1);
        assert_eq!(
            h.hint(),
            Some(saved_hint.clone()),
            "сохранённый - тем же тактом"
        );
        h.settle();
        assert_eq!(
            h.hint(),
            Some(saved_hint.replace("alpha", "alpha!")),
            "затем свежий"
        );
    });
}

/// Новый вопрос вытесняет прежний сам, `Hints` его не отменяет. Ответ на первый вопрос может прийти
/// и раньше, и позже второго.
#[test]
fn another_word_cancels_the_question_about_the_former() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.work();
        h.point("a.rs", 0, 6);
        h.work();
        assert_eq!(
            h.cancelled_requests(),
            1,
            "серверу сказано, что ответ не нужен"
        );
        h.settle();
        assert!(h.hint().unwrap().starts_with("beta"));
        // Пока вопрос отправляется, указатель уже на другом слове.
        h.point("a.rs", 1, 0);
        let finished_works = h.run_works();
        h.point("a.rs", 0, 0);
        h.finish(finished_works);
        assert_eq!(h.cancelled_requests(), 2);
        h.settle();
        assert!(h.hint().unwrap().starts_with("alpha"));
        // Из двух не начатых вопросов до сервера доходит только последний.
        let request_count = h.hover_requests();
        h.point("a.rs", 1, 0);
        h.point("a.rs", 0, 6);
        h.settle();
        assert_eq!(h.hover_requests(), request_count + 1);
    });
}

#[test]
fn pointer_moved_to_the_frame_takes_the_hint_and_the_question_off() {
    in_both_orders(FILES, |h| {
        let title_point = Point { x: 400.0, y: 5.0 };
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.settle();
        assert!(h.hint().is_some());
        h.exec.move_pointer(title_point);
        assert_eq!(h.hint(), None);
        h.point("a.rs", 0, 6);
        h.work();
        h.exec.counts = Default::default();
        h.exec.move_pointer(title_point);
        assert_eq!(h.cancelled_requests(), 1);
        h.settle();
        assert_eq!(h.hint(), None);
        let leave_input = (h.text_area("a.rs"), Input::Leave(HitSpot::Text));
        assert!(h.exec.counts.inputs.contains(&leave_input));
        assert!(
            h.exec
                .counts
                .inputs
                .contains(&(WINDOW_BACKGROUND, Input::Enter(HitSpot::Unnamed)))
        );
    });
}

/// Запаниковавший компонент не получает ответа на прежний вопрос - ни на тот, что уже у сервера, ни
/// на ещё не отправленный.
#[test]
fn answer_to_the_panicked_is_not_delivered() {
    for is_sent in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.rs", false);
            h.point("a.rs", 0, 0);
            if is_sent {
                h.work();
            }
            h.panic_at(ComponentId::Hints, ComponentCall::OnEvent, 0);
            h.key("Down");
            h.assert_panicked();
            h.exec.counts = Default::default();
            h.settle();
            assert_eq!(h.hint(), None);
            assert!(!h.exec.counts.deliveries.contains_key(&ComponentId::Hints));
            assert_eq!(h.hover_requests(), usize::from(is_sent));
        });
    }
}

#[test]
fn change_on_disk_outdates_the_answer_and_own_save_does_not() {
    in_both_orders(FILES, |h| {
        take_hint(h);
        h.change_on_disk("c.txt", "cccc");
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None, "чужая перемена: старого ответа нет");
        h.settle();
        assert!(h.hint().is_some());

        // После правки сохранённый ответ не подходит, а запись файла его не портит.
        h.click(&h.text_area("a.rs"), 1, 5);
        h.key("x");
        h.point("a.rs", 0, 0);
        h.settle();
        let hint = h.hint().unwrap();
        h.point("a.rs", 5, 0);
        h.key("Ctrl+S");
        h.watched(&["a.rs"]);
        h.settle();
        assert!(!h.is_dirty("a.rs"));
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), Some(hint), "своя запись ответ не портит");
    });
}

#[test]
fn file_changed_on_disk_is_reloaded_and_its_old_answer_is_cleared() {
    in_both_orders(FILES, |h| {
        take_hint(h);
        let disk_stamp = |h: &Harness| h.see::<Text>(&h.path("a.rs")).unwrap().disk;
        let initial_stamp = disk_stamp(h);
        h.change_on_disk("a.rs", "alpha and more\n");
        assert_eq!(h.text("a.rs"), "alpha and more\n");
        assert_ne!(disk_stamp(h), initial_stamp);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None);
        h.settle();
        assert!(h.hint().is_some());
    });
}

#[test]
fn reopened_file_shows_the_saved_answers_at_once() {
    in_both_orders(FILES, |h| {
        let hint = take_hint(h);
        let outline = h.outline("a.rs").unwrap().1;
        h.close("a.rs");
        h.settle();
        assert!(h.outline("a.rs").is_none());
        h.set_reply_mark("?");
        // Файл прочитан, а сервер ещё не отвечал.
        h.ask_open("a.rs", false);
        let finished_works = h.run_works();
        h.finish(finished_works);
        let saved_outline = h.outline("a.rs").map(|it| it.1);
        assert_eq!(saved_outline, Some(outline), "о файле");
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), Some(hint), "о проекте");
        h.settle();
        assert!(h.outline("a.rs").unwrap().1.ends_with('?'));
    });
}

#[test]
fn file_changed_while_closed_has_no_saved_answer() {
    in_both_orders(FILES, |h| {
        take_hint(h);
        h.close("a.rs");
        h.settle();
        h.change_on_disk("a.rs", "alpha and more\n");
        h.ask_open("a.rs", false);
        let finished_works = h.run_works();
        h.finish(finished_works);
        assert_eq!(h.outline("a.rs"), None);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None);
    });
}

/// Замечания к прежнему тексту сдвигаются вслед за своими строками.
#[test]
fn late_problems_are_moved_by_the_journal() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.problems("a.rs", &[1]);
        h.key("Enter");
        h.settle();
        assert_eq!(h.problem_messages("a.rs"), [(2, "замечание 1".into())]);
    });
}

/// Ответ пришёл между изменением файла на диске и его перечитыванием, когда у сервера ещё прежний
/// текст.
#[test]
fn answer_from_before_the_reload_is_not_shown_after_it() {
    in_both_orders(FILES, |h| {
        take_hint(h);
        h.rewrite("a.rs", "alpha and more\n");
        h.watched(&["a.rs"]);
        assert!(h.exec.receive_background());
        // Файл ещё проверяется на диске, а сервер отвечает о прежнем тексте.
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None, "перемена сделала ответ старым");
        h.settle();
        h.point("a.rs", 5, 0);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None, "ответ о прежнем тексте");
    });
}

#[test]
fn pointer_on_a_closed_text_asks_nothing() {
    in_both_orders(FILES, |h| {
        take_hint(h);
        h.point("a.rs", 0, 0);
        let point = h.at(&h.text_area("a.rs"), 0, 0);
        h.close("a.rs");
        h.settle();
        assert_eq!(h.hint(), None);
        h.click_at(point, Button::Left);
        assert_eq!(h.hint(), None);
    });
}

/// Закрытие текста стирает ответы о его прежнем содержимом. Файл закрывают после паузы набора, до
/// её конца и до перечитывания.
#[test]
fn answer_given_before_the_reload_is_not_shown_for_the_file_opened_again() {
    let reload_steps: [fn(&mut Harness); 3] = [
        |h| {
            h.settle();
            h.advance_and_wake(TYPING_DELAY);
            h.settle();
        },
        Harness::settle,
        |h| {
            while h.work_on_replies() > 0 {}
        },
    ];
    for (case, reload) in reload_steps.into_iter().enumerate() {
        in_both_orders(FILES, |h| {
            take_hint(h);
            h.rewrite("a.rs", "alpha and more\n");
            h.watched(&["a.rs"]);
            assert!(h.exec.receive_background());
            h.point("a.rs", 0, 0);
            // Сервер отвечает раньше, чем кончается проверка файла на диске.
            let mut disk_checks = Vec::new();
            loop {
                let (reads, requests): (Vec<_>, Vec<_>) = h
                    .exec
                    .take_works()
                    .into_iter()
                    .partition(|work| work.queue() == WorkQueue::Reads);
                disk_checks.extend(reads);
                if requests.is_empty() {
                    break;
                }
                let finished_works = requests
                    .into_iter()
                    .map(|work| work.run(&*h.system))
                    .collect();
                h.finish(finished_works);
            }
            h.deliver_replies();
            assert!(h.hint().unwrap().starts_with("alpha"));
            let check_results: Vec<_> = disk_checks
                .into_iter()
                .map(|work| work.run(&*h.system))
                .collect();
            if case < 2 {
                h.finish(check_results);
                reload(h);
                assert_eq!(h.text("a.rs"), "alpha and more\n");
                h.close("a.rs");
            } else {
                h.close("a.rs");
                h.finish(check_results);
            }
            h.settle();
            h.open("a.rs", false);
            h.point("a.rs", 0, 0);
            assert_eq!(h.hint(), None, "ответ о прежнем тексте, случай {case}");
        });
    }
}

#[test]
fn edit_closed_inside_the_pause_outdates_the_answers() {
    in_both_orders(FILES, |h| {
        take_hint(h);
        h.key("x");
        let paths = vec![h.path("a.rs")];
        h.exec.send(TextsMsg::CloseDiscarding { paths });
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None);
    });
}

#[test]
fn answers_outlive_our_writes_and_a_foreign_change_takes_only_its_own() {
    in_both_orders(FILES, |h| {
        h.open("b.rs", false);
        h.key("x");
        h.settle();
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        let saved_hint = take_hint(h);
        let reopen = |h: &mut Harness| {
            h.close("a.rs");
            h.settle();
            h.ask_open("a.rs", false);
            let finished_works = h.run_works();
            h.finish(finished_works);
            h.point("a.rs", 0, 0);
            let has_outline = h.outline("a.rs").is_some();
            let hint = h.hint();
            h.point("a.rs", 5, 0);

            (has_outline, hint)
        };
        assert_eq!(reopen(h), (true, Some(saved_hint.clone())));
        h.settle();
        let paths = vec![h.path("b.rs")];
        h.exec.send(TextsMsg::Save {
            paths,
            overwrite: Overwrite::default(),
        });
        h.settle();
        assert!(h.on_disk("b.rs").starts_with('x'));
        h.watched(&["b.rs"]);
        h.settle();
        assert_eq!(reopen(h), (true, Some(saved_hint)), "записан другой файл");
        h.settle();
        h.change_on_disk("c.txt", "cccc");
        assert_eq!(reopen(h), (true, None), "о файле - есть, о проекте - нет");
    });
}

const LEAD: &str = "<?php\nclass Lead\n{\n    /**\n     * Название колонки.\n     *\n     * @var string Id ответственного\n     */\n    public const ID = 'id';\n}\n";

/// Сервер PHP отвечает о слове разметкой `hover`, а определение - строка константы в `lead.php`.
/// Возвращает подсказку о `ID` в `a.php`.
fn php_hint(h: &mut Harness, hover: &str, is_lead_open: bool) -> String {
    let module = crate::config::view::Language::Php.module();
    h.configure(|settings| {
        settings.servers[module].command = "intelephense --stdio".into();
        settings.languages[module] = true;
        settings.inlays = false;
    });
    h.answers(
        "textDocument/hover",
        Ok(json!({"contents": {"kind": "markdown", "value": hover}})),
    );
    let definition = super::nav::protocol_location(h, "lead.php", 8, 17);
    h.answers("textDocument/definition", Ok(json!([definition])));
    if is_lead_open {
        h.open("lead.php", false);
    }
    h.open("a.php", false);
    h.settle();
    h.point("a.php", 1, 11);
    h.settle();

    h.hint().expect("подсказка")
}

const DECLARATION: &str = "```php\n<?php\nclass Lead { public const ID = 'id'; }\n```";

#[test]
fn declaration_docblock_completes_the_hint_without_a_description() {
    let files: &[(&str, &str)] = &[("a.php", "<?php\necho Lead::ID;\n"), ("lead.php", LEAD)];
    for is_lead_open in [false, true] {
        in_both_orders(files, |h| {
            let hint = php_hint(h, DECLARATION, is_lead_open);
            assert!(hint.starts_with(DECLARATION), "{hint}");
            assert!(hint.contains("Название колонки."), "{hint}");
            assert!(
                hint.contains("`string` \u{2013} Id ответственного"),
                "{hint}"
            );
        });
    }
}

/// Сервер больше не знает, где объявление: описание прежнего к подсказке не относится.
#[test]
fn description_of_a_former_declaration_is_taken_away() {
    let files: &[(&str, &str)] = &[("a.php", "<?php\necho Lead::ID;\n"), ("lead.php", LEAD)];
    in_both_orders(files, |h| {
        let hint = php_hint(h, DECLARATION, false);
        assert!(hint.contains("Название колонки."), "{hint}");
        h.answers("textDocument/definition", Ok(json!([])));
        h.point("a.php", 0, 1);
        h.settle();
        h.point("a.php", 1, 11);
        h.settle();
        assert_eq!(h.hint().as_deref(), Some(DECLARATION));
    });
}

#[test]
fn description_from_the_server_is_not_completed() {
    let files: &[(&str, &str)] = &[("a.php", "<?php\necho Lead::ID;\n"), ("lead.php", LEAD)];
    in_both_orders(files, |h| {
        let hover = format!("{DECLARATION}\n\nОписание сервера.");
        assert_eq!(php_hint(h, &hover, false), hover);
        assert!(h.take_requests("textDocument/definition").is_empty());
    });
}

/// Сервер отвечает о слове пустотой `empty_count` раз, а потом разметкой `alpha`.
fn answer_after_empty(h: &Harness, empty_count: usize) {
    let left = std::sync::atomic::AtomicUsize::new(empty_count);
    h.answers_with("textDocument/hover", move |_| {
        let order = std::sync::atomic::Ordering::Relaxed;
        let is_empty = left
            .try_update(order, order, |left| left.checked_sub(1))
            .is_ok();

        match is_empty {
            true => Value::Null,
            false => json!({"contents": {"kind": "markdown", "value": "alpha"}}),
        }
    });
}

/// Ставит указатель на первое слово сразу после правки и получает первый ответ.
fn point_after_edit(h: &mut Harness) {
    h.open("a.rs", false);
    h.advance_and_wake(TEXT_READ_TIME);
    h.key("x");
    h.point("a.rs", 0, 0);
    h.settle();
}

/// Сервер отвечает пустотой только на первый вопрос о слове.
pub(super) fn answer_empty_once(h: &mut Harness) {
    answer_after_empty(h, 1);
}

/// Получает пустой ответ о слове сразу после правки и ждёт срока, в который вопрос повторяется.
pub(super) fn wait_for_the_repeated_question(h: &mut Harness) {
    point_after_edit(h);
    h.advance_and_wake(HOVER_RETRY_DELAYS[0]);
    h.settle();
}

/// Сервер, который ещё читает правку, отвечает пустотой: вопрос повторяется, и подсказка
/// появляется сама, а после ответа больше ничего не спрашивается.
#[test]
fn empty_answer_after_an_edit_is_asked_again() {
    for empty_count in 0..=HOVER_RETRY_DELAYS.len() {
        in_both_orders(FILES, |h| {
            answer_after_empty(h, empty_count);
            point_after_edit(h);
            for (retries, delay) in HOVER_RETRY_DELAYS.iter().take(empty_count).enumerate() {
                assert_eq!((h.hint(), h.hover_requests()), (None, retries + 1));
                h.advance_and_wake(*delay);
                h.settle();
            }
            assert_eq!(h.hint().as_deref(), Some("alpha"));
            h.advance_and_wake(TEXT_READ_TIME);
            h.settle();
            assert_eq!(h.hover_requests(), empty_count + 1);
        });
    }
}

/// Показывать о слове нечего: повторов не больше предела, и окно снова ничего не ждёт.
#[test]
fn empty_answer_is_asked_again_only_a_few_times() {
    in_both_orders(FILES, |h| {
        answer_after_empty(h, usize::MAX);
        point_after_edit(h);
        for _ in 0..10 {
            h.advance_and_wake(HOVER_RETRY_DELAYS[1]);
            h.settle();
        }
        assert_eq!(h.hint(), None);
        assert_eq!(h.hover_requests(), 1 + HOVER_RETRY_DELAYS.len());
        // Без фокуса курсор не мигает, копия и сеанс записаны: будить окно незачем.
        h.focus_window(false);
        h.wait(60_000);
        h.settle();
        assert_eq!(h.hover_requests(), 1 + HOVER_RETRY_DELAYS.len());
        assert_eq!(h.exec.next_deadline(), None);
    });
}

/// Сервер прочёл текст давно, и пустой ответ окончательный.
#[test]
fn empty_answer_about_a_known_text_is_final() {
    in_both_orders(FILES, |h| {
        answer_after_empty(h, 1);
        h.open("a.rs", false);
        h.advance_and_wake(TEXT_READ_TIME);
        h.point("a.rs", 0, 0);
        h.settle();
        h.advance_and_wake(HOVER_RETRY_DELAYS[0]);
        h.settle();
        assert_eq!((h.hint(), h.hover_requests()), (None, 1));
    });
}

/// Указатель ушёл со слова до повтора: повторять нечего.
#[test]
fn retry_is_dropped_with_the_word() {
    in_both_orders(FILES, |h| {
        answer_after_empty(h, 1);
        point_after_edit(h);
        h.point("a.rs", 5, 0);
        h.settle();
        assert_eq!((h.hint(), h.hover_requests()), (None, 1));
        // На новом слове повторы считаются заново.
        answer_after_empty(h, HOVER_RETRY_DELAYS.len());
        h.point("a.rs", 0, 0);
        h.settle();
        for delay in HOVER_RETRY_DELAYS {
            h.advance_and_wake(delay);
            h.settle();
        }
        assert_eq!(h.hint().as_deref(), Some("alpha"));
    });
}
