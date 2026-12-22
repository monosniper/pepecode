//! Набор, публикация, чтение соседом.

use super::{
    harness::{Harness, in_both_orders},
    probes::ObserverLog,
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    disk::view::PendingWrite,
    exec::{ComponentId, ViewId, ViewTypeId, input::Button},
    texts::view::{CHUNK_SIZE, Caret, Journal, MAX_CHUNKS, Text},
};

#[test]
fn neighbour_sees_the_edit_in_the_same_tick_and_only_this_text_is_recomputed() {
    in_both_orders(&[("a.rs", "fn a() {}\nlet b;\n"), ("b.rs", "b\n")], |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        h.problems("a.rs", &[1]);
        h.settle();
        let (a, b) = (h.path("a.rs"), h.path("b.rs"));
        h.click(&h.text_area("a.rs"), 0, 0);
        h.exec.counts.views.clear();
        let before = h.see::<Text>(&a).unwrap().revision();
        // Один сырой ввод, без работы очередей после него.
        h.key("Enter");

        assert_eq!(h.text("a.rs"), "\nfn a() {}\nlet b;\n");
        assert_eq!(
            h.problem_messages("a.rs"),
            [(2, "замечание 1".into())],
            "замечание сдвинуто тем же тактом"
        );
        assert_eq!(h.see::<Caret>(&a).unwrap().position.line, 1);
        assert_eq!(
            h.see::<Journal>(&a)
                .unwrap()
                .changes_since(before)
                .unwrap()
                .len(),
            1
        );
        let texts = [
            ViewTypeId::Text,
            ViewTypeId::Viewport,
            ViewTypeId::Caret,
            ViewTypeId::Journal,
            ViewTypeId::Area,
            ViewTypeId::Problems,
        ];
        for view_type in texts {
            let recomputed: Vec<_> = h
                .exec
                .counts
                .views
                .iter()
                .filter(|(key, _)| key.view_type() == view_type)
                .collect();
            assert_eq!(recomputed.len(), 1, "{recomputed:?}");
            assert_eq!(*recomputed[0].1, 1, "{recomputed:?}");
        }
        assert!(!h.exec.counts.views.contains_key(&ViewId::Text(b)));
    });
}

#[test]
fn undo_returns_the_text_and_the_journal_goes_on() {
    in_both_orders(&[("a.rs", "ab")], |h| {
        h.open("a.rs", false);
        let opened = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        h.key("x");
        assert!(h.dirty("a.rs"));
        h.key("Ctrl+Z");
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("ab".into(), false));
        assert_eq!(
            h.see::<Journal>(&h.path("a.rs"))
                .unwrap()
                .changes_since(opened)
                .unwrap()
                .len(),
            2
        );
    });
}

#[test]
fn switching_a_language_changes_the_view_without_any_delivery_to_texts() {
    in_both_orders(&[("a.py", "a = 1\n"), ("b.rs", "b\n")], |h| {
        h.open("a.py", false);
        h.open("b.rs", false);
        let language = |h: &Harness, name| h.see::<Text>(&h.path(name)).unwrap().language;
        assert_eq!(language(h, "a.py"), Some(Language::Python));
        assert_eq!(h.servers().len(), 2);
        h.exec.counts = Default::default();
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Python));
        assert_eq!(language(h, "a.py"), None);
        assert_eq!(language(h, "b.rs"), Some(Language::Rust));
        assert!(!h.exec.counts.deliveries.contains_key(&ComponentId::Texts));
        h.settle();
        assert_eq!(
            h.servers(),
            [Language::Rust],
            "сервер выключенного языка погашен"
        );
        assert!(h.outline("a.py").is_none());

        h.exec.send(ConfigMsg::ToggleLanguage(Language::Python));
        h.settle();
        assert_eq!(language(h, "a.py"), Some(Language::Python));
        assert_eq!(h.servers().len(), 2);
        assert!(!h.exec.counts.deliveries.contains_key(&ComponentId::Texts));
    });
}

#[test]
fn saving_clears_the_mark_and_keeps_the_content_name() {
    in_both_orders(&[("a.rs", "a")], |h| {
        h.open("a.rs", false);
        h.key("x");
        let revision = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        let opened = h.see::<Text>(&h.path("a.rs")).unwrap().disk;
        h.key("Ctrl+S");
        h.settle();
        let text = h.see::<Text>(&h.path("a.rs")).unwrap();
        assert_eq!((text.dirty, text.revision()), (false, revision));
        assert_ne!(text.disk, opened);
        assert_eq!(h.on_disk("a.rs"), "xa");
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.questions(), 0, "своя запись - не чужая перемена");
    });
}

/// Получатели события читают опубликованное на начало рассылки.
#[test]
fn receivers_of_one_event_read_the_same_whatever_their_order() {
    in_both_orders(&[], |h| {
        for _ in 0..3 {
            h.key("x");
        }
        let marks = &h.see::<ObserverLog>(&()).unwrap().action_counts;
        assert_eq!(marks, &[None, Some(1), Some(2)]);
    });
}

#[test]
fn journal_of_two_hundred_carets_stays_within_its_limit() {
    let mut h = Harness::new(&[("a.txt", &"ab\n".repeat(200))], false);
    h.open("a.txt", false);
    for _ in 0..200 {
        h.key("Alt+J");
    }
    for _ in 0..100 {
        h.key("x");
    }
    let path = h.path("a.txt");
    assert_eq!(h.text("a.txt").matches('x').count(), 20_000);
    let len = h.see::<Journal>(&path).unwrap().remembered();
    assert!(len <= (MAX_CHUNKS + 1) * CHUNK_SIZE, "{len}");
}

/// Кадр просит и исчезновение вида: `Writing` пропал, ничего не появилось.
#[test]
fn vanished_instance_asks_for_a_frame() {
    in_both_orders(&[("a.txt", "a")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.rewrite("a.txt", "чужое");
        h.key("Ctrl+S");
        let refused = h.run_works();
        let frames = h.exec.frame_count();
        h.finish(refused);
        assert!(h.see::<PendingWrite>(&h.path("a.txt")).is_none());
        assert_eq!(h.exec.frame_count(), frames + 1);
    });
}

/// Щелчок ставит курсор на ближнюю границу, наведение спрашивает о символе под указателем.
#[test]
fn click_takes_the_near_edge_and_hover_takes_the_sign() {
    in_both_orders(&[("a.rs", "a+b\n")], |h| {
        h.open("a.rs", false);
        let area = h.text_area("a.rs");
        let cell = h.at(&area, 0, 2).x - h.at(&area, 0, 1).x;
        let mut at = h.at(&area, 0, 0);
        at.x += cell / 2.0;
        h.exec.move_pointer(at);
        h.advance_and_wake(pepe_lib::hints::hover::HOVER_DELAY);
        h.settle();
        assert!(h.hint().unwrap().starts_with('a'));
        h.click_at(at, Button::Left);
        let position = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
        assert_eq!(position.column, 1);
    });
}

#[test]
fn long_line_is_wrapped_by_the_place_and_the_caret_stays_on_the_screen() {
    in_both_orders(&[("a.rs", &"слово ".repeat(40)), ("b.rs", "b")], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        let path = h.path("a.rs");
        let rows = |h: &Harness| {
            h.see::<crate::texts::view::Viewport>(&path)
                .unwrap()
                .rows
                .len()
        };
        let wide = rows(h);
        assert!(
            wide > 1,
            "перенос и у текста, место которого опубликовано раньше него"
        );
        h.open("b.rs", true);
        assert!(rows(h) > wide, "панель уже - рядов больше");
        h.click(&h.text_area("a.rs"), 0, 0);
        for _ in 0..rows(h) {
            h.key("Down");
        }
        let line = h.see::<Caret>(&path).unwrap().position;
        assert!(line.column > 0, "вниз - по рядам переноса");
    });
}
