//! Паника в любом вызове кода компонента.

use super::harness::{Harness, both};
use crate::{
    exec::{At, Part, input::Button, view::AreaId},
    layout::PROMPT,
    search::view::Prompt,
    texts::view::{Caret, Text, Viewport},
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")];

/// Опубликованное согласовано с текстом, правка и отмена работают.
fn sane(h: &mut Harness, text: &str) {
    let path = h.path("a.rs");
    assert_eq!(h.text("a.rs"), text);
    let line = h.see::<Caret>(&path).unwrap().cursor.line;
    assert!(line < h.see::<Text>(&path).unwrap().snapshot.line_count());
    assert!(!h.see::<Viewport>(&path).unwrap().rows.is_empty());
    assert_eq!(h.focus(), h.text_area("a.rs"));
    // Щелчок кончает набор: отмена снимает только следующую букву.
    h.click(&h.text_area("a.rs"), 0, 0);
    h.key("z");
    assert_ne!(h.text("a.rs"), text);
    h.key("Ctrl+Z");
    assert_eq!(h.text("a.rs"), text);
    let drawn = h.exec.drawn(&h.text_area("a.rs")).unwrap();
    assert_eq!(drawn[0].1, text.lines().next().unwrap());
}

#[test]
fn texts_keep_the_edit_made_before_the_panic() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.panic_in(Part::Texts, At::Input);
        h.key("x");
        assert!(!h.exec.exiting());
        sane(h, "xalpha\n");
        // Правка упавшей доставки - в истории.
        h.key("Ctrl+Z");
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("alpha\n".into(), false));
    });
}

#[test]
fn panic_in_a_view_keeps_the_former_until_the_reset_and_then_agrees() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("Ctrl+F");
        h.click(&h.text_area("a.rs"), 0, 0);
        h.panic_in(Part::Texts, At::View);
        h.key("x");
        sane(h, "xalpha\n");
        assert!(h.see::<Prompt>(&()).is_some(), "остальные целы");
    });
}

#[test]
fn panic_in_under_cancels_this_press_only() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.panic_in(Part::Texts, At::Under);
        h.click(&h.text_area("a.rs"), 0, 3);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.column, 0);
        h.click(&h.text_area("a.rs"), 0, 3);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.column, 3);
        sane(h, "alpha\n");
    });
}

#[test]
fn panic_in_paint_resets_the_owner_and_the_next_frame_is_whole() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.panic_in(Part::Texts, At::Paint);
        h.key("x");
        sane(h, "xalpha\n");
        h.key("Ctrl+F");
        h.panic_in(Part::Search, At::Paint);
        h.key("f");
        assert!(h.see::<Prompt>(&()).is_none(), "сброшен");
        assert!(!h.visible(&PROMPT));
        sane(h, "xalpha\n");
    });
}

#[test]
fn panic_in_handle_of_the_popup_is_a_refusal_for_the_asker() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.panic_in(Part::Popup, At::Handle);
        h.key("Ctrl+Q");
        assert!(!h.popup(AreaId::Modal) && !h.exec.exiting());
        sane(h, "xalpha\n");
        h.key("Ctrl+Q");
        assert!(h.popup(AreaId::Modal), "следующее окошко открывается");
    });
}

#[test]
fn reset_of_the_asker_takes_its_question_off() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+Q");
        h.panic_in(Part::Guard, At::On);
        h.key("Left");
        assert!(!h.popup(AreaId::Modal));
        sane(h, "xalpha\n");
    });
}

#[test]
fn disk_questions_outlive_the_reset_of_disk_and_of_popup() {
    both(FILES, |h| {
        for name in ["c.rs", "b.rs", "a.rs"] {
            h.open(name, false);
            h.key("x");
        }
        for name in ["a.rs", "b.rs", "c.rs"] {
            h.change_on_disk(name, "с диска");
        }
        assert_eq!(h.questions(), 3);
        h.panic_in(Part::Disk, At::Handle);
        h.change_on_disk("a.rs", "с диска 2");
        assert_eq!(h.questions(), 3);
        assert!(h.visible(&h.question("a.rs")));
        h.panic_in(Part::Popup, At::Input);
        h.key("Left");
        assert_eq!(h.questions(), 3);
        assert!(h.visible(&h.question("a.rs")));
        h.key("Enter");
        assert_eq!((h.questions(), h.text("a.rs")), (2, "с диска 2".into()));
    });
}

#[test]
fn watch_survives_the_reset_and_lost_changes_are_checked() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.panic_in(Part::Disk, At::Handle);
        h.change_on_disk("a.rs", "один\n");
        // Доставка `Seen` упала вместе с заказанной сверкой: полная сверка по сроку.
        h.pass(std::time::Duration::ZERO);
        assert_eq!(h.text("a.rs"), "один\n");
        h.change_on_disk("a.rs", "два\n");
        assert_eq!(h.text("a.rs"), "два\n");
    });
}

#[test]
fn servers_reset_stops_the_process_and_opens_the_texts_anew() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        assert_eq!(h.started(), 1);
        h.panic_in(Part::Servers, At::Changed);
        h.key("x");
        assert_eq!((h.started(), h.servers().len()), (2, 1));
        h.point("b.rs", 0, 1);
        h.work();
        assert!(h.hint().unwrap().starts_with("xbeta"));
    });
}

#[test]
fn every_owner_survives_a_panic_in_every_call() {
    let calls = [
        At::Handle,
        At::On,
        At::Changed,
        At::Input,
        At::Deadline,
        At::View,
        At::Under,
        At::Paint,
    ];
    both(FILES, |h| {
        h.open("a.rs", false);
        for &part in Part::ALL {
            for at in calls {
                h.pass(std::time::Duration::from_secs(20));
                h.panic_in(part, at);
                let text = h.text("a.rs");
                h.key("x");
                h.key("Ctrl+F");
                h.key("f");
                h.menu_button();
                h.menu_button();
                h.point("a.rs", 0, 0);
                h.work();
                h.press(h.at(&h.text_area("a.rs"), 3, 70), Button::Left);
                h.exec.bomb = None;
                if h.see::<Prompt>(&()).is_some() {
                    h.key("Ctrl+F");
                    if h.focus() == PROMPT {
                        h.key("Ctrl+F");
                    }
                }
                while h.text("a.rs") != text && h.dirty("a.rs") {
                    h.key("Ctrl+Z");
                }
                assert_eq!(h.text("a.rs"), text, "{part:?} {at:?}");
                assert!(!h.exec.exiting(), "{part:?} {at:?}");
                assert_eq!(h.focus(), h.text_area("a.rs"), "{part:?} {at:?}");
            }
        }
        sane(h, "alpha\n");
    });
}

/// Поле со `Sub` уже записано, а открытие подписки пропало с эффектами упавшей доставки.
#[test]
#[ignore = "вопрос к устройству: Sub в состоянии пережил подписку, которую не открыли"]
fn watch_ordered_by_a_fallen_delivery_is_still_opened() {
    for reversed in [false, true] {
        let mut h = Harness::unstarted(FILES, reversed);
        h.panic_in(Part::Disk, At::Changed);
        h.exec.start();
        h.work();
        h.open("a.rs", false);
        h.change_on_disk("a.rs", "один\n");
        assert_eq!(h.text("a.rs"), "один\n");
    }
}
