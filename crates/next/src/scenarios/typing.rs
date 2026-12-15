//! Набор, публикация, чтение соседом.

use super::harness::both;
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::{Family, KeyRef, Part},
    servers::view::{Outline, Problems},
    texts::view::{Caret, Journal, Text},
};

#[test]
fn neighbour_sees_the_edit_in_the_same_tick_and_only_this_text_is_recomputed() {
    both(&[("a.rs", "fn a() {}\nlet b;\n"), ("b.rs", "b\n")], |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        h.problems("a.rs", &[1]);
        h.work();
        let (a, b) = (h.path("a.rs"), h.path("b.rs"));
        h.click(&h.text_area("a.rs"), 0, 0);
        h.exec.counts.views.clear();
        let before = h.see::<Text>(&a).unwrap().revision();
        // Один сырой ввод, без работы полос после него.
        let stroke = crate::exec::input::Stroke {
            ctrl: false,
            shift: false,
            key: crate::exec::input::KeyName::Enter,
        };
        h.exec.key(stroke, None);

        assert_eq!(h.text("a.rs"), "\nfn a() {}\nlet b;\n");
        assert_eq!(
            h.see::<Problems>(&a).unwrap()[0].0,
            2,
            "замечание сдвинуто тем же тактом"
        );
        assert_eq!(h.see::<Caret>(&a).unwrap().cursor.line, 1);
        assert_eq!(
            h.see::<Journal>(&a).unwrap().since(before).unwrap().len(),
            1
        );
        let texts = [
            Family::Text,
            Family::Viewport,
            Family::Caret,
            Family::Journal,
            Family::Area,
        ];
        for family in texts {
            let recomputed: Vec<_> = h
                .exec
                .counts
                .views
                .iter()
                .filter(|(key, _)| key.family() == family)
                .collect();
            assert_eq!(recomputed.len(), 1, "{recomputed:?}");
            assert_eq!(*recomputed[0].1, 1, "{recomputed:?}");
        }
        assert!(!h.exec.counts.views.contains_key(&KeyRef::Text(b)));
    });
}

#[test]
fn undo_returns_the_text_and_the_journal_goes_on() {
    both(&[("a.rs", "ab")], |h| {
        h.open("a.rs", false);
        let opened = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        h.key("x");
        assert!(h.dirty("a.rs"));
        h.key("Ctrl+Z");
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("ab".into(), false));
        assert_eq!(
            h.see::<Journal>(&h.path("a.rs"))
                .unwrap()
                .since(opened)
                .unwrap()
                .len(),
            2
        );
    });
}

#[test]
fn switching_a_language_changes_the_view_without_any_delivery_to_texts() {
    both(&[("a.py", "a = 1\n"), ("b.rs", "b\n")], |h| {
        h.open("a.py", false);
        h.open("b.rs", false);
        let language =
            |h: &super::harness::Harness, name| h.see::<Text>(&h.path(name)).unwrap().language;
        assert_eq!(language(h, "a.py"), Some(Language::Python));
        assert_eq!(h.servers().len(), 2);
        h.exec.counts = Default::default();
        h.exec.send(ConfigMsg::Flip(Language::Python));
        assert_eq!(language(h, "a.py"), None);
        assert_eq!(language(h, "b.rs"), Some(Language::Rust));
        assert!(!h.exec.counts.deliveries.contains_key(&Part::Texts));
        h.work();
        assert_eq!(
            h.servers(),
            [Language::Rust],
            "сервер выключенного языка погашен"
        );
        assert!(h.see::<Outline>(&h.path("a.py")).is_none());

        h.exec.send(ConfigMsg::Flip(Language::Python));
        h.work();
        assert_eq!(language(h, "a.py"), Some(Language::Python));
        assert_eq!(h.servers().len(), 2);
        assert!(!h.exec.counts.deliveries.contains_key(&Part::Texts));
    });
}

#[test]
fn saving_clears_the_mark_and_keeps_the_content_name() {
    both(&[("a.rs", "a")], |h| {
        h.open("a.rs", false);
        h.key("x");
        let edited = h.see::<Text>(&h.path("a.rs")).unwrap().edited;
        assert!(edited.is_some());
        h.key("Ctrl+S");
        let text = h.see::<Text>(&h.path("a.rs")).unwrap();
        assert_eq!((text.dirty, text.edited), (false, edited));
        assert_eq!(std::fs::read_to_string(h.path("a.rs")).unwrap(), "xa");
        h.watched(&["a.rs"]);
        h.work();
        assert_eq!(h.questions(), 0, "своя запись - не чужая перемена");
    });
}

#[test]
fn long_line_is_wrapped_by_the_place_and_the_caret_stays_on_the_screen() {
    both(&[("a.rs", &"слово ".repeat(40)), ("b.rs", "b")], |h| {
        h.open("a.rs", false);
        let path = h.path("a.rs");
        let rows = |h: &super::harness::Harness| {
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
        let line = h.see::<Caret>(&path).unwrap().cursor;
        assert!(line.column > 0, "вниз - по рядам переноса");
    });
}
