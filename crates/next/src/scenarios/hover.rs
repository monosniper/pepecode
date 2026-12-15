//! Наведение: полоса сервера, кэш по фактам, отмена и устаревание.

use super::harness::{Harness, both};
use crate::{
    disk::view::{Changes, Stamp},
    exec::{input::Button, view::Project},
    hints::view::Hover,
    panes::msg::PanesMsg,
    servers::view::Outline,
};

const FILES: &[(&str, &str)] = &[
    ("a.rs", "alpha beta\ngamma\n"),
    ("b.rs", "b\n"),
    ("c.txt", "c"),
];

/// Подсказка о слове получена, указатель ушёл на пустое место.
fn learnt(h: &mut Harness) -> String {
    h.open("a.rs", false);
    h.point("a.rs", 0, 0);
    assert_eq!(h.hint(), None, "первый ответ ждёт сервер");
    h.work();
    let hint = h.hint().unwrap();
    h.point("a.rs", 5, 0);
    assert_eq!(h.hint(), None);

    hint
}

#[test]
fn second_hover_is_answered_at_once_and_then_by_the_fresh_one() {
    both(FILES, |h| {
        let first = learnt(h);
        h.mark("!");
        h.point("a.rs", 0, 1);
        assert_eq!(h.hint(), Some(first.clone()), "сохранённый - тем же тактом");
        h.work();
        assert_eq!(
            h.hint(),
            Some(first.replace("alpha", "alpha!")),
            "затем свежий"
        );
    });
}

#[test]
fn another_word_cancels_the_question_about_the_former() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        let flying = h.start();
        h.point("a.rs", 0, 6);
        h.finish(flying);
        assert_eq!(h.hint(), None, "ответ о прежнем слове отброшен");
        h.work();
        assert!(h.hint().unwrap().starts_with("beta"));
        // Два вопроса, не начатые: до сервера дошёл только последний.
        let asked = h.asked();
        h.point("a.rs", 1, 0);
        h.point("a.rs", 0, 0);
        h.work();
        assert_eq!(h.asked(), asked + 1);
    });
}

#[test]
fn change_on_disk_outdates_the_answer_and_own_save_does_not() {
    both(FILES, |h| {
        learnt(h);
        h.change_on_disk("c.txt", "cccc");
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None, "чужая перемена: старого ответа нет");
        h.work();
        assert!(h.hint().is_some());

        // Правка меняет ключ, запись - нет.
        h.click(&h.text_area("a.rs"), 1, 5);
        h.key("x");
        h.point("a.rs", 0, 0);
        h.work();
        let known = h.hint().unwrap();
        h.point("a.rs", 5, 0);
        h.key("Ctrl+S");
        h.watched(&["a.rs"]);
        h.work();
        assert!(!h.dirty("a.rs"));
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), Some(known), "своя запись ответ не портит");
    });
}

#[test]
fn file_changed_on_disk_is_reloaded_and_its_old_answer_is_gone() {
    both(FILES, |h| {
        learnt(h);
        let stamp = *h.see::<Stamp>(&h.path("a.rs")).unwrap();
        h.change_on_disk("a.rs", "alpha and more\n");
        assert_eq!(h.text("a.rs"), "alpha and more\n");
        assert_ne!(*h.see::<Stamp>(&h.path("a.rs")).unwrap(), stamp);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None);
        h.work();
        assert!(h.hint().is_some());
    });
}

#[test]
fn reopened_file_shows_the_saved_answers_at_once() {
    both(FILES, |h| {
        let hint = learnt(h);
        let outline = h.see::<Outline>(&h.path("a.rs")).unwrap().clone();
        h.exec.send(PanesMsg::Close(h.path("a.rs")));
        h.work();
        assert!(h.see::<Outline>(&h.path("a.rs")).is_none());
        h.mark("?");
        // Чтение файла исполнено, сервер ещё не отвечал.
        h.exec.send(PanesMsg::Open {
            path: h.path("a.rs"),
            right: false,
        });
        let read = h.start();
        h.finish(read);
        assert_eq!(h.see::<Outline>(&h.path("a.rs")), Some(&outline), "о файле");
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), Some(hint), "о проекте");
        h.work();
        assert!(
            h.see::<Outline>(&h.path("a.rs"))
                .unwrap()
                .as_ref()
                .unwrap()
                .ends_with('?')
        );
    });
}

#[test]
fn file_changed_while_closed_has_no_saved_answer() {
    both(FILES, |h| {
        learnt(h);
        h.exec.send(PanesMsg::Close(h.path("a.rs")));
        h.work();
        h.change_on_disk("a.rs", "alpha and more\n");
        h.exec.send(PanesMsg::Open {
            path: h.path("a.rs"),
            right: false,
        });
        let read = h.start();
        h.finish(read);
        assert_eq!(h.see::<Outline>(&h.path("a.rs")), None);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None);
    });
}

#[test]
fn late_answer_is_moved_by_the_journal() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.point("a.rs", 1, 0);
        let flying = h.start();
        h.key("Enter");
        h.finish(flying);
        assert_eq!(h.see::<Hover>(&()).unwrap().at, (2, 0));
    });
}

/// Ответ между переменой на диске и перечитыванием текста ложится под новый счётчик перемен,
/// а сервер ещё держит прежний текст.
#[test]
fn answer_from_before_the_reload_is_not_shown_after_it() {
    both(FILES, |h| {
        learnt(h);
        let root = h.see::<Project>(&()).unwrap().clone();
        let before = *h.see::<Changes>(&root).unwrap();
        h.rewrite("a.rs", "alpha and more\n");
        h.watched(&["a.rs"]);
        assert!(h.exec.arrive());
        assert_ne!(*h.see::<Changes>(&root).unwrap(), before);
        // Сверка с диском идёт, сервер отвечает о прежнем тексте.
        h.point("a.rs", 0, 0);
        let works = h.start();
        h.finish(works);
        h.work();
        h.point("a.rs", 5, 0);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None, "ответ о прежнем тексте");
    });
}

#[test]
fn pointer_on_a_closed_text_asks_nothing() {
    both(FILES, |h| {
        learnt(h);
        h.point("a.rs", 0, 0);
        let at = h.at(&h.text_area("a.rs"), 0, 0);
        h.exec.send(PanesMsg::Close(h.path("a.rs")));
        h.work();
        assert_eq!(h.hint(), None);
        h.press(at, Button::Left);
        assert_eq!(h.hint(), None);
    });
}

/// В main закрытие перечитанного текста чистит ответы (`lsp/cached.rs:99-101`).
#[test]
#[ignore = "вопрос к устройству: сервер видит файл позже, чем сменился факт-вход"]
fn answer_given_before_the_reload_is_not_shown_for_the_file_opened_again() {
    both(FILES, |h| {
        learnt(h);
        h.rewrite("a.rs", "alpha and more\n");
        h.watched(&["a.rs"]);
        assert!(h.exec.arrive());
        h.point("a.rs", 0, 0);
        h.work();
        h.exec.send(PanesMsg::Close(h.path("a.rs")));
        h.work();
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        assert_eq!(h.hint(), None, "ответ о прежнем тексте");
    });
}
