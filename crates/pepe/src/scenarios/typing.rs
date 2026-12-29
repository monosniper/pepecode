//! Сценарии набора: что публикуется после ввода, что пересчитывается и что видят другие компоненты.

use super::{
    harness::{HEIGHT, Harness, in_both_orders},
    probes::ObserverLog,
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    disk::view::PendingWrite,
    exec::{ComponentId, ViewId, ViewTypeId, input::Button},
    texts::view::{Caret, JOURNAL_CHUNK_SIZE, Journal, MAX_JOURNAL_CHUNKS, Text, Viewport},
};

#[test]
fn neighbour_sees_the_edit_in_the_same_tick_and_only_this_text_is_recomputed() {
    in_both_orders(&[("a.rs", "fn a() {}\nlet b;\n"), ("b.rs", "b\n")], |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        h.problems("a.rs", &[1]);
        h.settle();
        let (edited_path, other_path) = (h.path("a.rs"), h.path("b.rs"));
        h.click(&h.text_area("a.rs"), 0, 0);
        h.exec.counts.views.clear();
        let initial_revision = h.see::<Text>(&edited_path).unwrap().revision();
        // Обработан только сам ввод, очереди работ ещё не исполнялись.
        h.key("Enter");

        assert_eq!(h.text("a.rs"), "\nfn a() {}\nlet b;\n");
        assert_eq!(
            h.problem_messages("a.rs"),
            [(2, "замечание 1".into())],
            "замечание сдвинуто тем же тактом"
        );
        assert_eq!(h.see::<Caret>(&edited_path).unwrap().position.line, 1);
        assert_eq!(
            h.see::<Journal>(&edited_path)
                .unwrap()
                .changes_since(initial_revision)
                .unwrap()
                .len(),
            1
        );
        let view_types = [
            ViewTypeId::Text,
            ViewTypeId::Viewport,
            ViewTypeId::Caret,
            ViewTypeId::Journal,
            ViewTypeId::Area,
            ViewTypeId::Problems,
        ];
        for view_type in view_types {
            let recomputed: Vec<_> = h
                .exec
                .counts
                .views
                .iter()
                .filter(|(view_id, _)| view_id.view_type() == view_type)
                .collect();
            assert_eq!(recomputed.len(), 1, "{recomputed:?}");
            assert_eq!(*recomputed[0].1, 1, "{recomputed:?}");
        }
        assert!(!h.exec.counts.views.contains_key(&ViewId::Text(other_path)));
    });
}

#[test]
fn undo_returns_the_text_and_the_journal_goes_on() {
    in_both_orders(&[("a.rs", "ab")], |h| {
        h.open("a.rs", false);
        let initial_revision = h.see::<Text>(&h.path("a.rs")).unwrap().revision();
        h.key("x");
        assert!(h.is_dirty("a.rs"));
        h.key("Ctrl+Z");
        assert_eq!((h.text("a.rs"), h.is_dirty("a.rs")), ("ab".into(), false));
        assert_eq!(
            h.see::<Journal>(&h.path("a.rs"))
                .unwrap()
                .changes_since(initial_revision)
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
        let language = |h: &Harness, name| h.see::<Text>(&h.path(name)).unwrap().language();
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
        let initial_stamp = h.see::<Text>(&h.path("a.rs")).unwrap().disk;
        h.key("Ctrl+S");
        h.settle();
        let text = h.see::<Text>(&h.path("a.rs")).unwrap();
        assert_eq!((text.is_dirty, text.revision()), (false, revision));
        assert_ne!(text.disk, initial_stamp);
        assert_eq!(h.on_disk("a.rs"), "xa");
        h.watched(&["a.rs"]);
        h.settle();
        assert_eq!(h.questions(), 0, "своя запись - не чужая перемена");
    });
}

/// Все получатели события видят то, что было опубликовано до начала его рассылки.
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
    let chunk_total = h.see::<Journal>(&path).unwrap().remembered();
    assert!(
        chunk_total <= (MAX_JOURNAL_CHUNKS + 1) * JOURNAL_CHUNK_SIZE,
        "{chunk_total}"
    );
}

/// Кадр рисуется и тогда, когда вид только исчез: `PendingWrite` пропал, а нового ничего не
/// появилось.
#[test]
fn vanished_instance_asks_for_a_frame() {
    in_both_orders(&[("a.txt", "a")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.rewrite("a.txt", "чужое");
        h.key("Ctrl+S");
        let finished_writes = h.run_works();
        let initial_count = h.exec.frame_count();
        h.finish(finished_writes);
        assert!(h.see::<PendingWrite>(&h.path("a.txt")).is_none());
        assert_eq!(h.exec.frame_count(), initial_count + 1);
    });
}

/// Нажатие ставит курсор у ближайшей границы символа, а подсказка спрашивает о символе под
/// указателем.
#[test]
fn click_takes_the_near_edge_and_hover_takes_the_sign() {
    in_both_orders(&[("a.rs", "a+b\n")], |h| {
        h.open("a.rs", false);
        let text_area = h.text_area("a.rs");
        let cell_width = h.at(&text_area, 0, 2).x - h.at(&text_area, 0, 1).x;
        let mut point = h.at(&text_area, 0, 0);
        point.x += cell_width / 2.0;
        h.exec.move_pointer(point);
        h.advance_and_wake(pepe_lib::hints::hover::HOVER_DELAY);
        h.settle();
        assert!(h.hint().unwrap().starts_with('a'));
        h.click_at(point, Button::Left);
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
        let row_count = |h: &Harness| h.see::<Viewport>(&path).unwrap().rows.len();
        let full_width_rows = row_count(h);
        assert!(
            full_width_rows > 1,
            "перенос и у текста, место которого опубликовано раньше него"
        );
        h.open("b.rs", true);
        assert!(row_count(h) > full_width_rows, "панель уже - рядов больше");
        h.click(&h.text_area("a.rs"), 0, 0);
        for _ in 0..row_count(h) {
            h.key("Down");
        }
        let position = h.see::<Caret>(&path).unwrap().position;
        assert!(position.column > 0, "вниз - по рядам переноса");
    });
}

/// При смене ширины большой текст сразу перенесён на экране, а ниже и выше него - когда кончится
/// работа. Её итог экрана не меняет, а после правки или паники она начинается заново.
#[test]
fn large_text_is_wrapped_on_the_screen_before_the_rest() {
    let text = format!("коротко\n{}\n", "слово ".repeat(60)).repeat(3_000);
    in_both_orders(&[("a.txt", &text)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let viewport = |h: &Harness| h.see::<Viewport>(&path).unwrap().clone();
        let shown_rows = |h: &Harness| -> Vec<(usize, usize, usize, i32)> {
            let rows = viewport(h).rows;

            (rows.iter())
                .map(|row| (row.line, row.start, row.end, row.top))
                .collect()
        };
        // Переключённый дважды перенос считает все строки сразу.
        let rewrapped_total = |h: &mut Harness| {
            h.key("Alt+Z");
            h.key("Alt+Z");
            viewport(h).total
        };
        h.key("Ctrl+End");
        h.key("PageUp");
        let after_resize: [fn(&mut Harness); 3] = [
            |_| {},
            |h| h.key("я"),
            |h| h.exec.panic_component(ComponentId::Texts),
        ];
        for (after_resize, width) in after_resize.into_iter().zip([600.0, 700.0, 500.0]) {
            h.resize(width, HEIGHT);
            after_resize(h);
            let (rows, total) = (shown_rows(h), viewport(h).total);
            h.settle();
            assert_eq!(shown_rows(h), rows, "{width}");
            let settled_total = viewport(h).total;
            assert_ne!(settled_total, total, "{width}");
            assert_eq!(settled_total, rewrapped_total(h), "{width}");
        }
    });
}

/// Новая ширина таба из настроек и из `.editorconfig` переносит большой текст так же: сначала на
/// экране, остальное - когда кончится работа.
#[test]
fn large_text_is_rewrapped_in_the_background_for_a_new_tab_width() {
    let text = format!("коротко\n{}\n", "\tсло\tво".repeat(30)).repeat(6_000);
    let files = [(".editorconfig", "root = true\n"), ("a.txt", &text)];
    in_both_orders(&files, |h| {
        let configure = |h: &mut Harness, tab_width| {
            h.configure(|settings| {
                settings.wrap = true;
                settings.indentation.tab_width = Some(tab_width);
            });
        };
        configure(h, 4);
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let total = |h: &Harness| h.see::<Viewport>(&path).unwrap().total;
        let mut totals = vec![total(h)];
        configure(h, 7);
        totals.push(total(h));
        h.change_on_disk(".editorconfig", "root = true\n[*]\ntab_width = 2\n");
        totals.push(total(h));
        // Сразу по ширине таба переносится только текст, который ещё не перенесён.
        for (tab_width, total_after_change) in [4, 7, 2].into_iter().zip(totals) {
            let config = format!("root = true\n[*]\ntab_width = {tab_width}\n");
            h.change_on_disk(".editorconfig", &config);
            h.key("Alt+Z");
            h.key("Alt+Z");
            assert_eq!(total(h), total_after_change, "{tab_width}");
        }
    });
}
