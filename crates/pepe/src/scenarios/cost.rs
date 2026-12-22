//! Цена нажатия: большой текст с переносом и историей, триста открытых текстов.

use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use pepe_lib::editor::scroll::{BAR_FADE, BAR_VISIBLE_TIME};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{ComponentId, ViewId, work::WorkQueue},
    texts::view::{Text, Viewport},
};

const LINES: usize = 300_000;

/// Большой текст (`wide` - каждая строка с переносом) поверх `open` открытых; у всех есть
/// язык, сервер поднят, у большого сто замечаний.
fn opened(open: usize, wide: bool) -> Harness {
    pepe_core::local_revisions(1);
    let line = "let value = compute(first, second, third); // ".repeat(if wide { 2 } else { 1 });
    let big: String = (0..LINES).map(|at| format!("{line}{at}\n")).collect();
    let mut h = Harness::new(&[("big.rs", &big)], false);
    for at in 0..open {
        h.rewrite(&format!("f{at}.rs"), "текст\n");
        h.open(&format!("f{at}.rs"), false);
    }
    h.open("big.rs", false);
    h.problems("big.rs", &(0..100).map(|at| at * 1000).collect::<Vec<_>>());
    h.settle();
    assert_eq!((h.started(), h.focus()), (1, h.text_area("big.rs")));
    h.take_notices();

    h
}

/// Середина и 99% времени тысячи вызовов `press` после пяти тысяч разогрева.
fn timed(mut press: impl FnMut()) -> (Duration, Duration) {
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
    for wide in [false, true] {
        for open in [0, 300] {
            let mut h = opened(open, wide);
            let whole = timed(|| h.key("x"));
            let buffer = pepe_core::Buffer::open(&h.path("big.rs")).unwrap();
            let mut editor = pepe_core::Editor::new(buffer);
            editor.apply(pepe_core::Command::Wrap(80));
            let core = timed(|| _ = editor.apply(pepe_core::Command::Type("x".into())));
            println!("замер: перенос {wide}, ещё открыто {open}: {whole:?}, pepe-core {core:?}");
        }
    }
}

#[test]
fn key_press_touches_one_text_out_of_three_hundred() {
    let mut h = opened(300, true);
    h.exec.counts = Default::default();
    h.key("x");
    assert!(h.exec.take_works().is_empty(), "в полосы ничего не легло");
    assert!(h.take_notices().is_empty());
    let path = h.path("big.rs");
    let counts = &h.exec.counts;
    let views: usize = counts.views.values().sum();
    let deliveries: usize = counts.deliveries.values().sum();
    println!("пересчётов видов {views}: {:?}", counts.views);
    println!("доставок {deliveries}: {:?}", counts.deliveries);
    // Сам текст: снимок, видимое, курсор, журнал, область; его замечания; место подсказки - нет.
    let area = ViewId::Area(h.text_area("big.rs"));
    let own = [
        ViewId::Text(path.clone()),
        ViewId::Viewport(path.clone()),
        ViewId::Caret(path.clone()),
        ViewId::Journal(path.clone()),
        ViewId::TextViewState(path.clone()),
        ViewId::Problems(path.clone()),
        area,
    ];
    // Замечания большого сдвинулись: их отметки в тексте и список файлов с замечаниями (по
    // файлу с замечаниями, а не по открытому тексту); значки переходов этого текста.
    let marks = [
        ViewId::Decorations((ComponentId::Diag, path.clone())),
        ViewId::FileDecorations(ComponentId::Diag),
        ViewId::Decorations((ComponentId::Nav, path.clone())),
    ];
    let recomputed: BTreeSet<&ViewId> = counts
        .views
        .keys()
        .filter(|key| {
            key.publisher() != Some(ComponentId::EchoProbe)
                && key.publisher() != Some(ComponentId::ObserverProbe)
        })
        .collect();
    assert_eq!(recomputed, own.iter().chain(&marks).collect());
    assert!(own.iter().all(|key| counts.views[key] == 1));
    assert!(h.see::<Viewport>(&path).unwrap().rows.len() <= 20);
    assert_eq!(
        h.see::<Text>(&path).unwrap().snapshot.line_count(),
        LINES + 1
    );
}

#[test]
fn animation_wakes_the_watchers_once_and_moves_by_time() {
    in_both_orders(&[("a.rs", &"строка\n".repeat(200))], |h| {
        h.open("a.rs", false);
        let (path, area) = (h.path("a.rs"), h.text_area("a.rs"));
        let at = h.at(&area, 0, 0);
        h.exec.counts = Default::default();
        h.wheel(at, 3.0);
        assert_eq!(h.see::<Viewport>(&path).unwrap().top, 9.0);
        let drawn = |h: &Harness| h.rows(&area)[0].0.y;
        let first = drawn(h);
        let version = |h: &Harness| h.exec.views().version::<Viewport>(&path);
        let views = version(h);
        assert!(h.exec.sleep_until().is_some());
        h.advance_and_wake(Duration::from_millis(30));
        assert_ne!(drawn(h), first, "кадр доезда");
        assert_eq!(version(h), views, "наблюдателей будят один раз");
        // Щелчок попадает в нарисованное, а не в конечное.
        h.exec.press(at, crate::exec::input::Button::Left);
        let line = h
            .see::<crate::texts::view::Caret>(&path)
            .unwrap()
            .position
            .line;
        assert!(0 < line && line < 9, "{line}");
        // Нажатие остановило плавную прокрутку, полоса прокрутки исчезла - ждать нечего.
        h.advance_and_wake(BAR_VISIBLE_TIME);
        h.advance_and_wake(BAR_FADE);
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none()
        );
    });
}

/// Работа из очереди работ уходит на настоящий поток.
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
    let done = std::thread::spawn(move || {
        works
            .into_iter()
            .map(|work| work.run(&*system))
            .collect::<Vec<_>>()
    });
    h.finish(done.join().unwrap());
    assert_eq!(h.text("a.rs"), "a");
}

/// Фон окна заливается один раз: он - вокруг страниц панелей, страницы - своим фоном;
/// заливка под страницей, которую закроет её фон, - лишний проход кадра по всему окну.
#[test]
fn window_backdrop_fills_each_point_once() {
    in_both_orders(&[("a.rs", "текст\n")], |h| {
        h.open("a.rs", false);
        let root = crate::exec::view::ROOT;
        let window = crate::exec::place_of(&h.exec, &root).unwrap();
        let filled: f64 = (h.exec.drawn(&root))
            .flat_map(pepe_ui::draw::DrawList::items)
            .map(|item| match *item {
                pepe_ui::draw::Item::Fill { edges, height, .. } => {
                    f64::from(edges.1 - edges.0) * height as f64
                }
                _ => 0.0,
            })
            .sum();
        assert_eq!(filled, window.width * window.height);
    });
}

/// Окно перед кадром не чистится: корень закрашивает каждую точку, прежних точек не видно.
#[test]
fn frame_covers_the_window_without_a_clear() {
    in_both_orders(&[("a.rs", "текст\n")], |h| {
        h.open("a.rs", false);
        let root = crate::exec::view::ROOT;
        let window = crate::exec::place_of(&h.exec, &root).unwrap();
        let size = (window.width as usize, window.height as usize);
        let mut clean = vec![0; size.0 * size.1];
        h.exec.raster(&mut clean, size);
        let mut stale = vec![0x00ab_cdef; size.0 * size.1];
        h.exec.raster(&mut stale, size);
        assert!(clean == stale, "прежние точки видны");
    });
}

/// Нажатие в тексте с замечаниями сервера: их отметки сводятся заново один раз - после текста и
/// сдвинутых за ним мест, а не за каждым из них.
#[test]
fn key_press_merges_problem_marks_once() {
    let text = "строка\n".repeat(1000);
    in_both_orders(&[("a.rs", &text)], |h| {
        h.open("a.rs", false);
        h.problems("a.rs", &(0..100).map(|at| at * 10).collect::<Vec<_>>());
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

/// Нажатие в тексте без замечаний их отметок не сводит.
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
