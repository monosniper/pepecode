//! Цена нажатия: большой текст с переносом и историей, триста открытых текстов.

use std::time::{Duration, Instant};

use super::harness::{Harness, both};
use crate::{
    exec::{
        Family,
        input::{KeyName, Stroke},
        work::Lane,
    },
    panes::msg::PanesMsg,
    texts::view::{Text, Viewport},
};

const LINES: usize = 300_000;

/// Большой текст (`wide` - каждая строка с переносом) поверх `open` открытых.
fn opened(open: usize, wide: bool) -> Harness {
    pepe_core::local_revisions(1);
    let line = "let value = compute(first, second, third); // ".repeat(if wide { 2 } else { 1 });
    let big: String = (0..LINES).map(|at| format!("{line}{at}\n")).collect();
    let mut h = Harness::new(&[("big.txt", &big)], false);
    for at in 0..open {
        h.rewrite(&format!("f{at}.txt"), "текст\n");
        h.open(&format!("f{at}.txt"), false);
    }
    h.open("big.txt", false);

    h
}

fn letter(h: &mut Harness) {
    h.exec.key(
        Stroke {
            ctrl: false,
            shift: false,
            key: KeyName::Letter('x'),
        },
        Some("x"),
    );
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

/// Запуск: `cargo test --release -p pepe-next -- --ignored --nocapture measured`.
#[test]
#[ignore = "замер"]
fn measured_key_press() {
    for wide in [false, true] {
        for open in [0, 300] {
            let mut h = opened(open, wide);
            let whole = timed(|| letter(&mut h));
            let buffer = pepe_core::Buffer::open(&h.path("big.txt")).unwrap();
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
    letter(&mut h);
    let path = h.path("big.txt");
    let counts = &h.exec.counts;
    let views: usize = counts.views.values().sum();
    let deliveries: usize = counts.deliveries.values().sum();
    println!("пересчётов видов {views}: {:?}", counts.views);
    println!("доставок {deliveries}: {:?}", counts.deliveries);
    let text = counts
        .views
        .keys()
        .filter(|key| key.family() == Family::Text)
        .count();
    assert_eq!(text, 1);
    assert!(views <= 6 && deliveries <= 20);
    assert!(h.see::<Viewport>(&path).unwrap().rows.len() <= 20);
    assert_eq!(
        h.see::<Text>(&path).unwrap().snapshot.line_count(),
        LINES + 1
    );
}

#[test]
fn glide_wakes_the_watchers_once_and_moves_by_time() {
    both(&[("a.rs", &"строка\n".repeat(200))], |h| {
        h.open("a.rs", false);
        let (path, area) = (h.path("a.rs"), h.text_area("a.rs"));
        let at = h.at(&area, 0, 0);
        h.exec.counts = Default::default();
        h.exec.wheel(at, 10.0);
        assert_eq!(h.see::<Viewport>(&path).unwrap().top, 10.0);
        let drawn = |h: &Harness| h.exec.drawn(&area).unwrap()[0].0.y;
        let first = drawn(h);
        let seen = h.exec.seen().version::<Viewport>(&path);
        assert!(h.exec.sleep_until().is_some());
        h.pass(Duration::from_millis(30));
        assert_ne!(drawn(h), first, "кадр доезда");
        // Щелчок попадает в нарисованное, а не в конечное.
        h.exec.press(at, crate::exec::input::Button::Left);
        let line = h
            .see::<crate::texts::view::Caret>(&path)
            .unwrap()
            .cursor
            .line;
        assert!(0 < line && line < 10, "{line}");
        h.pass(Duration::from_millis(200));
        assert_eq!(
            h.exec.seen().version::<Viewport>(&path),
            seen,
            "наблюдателей будят один раз"
        );
        assert!(h.exec.sleep_until().is_none());
    });
}

/// Работа полосы уходит на настоящий поток.
#[test]
fn lane_works_run_on_threads() {
    let mut h = Harness::new(&[("a.rs", "a")], false);
    h.exec.send(PanesMsg::Open {
        path: h.path("a.rs"),
        right: false,
    });
    let works = h.exec.take_works();
    assert_eq!(
        works.iter().map(|work| work.lane()).collect::<Vec<_>>(),
        [Lane::Reads]
    );
    let world = h.world.clone();
    let done = std::thread::spawn(move || {
        works
            .into_iter()
            .map(|work| work.run(&*world))
            .collect::<Vec<_>>()
    });
    h.finish(done.join().unwrap());
    assert_eq!(h.text("a.rs"), "a");
}
