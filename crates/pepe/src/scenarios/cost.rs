//! Сколько стоит одно нажатие в большом тексте и среди трёхсот открытых файлов.

use crate::status::view::StatusSubject;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use pepe_lib::editor::scroll::{BAR_FADE, BAR_VISIBLE_TIME};

use super::{
    harness::{Harness, in_both_orders},
    probes::ObserverProbeMsg,
};
use crate::{
    exec::{ComponentId, Counts, ViewId, work::WorkQueue},
    texts::view::{Text, Viewport},
};

const LINES: usize = 300_000;

/// Открывает `other_count` файлов и поверх них большой текст, в котором с `is_wide` каждая строка
/// переносится. Сервер языка запущен, у большого текста сто замечаний.
fn open_big_file(other_count: usize, is_wide: bool) -> Harness {
    pepe_core::local_revisions(1);
    let line = "let value = compute(first, second, third); // ".repeat(if is_wide { 2 } else { 1 });
    let text: String = (0..LINES).map(|index| format!("{line}{index}\n")).collect();
    let mut h = Harness::new(&[("big.rs", &text)], false);
    for index in 0..other_count {
        h.rewrite(&format!("f{index}.rs"), "текст\n");
        h.open(&format!("f{index}.rs"), false);
    }
    h.open("big.rs", false);
    h.problems(
        "big.rs",
        &(0..100).map(|index| index * 1000).collect::<Vec<_>>(),
    );
    h.settle();
    assert_eq!(
        (h.server_start_count(), h.focus()),
        (1, h.text_area("big.rs"))
    );
    h.take_notices();

    h
}

/// Медиана и 99-й процентиль времени тысячи нажатий, перед которыми было пять тысяч для разогрева.
fn measure(mut press: impl FnMut()) -> (Duration, Duration) {
    for _ in 0..5_000 {
        press();
    }
    let mut times: Vec<Duration> = (0..1_000)
        .map(|_| {
            let start = Instant::now();
            press();

            start.elapsed()
        })
        .collect();
    times.sort();

    (times[500], times[990])
}

/// Запуск: `cargo test --release -p pepe -- --ignored --nocapture measured`.
#[test]
#[ignore = "замер"]
fn measured_key_press() {
    for is_wide in [false, true] {
        for other_count in [0, 300] {
            let mut h = open_big_file(other_count, is_wide);
            let editor_time = measure(|| h.key("x"));
            let buffer = pepe_core::Buffer::open(&h.path("big.rs")).unwrap();
            let mut editor = pepe_core::Editor::new(buffer);
            editor.apply(pepe_core::Command::Wrap(80));
            let core_time = measure(|| _ = editor.apply(pepe_core::Command::Type("x".into())));
            println!(
                "замер: перенос {is_wide}, ещё открыто {other_count}: {editor_time:?}, pepe-core {core_time:?}"
            );
        }
    }
}

#[test]
fn key_press_touches_one_text_out_of_three_hundred() {
    let mut h = open_big_file(300, true);
    h.exec.counts = Default::default();
    h.key("x");
    assert!(h.exec.take_works().is_empty(), "в полосы ничего не легло");
    assert!(h.take_notices().is_empty());
    let path = h.path("big.rs");
    let counts = &h.exec.counts;
    let view_count: usize = counts.views.values().sum();
    let delivery_count: usize = counts.deliveries.values().sum();
    println!("пересчётов видов {view_count}: {:?}", counts.views);
    println!("доставок {delivery_count}: {:?}", counts.deliveries);
    // Виды самого текста и его замечаний. Место подсказки не меняется.
    let area = ViewId::Area(h.text_area("big.rs"));
    let text_views = [
        ViewId::Text(path.clone()),
        ViewId::Viewport(path.clone()),
        ViewId::Caret(path.clone()),
        ViewId::Journal(path.clone()),
        ViewId::TextViewState(path.clone()),
        ViewId::Problems(path.clone()),
        area,
    ];
    // Замечания сдвинулись вместе с текстом: пересчитаны их отметки, список файлов с замечаниями и
    // значки переходов этого текста.
    let mark_views = [
        ViewId::Decorations((ComponentId::Diag, path.clone())),
        ViewId::FileDecorations(ComponentId::Diag),
        ViewId::Decorations((ComponentId::Nav, path.clone())),
    ];
    // Сведения для строки состояния: позиция, язык и счётчики замечаний.
    let status_views = [ComponentId::Texts, ComponentId::Servers, ComponentId::Diag]
        .map(|component| ViewId::StatusParts((component, StatusSubject::File(path.clone()))));
    let recomputed: BTreeSet<&ViewId> = counts
        .views
        .keys()
        .filter(|view_id| {
            view_id.publisher() != Some(ComponentId::EchoProbe)
                && view_id.publisher() != Some(ComponentId::ObserverProbe)
        })
        .collect();
    let expected = text_views.iter().chain(&mark_views).chain(&status_views);
    assert_eq!(recomputed, expected.collect());
    let own_views = text_views.iter().chain(&status_views[..1]);
    assert!(
        own_views
            .into_iter()
            .all(|view_id| counts.views[view_id] == 1)
    );
    assert!(h.see::<Viewport>(&path).unwrap().rows.len() <= 20);
    assert_eq!(
        h.see::<Text>(&path).unwrap().snapshot.line_count(),
        LINES + 1
    );
}

#[test]
fn animation_wakes_the_watchers_once_and_moves_by_time() {
    in_both_orders(&[("a.rs", &"строка\n".repeat(200))], |h| {
        // Без фокуса курсор не мигает: все сроки и кадры - прокрутки и полосы.
        h.focus_window(false);
        h.open("a.rs", false);
        let (path, area) = (h.path("a.rs"), h.text_area("a.rs"));
        let at = h.at(&area, 0, 0);
        h.exec.counts = Default::default();
        h.wheel(at, 3.0);
        assert_eq!(h.see::<Viewport>(&path).unwrap().top, 9.0);
        let row_top = |h: &Harness| h.rows(&area)[0].0.y;
        let first_top = row_top(h);
        let version = |h: &Harness| h.exec.views().version::<Viewport>(&path);
        let version_before = version(h);
        assert!(h.exec.sleep_until().is_some());
        h.advance_and_wake(Duration::from_millis(30));
        assert_ne!(row_top(h), first_top, "кадр доезда");
        assert_eq!(version(h), version_before, "наблюдателей будят один раз");
        // Щелчок попадает в строку, которая сейчас нарисована, а не в ту, которая будет в конце
        // прокрутки.
        h.exec.press(at, crate::exec::input::Button::Left);
        let line = h
            .see::<crate::texts::view::Caret>(&path)
            .unwrap()
            .position
            .line;
        assert!(0 < line && line < 9, "{line}");
        // Нажатие остановило прокрутку, её полоса исчезла: будить исполнителя незачем.
        h.advance_and_wake(BAR_VISIBLE_TIME);
        h.advance_and_wake(BAR_FADE);
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none()
        );
    });
}

/// Работы очередей исполняются на настоящих потоках.
#[test]
fn queue_works_run_on_threads() {
    let mut h = Harness::new(&[("a.rs", "a")], false);
    h.ask_open("a.rs", false);
    let works = h.exec.take_works();
    assert_eq!(
        works.iter().map(|work| work.queue()).collect::<Vec<_>>(),
        [WorkQueue::Reads]
    );
    let system = h.system.clone();
    let thread = std::thread::spawn(move || {
        works
            .into_iter()
            .map(|work| work.run(&*system))
            .collect::<Vec<_>>()
    });
    h.finish(thread.join().unwrap());
    assert_eq!(h.text("a.rs"), "a");
}

/// Фон окна закрашивает каждую точку один раз: корень рисует его только вокруг панелей, а под ними
/// - нет, иначе кадр закрашивал бы всё окно дважды.
#[test]
fn window_backdrop_fills_each_point_once() {
    in_both_orders(&[("a.rs", "текст\n")], |h| {
        h.open("a.rs", false);
        let root = crate::exec::view::ROOT;
        let rect = crate::exec::place_of(&h.exec, &root).unwrap();
        let filled_area: f64 = (h.exec.drawn(&root))
            .flat_map(pepe_ui::draw::DrawList::items)
            .map(|item| match *item {
                pepe_ui::draw::Item::Fill { edges, height, .. } => {
                    f64::from(edges.1 - edges.0) * height as f64
                }
                _ => 0.0,
            })
            .sum();
        assert_eq!(filled_area, rect.width * rect.height);
    });
}

/// Перед кадром точки не стираются: корень окна закрашивает каждую, и прежнего кадра не видно.
#[test]
fn frame_covers_the_window_without_a_clear() {
    in_both_orders(&[("a.rs", "текст\n")], |h| {
        h.open("a.rs", false);
        let root = crate::exec::view::ROOT;
        let rect = crate::exec::place_of(&h.exec, &root).unwrap();
        let size = (rect.width as usize, rect.height as usize);
        let mut over_zeros = vec![0; size.0 * size.1];
        h.exec.raster(&mut over_zeros, size);
        let mut over_old_frame = vec![0x00ab_cdef; size.0 * size.1];
        h.exec.raster(&mut over_old_frame, size);
        assert!(over_zeros == over_old_frame, "прежние точки видны");
    });
}

/// Нажатие в тексте с замечаниями собирает их отметки один раз, после всех сдвигов, а не после
/// каждого из них.
#[test]
fn key_press_merges_problem_marks_once() {
    let text = "строка\n".repeat(1000);
    in_both_orders(&[("a.rs", &text)], |h| {
        h.open("a.rs", false);
        h.problems(
            "a.rs",
            &(0..100).map(|index| index * 10).collect::<Vec<_>>(),
        );
        h.settle();
        let path = h.path("a.rs");
        let marks = ViewId::Decorations((ComponentId::Diag, path.clone()));
        for shortcut in ["x", "y", "Enter", "Backspace"] {
            h.exec.counts = Default::default();
            h.key(shortcut);
            h.settle();
            let counts = &h.exec.counts.views;
            assert_eq!(counts.get(&marks), Some(&1), "{shortcut}: {counts:?}");
        }
        assert_eq!(h.problem_messages("a.rs").len(), 100);
    });
}

/// Нажатие в тексте без замечаний их отметок не пересчитывает.
#[test]
fn key_press_without_problems_leaves_their_marks_alone() {
    in_both_orders(&[("a.rs", "строка\n")], |h| {
        h.open("a.rs", false);
        h.settle();
        let marks = ViewId::Decorations((ComponentId::Diag, h.path("a.rs")));
        h.exec.counts = Default::default();
        h.key("x");
        h.settle();
        assert!(!h.exec.counts.views.contains_key(&marks));
    });
}

/// Пробуждение раньше всех сроков никого не зовёт, а в срок - только тех, чей он.
#[test]
fn wake_reaches_only_those_whose_time_has_come() {
    in_both_orders(&[("a.rs", "x")], |h| {
        h.open("a.rs", false);
        h.key("x");
        h.work();
        let deadline = h.exec.next_deadline().expect("срок");
        assert!(deadline > h.exec.now());
        h.exec.counts = Counts::default();
        h.exec.wake();
        assert!(h.exec.counts.deliveries.is_empty(), "{:?}", h.exec.counts);
        h.advance_and_wake(deadline - h.exec.now());
        assert!(!h.exec.counts.deliveries.is_empty());
    });
}

/// Состояние тронуто, а опубликованное прежнее: кадр рисуется, только если тронули область.
#[test]
fn touch_without_news_draws_no_frame() {
    in_both_orders(&[("a.rs", "x")], |h| {
        h.open("a.rs", false);
        let watch = ObserverProbeMsg::WatchTextPresence;
        h.exec.send(watch(h.path("a.rs")));
        let frame_count = h.exec.frame_count();
        h.exec.send(watch(h.path("a.rs")));
        assert_eq!(h.exec.frame_count(), frame_count);
    });
}
