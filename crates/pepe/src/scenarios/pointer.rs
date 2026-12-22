//! Указатель: захват и перетаскивание, счёт щелчков, граница окна и границы панелей,
//! размер кода, подсказка.

use std::{sync::Arc, time::Duration};

use pepe_core::TextPosition;
use pepe_lib::{
    config::settings::FONT_SIZES,
    editor::scroll::{BAR_FADE, BAR_VISIBLE_TIME, PINCH_STEP},
};
use pepe_ui::{
    draw::{FONT_SIZE, MethodIcon, TextDecorations},
    text::UiText,
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    harness::{HEIGHT, Harness, TITLE_BUTTON_Y, WIDTH, in_both_orders, window},
    probes::{ObserverLog, ObserverProbeMsg, TREE},
};
use crate::{
    exec::{
        ComponentCall, ComponentId, WindowOp,
        input::{
            AUTOSCROLL_INTERVAL, AUTOSCROLL_MAX_STEP, Button, CursorIcon, DOUBLE_CLICK_TIME,
            DRAG_THRESHOLD, HitSpot, Input, ResizeDirection, TOOLTIP_DELAY, TooltipText,
        },
        place_of,
        view::{AreaId, AreaKey, EDITOR, Point, Rect, Tooltip, WindowView},
    },
    layout::view::{MIN_PANEL_WIDTH, PANE_CORNERS, RESIZE_BORDER_WIDTH, Split, WINDOW_BACKGROUND},
    status::msg::StatusMsg,
    texts::view::{Caret, Text, Viewport},
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "alpha beta\nfoo bar foo\n    baz\n"),
    ("b.txt", "bbb\n"),
];

fn at(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

fn selected(h: &Harness, name: &str) -> Option<(TextPosition, TextPosition)> {
    h.see::<Caret>(&h.path(name)).unwrap().selection
}

fn caret(h: &Harness, name: &str) -> TextPosition {
    h.see::<Caret>(&h.path(name)).unwrap().position
}

fn top(h: &Harness, name: &str) -> f64 {
    h.see::<Viewport>(&h.path(name)).unwrap().top
}

fn long() -> String {
    (0..200).map(|line| format!("строка {line}\n")).collect()
}

/// Середина ячейки текста.
fn cell(h: &Harness, name: &str, row: usize, cell: usize) -> Point {
    h.at(&h.text_area(name), row, cell)
}

fn place(h: &Harness, name: &str) -> Rect {
    place_of(&h.exec, &h.text_area(name)).unwrap()
}

#[test]
fn selection_is_dragged_until_the_button_is_up() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let (from, to) = (cell(h, "a.txt", 0, 2), cell(h, "a.txt", 1, 5));
        h.exec.move_pointer(from);
        h.exec.press(from, Button::Left);
        h.exec.move_pointer(to);
        assert_eq!(selected(h, "a.txt"), Some((at(0, 2), at(1, 5))));
        // Захваченный указатель - у текста, где бы он ни был.
        h.exec.move_pointer(Point {
            x: 300.0,
            y: TITLE_BUTTON_Y,
        });
        assert_eq!(selected(h, "a.txt"), Some((at(0, 0), at(0, 2))));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text, "вид прежний");
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        let whole = selected(h, "a.txt");
        assert_eq!(whole, Some((at(0, 2), at(1, 5))));
        h.exec.move_pointer(from);
        assert_eq!(selected(h, "a.txt"), whole, "отпущено");
    });
}

/// Esc и клавиши без правки выделение мышью не кончают, набор и движение курсора - кончают.
#[test]
fn key_that_moves_the_caret_ends_the_drag() {
    for (key, ends) in [
        ("Esc", false),
        ("Ctrl", false),
        ("Right", true),
        ("x", true),
    ] {
        in_both_orders(FILES, |h| {
            h.open("a.txt", false);
            h.exec.press(cell(h, "a.txt", 0, 2), Button::Left);
            h.exec.move_pointer(cell(h, "a.txt", 0, 5));
            match key {
                "Ctrl" => h.hold("Ctrl"),
                key => h.key(key),
            }
            let before = selected(h, "a.txt");
            h.exec.move_pointer(cell(h, "a.txt", 1, 3));
            assert_eq!(selected(h, "a.txt") == before, ends, "{key}");
            h.exec.release(cell(h, "a.txt", 1, 3), Button::Left);
        });
    }
}

/// Отпускания за окном не бывает: выделение кончено там, где указатель был последним.
#[test]
fn pointer_out_of_the_window_ends_the_drag() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.press(cell(h, "a.txt", 0, 2), Button::Left);
        h.exec.move_pointer(cell(h, "a.txt", 0, 5));
        h.exec.pointer_left();
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        h.exec.move_pointer(cell(h, "a.txt", 1, 3));
        assert_eq!(selected(h, "a.txt"), Some((at(0, 2), at(0, 5))));
    });
}

/// Отпускание потеряно: следующее нажатие кончает прежнее выделение мышью и начинает своё.
#[test]
fn press_after_a_lost_release_starts_anew() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.open("a.txt", false);
        let place = place(h, "a.txt");
        let bar = Point {
            x: place.x + place.width - 3.0,
            y: place.y + 5.0,
        };
        h.exec.press(bar, Button::Left);
        let from = cell(h, "a.txt", 2, 1);
        h.exec.press(from, Button::Left);
        let drop = Input::Release {
            at: from,
            spot: HitSpot::Scrollbar,
            moved: false,
        };
        let inputs = &h.exec.counts.inputs;
        assert!(inputs.contains(&(h.text_area("a.txt"), drop)));
        h.exec.move_pointer(cell(h, "a.txt", 2, 4));
        assert_eq!(selected(h, "a.txt"), Some((at(2, 1), at(2, 4))));
        assert_eq!(top(h, "a.txt"), 0.0, "ползунок не едет");
        h.exec.release(from, Button::Left);
    });
}

/// Указатель за областью - автопрокрутка шаг за шагом; указатель вернулся или отпущен - стоит.
#[test]
fn text_rolls_to_the_pointer_beyond_its_edge() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.open("a.txt", false);
        let area = place(h, "a.txt");
        h.exec.press(cell(h, "a.txt", 3, 2), Button::Left);
        let below = Point {
            x: area.x + 100.0,
            y: area.y + area.height + 40.0,
        };
        h.exec.move_pointer(below);
        assert_eq!(top(h, "a.txt"), 0.0, "сразу не едет");
        let mut tops = vec![0.0];
        for _ in 0..5 {
            let due = h.exec.sleep_until().expect("шаг назначен");
            h.advance_and_wake(due - h.exec.now());
            tops.push(top(h, "a.txt"));
        }
        assert!(tops.is_sorted_by(|a, b| a < b), "{tops:?}");
        // Дальше от края - быстрее.
        let step = tops[5] - tops[4];
        h.exec.move_pointer(Point { y: 2000.0, ..below });
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert!(top(h, "a.txt") - tops[5] > step);
        // Долгий промежуток - не дальше `AUTOSCROLL_MAX_STEP`.
        let before = top(h, "a.txt");
        h.wait(2000);
        assert!(top(h, "a.txt") - before <= 300.0 * AUTOSCROLL_MAX_STEP.as_secs_f64() + 1e-6);
        // Указатель за областью не стоит на месте - автопрокрутка идёт так же.
        let before = top(h, "a.txt");
        for x in 0..10 {
            h.exec.move_pointer(Point {
                x: below.x + f64::from(x),
                ..below
            });
            h.wait(10);
        }
        assert!(top(h, "a.txt") > before);

        h.exec.move_pointer(cell(h, "a.txt", 3, 8));
        let still = top(h, "a.txt");
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert_eq!(top(h, "a.txt"), still);
        h.exec.move_pointer(below);
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        h.exec.release(below, Button::Left);
        let still = top(h, "a.txt");
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert_eq!(top(h, "a.txt"), still);
        // Выделено до места отпускания: последний целый ряд.
        let (_, end) = selected(h, "a.txt").unwrap();
        let rows = &h.see::<Viewport>(&h.path("a.txt")).unwrap().rows;
        let last = rows.iter().rfind(|row| f64::from(row.top) < area.height);
        assert_eq!(end.line, last.unwrap().line);
    });
}

#[test]
fn text_rolls_sideways_to_the_end_of_the_longest_line() {
    in_both_orders(&[("a.txt", &"ш".repeat(300))], |h| {
        h.open("a.txt", false);
        let area = place(h, "a.txt");
        let left = |h: &Harness| h.see::<Viewport>(&h.path("a.txt")).unwrap().left;
        h.exec.press(cell(h, "a.txt", 0, 2), Button::Left);
        let y = area.y + 5.0;
        h.exec.move_pointer(Point {
            x: area.x + area.width + 50.0,
            y,
        });
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        let first = left(h);
        assert!(first > 0.0);
        for _ in 0..400 {
            h.advance_and_wake(AUTOSCROLL_INTERVAL);
        }
        let end = left(h);
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert!(end > first && left(h) == end);
        assert_eq!(caret(h, "a.txt").column, 300);
        // Левее первой колонки - назад.
        h.exec.move_pointer(Point { x: area.x + 1.0, y });
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert!(left(h) < end);
        h.exec.release(Point { x: area.x, y }, Button::Left);
    });
}

/// Полоса прокрутки справа и значки свёртки слева автопрокрутке не мешают.
#[test]
fn text_rolls_sideways_under_the_bar_and_the_signs() {
    let text = format!("{}\n", "ш".repeat(200)).repeat(100);
    in_both_orders(&[("a.txt", &text)], |h| {
        h.open("a.txt", false);
        let (path, area) = (h.path("a.txt"), place(h, "a.txt"));
        let decor = TextDecorations {
            foldable: Arc::new(vec![(0, 5)]),
            ..TextDecorations::default()
        };
        h.exec
            .send(ObserverProbeMsg::Decorate(path, Box::new(decor)));
        let left = |h: &Harness| h.see::<Viewport>(&h.path("a.txt")).unwrap().left;
        h.exec.move_pointer(cell(h, "a.txt", 0, 2));
        h.exec.press(cell(h, "a.txt", 0, 2), Button::Left);
        let y = area.y + 5.0;
        h.exec.move_pointer(Point {
            x: area.x + area.width - 2.0,
            y,
        });
        for _ in 0..250 {
            h.advance_and_wake(AUTOSCROLL_INTERVAL);
        }
        assert!(left(h) > 40.0);
        for x in 45..85 {
            let before = left(h);
            h.exec.move_pointer(Point {
                x: area.x + f64::from(x),
                y,
            });
            h.advance_and_wake(AUTOSCROLL_INTERVAL);
            assert!(left(h) < before, "{x}");
        }
        // Отпущен над полосой: она под указателем.
        let bar = Point {
            x: area.x + area.width - 2.0,
            y,
        };
        h.exec.move_pointer(bar);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.exec.release(bar, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
    });
}

/// Захвативший запаниковал посреди перетаскивания: его нет, следующее нажатие обычное.
#[test]
fn drag_ends_with_the_panic_of_its_owner() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.press(cell(h, "a.txt", 0, 2), Button::Left);
        h.panic_at(ComponentId::Texts, ComponentCall::Input, 0);
        h.exec.move_pointer(cell(h, "a.txt", 0, 5));
        h.assert_panicked();
        h.settle();
        h.exec.move_pointer(cell(h, "a.txt", 1, 5));
        assert_eq!(selected(h, "a.txt"), None);
        h.exec.release(cell(h, "a.txt", 1, 5), Button::Left);

        h.exec.press(cell(h, "a.txt", 0, 1), Button::Left);
        h.exec.move_pointer(cell(h, "a.txt", 0, 3));
        assert_eq!(selected(h, "a.txt"), Some((at(0, 1), at(0, 3))));
        h.exec.release(cell(h, "a.txt", 0, 3), Button::Left);
    });
}

/// Паника другого компонента перетаскивания не трогает.
#[test]
fn drag_outlives_the_panic_of_another() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.press(cell(h, "a.txt", 0, 2), Button::Left);
        h.exec.panic_component(ComponentId::Hints);
        h.exec.move_pointer(cell(h, "a.txt", 0, 5));
        assert_eq!(selected(h, "a.txt"), Some((at(0, 2), at(0, 5))));
        h.exec.release(cell(h, "a.txt", 0, 5), Button::Left);
    });
}

/// Показан другой файл: тянуть нечего, и вернувшийся прежний не выделяется.
#[test]
fn drag_ends_when_its_text_leaves_the_screen() {
    in_both_orders(FILES, |h| {
        h.open("b.txt", false);
        h.open("a.txt", false);
        h.exec.press(cell(h, "a.txt", 0, 2), Button::Left);
        h.key("Ctrl+Tab");
        h.exec.move_pointer(cell(h, "b.txt", 0, 1));
        assert_eq!(selected(h, "b.txt"), None);
        h.key("Ctrl+Tab");
        h.exec.move_pointer(cell(h, "a.txt", 0, 5));
        assert_eq!(selected(h, "a.txt"), None);
        h.exec.release(cell(h, "a.txt", 0, 5), Button::Left);
    });
}

/// Шаги ввода области дерева.
fn steps(h: &mut Harness) -> Vec<Input> {
    let inputs = std::mem::take(&mut h.exec.counts.inputs);
    let drag = |input: &Input| {
        matches!(
            input,
            Input::Drag { .. } | Input::Release { .. } | Input::Cancel(_)
        )
    };

    inputs
        .into_iter()
        .filter(|(area, _)| *area == TREE)
        .map(|(_, it)| it)
        .filter(drag)
        .collect()
}

/// Перетаскивание: начинается за порогом, Esc и уход из окна его отменяют.
#[test]
fn dragged_thing_starts_beyond_the_threshold_and_is_cancelled() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(ObserverProbeMsg::Tree);
        let from = Point { x: 720.0, y: 350.0 };
        let by = |x| Point {
            x: 720.0 + x,
            ..from
        };
        let spot = HitSpot::Row(0);
        let drag = |at| Input::Drag {
            at,
            spot,
            autoscroll_seconds: None,
        };
        h.exec.move_pointer(from);
        h.exec.press(from, Button::Left);
        h.exec.move_pointer(by(DRAG_THRESHOLD));
        assert_eq!(steps(h), []);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.exec.move_pointer(by(DRAG_THRESHOLD + 1.0));
        h.exec.move_pointer(by(1.0));
        assert_eq!(
            steps(h),
            [drag(by(DRAG_THRESHOLD + 1.0)), drag(by(1.0))],
            "начавшись, идёт и назад"
        );
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        h.key("Esc");
        h.exec.move_pointer(by(20.0));
        h.exec.release(by(20.0), Button::Left);
        assert_eq!(steps(h), [Input::Cancel(spot)]);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);

        h.exec.press(from, Button::Left);
        h.exec.pointer_left();
        assert_eq!(steps(h), [Input::Cancel(spot)]);
        h.exec.press(from, Button::Left);
        h.exec.release(from, Button::Left);
        let moved = false;
        assert_eq!(
            steps(h),
            [Input::Release {
                at: from,
                spot,
                moved
            }],
            "щелчок"
        );
    });
}

/// Порог растёт с масштабом окна.
#[test]
fn threshold_is_as_wide_as_the_window_scale() {
    in_both_orders(FILES, |h| {
        h.exec.window(WindowView {
            scale: 2.0,
            ..window(WIDTH, HEIGHT)
        });
        h.exec.send(ObserverProbeMsg::Tree);
        h.exec.press(Point { x: 720.0, y: 350.0 }, Button::Left);
        h.exec.move_pointer(Point { x: 729.0, y: 350.0 });
        assert_eq!(steps(h), []);
        h.exec.move_pointer(Point { x: 731.0, y: 350.0 });
        assert_eq!(steps(h).len(), 1);
        h.exec.pointer_left();
    });
}

#[test]
fn clicks_in_one_place_select_the_word_then_the_line() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let spot = cell(h, "a.txt", 1, 5);
        h.exec.move_pointer(spot);
        h.click_times(spot, Button::Left, 1);
        assert_eq!(selected(h, "a.txt"), None);
        // Чуть в сторону, но у той же буквы - тот же счёт.
        h.click_times(
            Point {
                x: spot.x + 1.0,
                ..spot
            },
            Button::Left,
            1,
        );
        assert_eq!(selected(h, "a.txt"), Some((at(1, 4), at(1, 7))));
        h.click_times(spot, Button::Left, 1);
        assert_eq!(selected(h, "a.txt"), Some((at(1, 0), at(1, 11))));
        h.click_times(spot, Button::Left, 1);
        assert_eq!(selected(h, "a.txt"), Some((at(1, 0), at(1, 11))));
    });
}

#[test]
fn clicks_are_counted_anew_after_a_pause_a_move_and_a_key() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let (spot, other) = (cell(h, "a.txt", 1, 5), cell(h, "a.txt", 0, 2));
        let resets: [&dyn Fn(&mut Harness); 3] = [
            &|h| h.advance_and_wake(DOUBLE_CLICK_TIME),
            &|h| h.click_times(other, Button::Left, 1),
            &|h| h.key("Esc"),
        ];
        for reset in resets {
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.click_times(spot, Button::Left, 1);
            reset(h);
            h.click_times(spot, Button::Left, 1);
            assert_eq!(selected(h, "a.txt"), None);
        }
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(spot, Button::Left, 1);
        h.advance_and_wake(DOUBLE_CLICK_TIME - Duration::from_millis(1));
        h.click_times(spot, Button::Left, 1);
        assert!(selected(h, "a.txt").is_some());
    });
}

/// Двойной щелчок - слово буквы под указателем, в какую бы её часть ни попали.
#[test]
fn double_click_on_the_last_quarter_of_a_wide_letter() {
    in_both_orders(&[("a.txt", "a漢 b\n")], |h| {
        h.open("a.txt", false);
        let view = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        let stops = [1, 2].map(|column| view.rows[0].char_edge(column));
        let (gutter, place) = (view.grid.gutter, place(h, "a.txt"));
        let wide = stops[1] - stops[0];
        for part in [0.1, 0.5, 0.95] {
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            let spot = Point {
                x: place.x + f64::from(gutter + stops[0] + wide * part),
                y: place.y + 5.0,
            };
            h.click_times(spot, Button::Left, 2);
            assert_eq!(selected(h, "a.txt"), Some((at(0, 0), at(0, 2))), "{part}");
        }
    });
}

#[test]
fn modifiers_change_what_a_press_in_the_text_does() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.click_times(cell(h, "a.txt", 0, 2), Button::Left, 1);
        h.hold("Shift");
        h.click_times(cell(h, "a.txt", 0, 5), Button::Left, 1);
        assert_eq!(selected(h, "a.txt"), Some((at(0, 2), at(0, 5))));
        h.hold("Alt");
        let count = |h: &Harness| h.see::<Caret>(&h.path("a.txt")).unwrap().carets.len();
        h.exec.press(cell(h, "a.txt", 1, 1), Button::Left);
        assert_eq!(count(h), 2);
        // Добавленный курсор не тянется.
        h.exec.move_pointer(cell(h, "a.txt", 1, 4));
        assert_eq!(count(h), 2);
        assert_eq!(selected(h, "a.txt"), None);
        h.exec.release(cell(h, "a.txt", 1, 4), Button::Left);
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(cell(h, "a.txt", 1, 1), Button::Left, 1);
        assert_eq!(count(h), 1, "тот же курсор убран");
        h.hold("Ctrl");
        h.exec.press(cell(h, "a.txt", 2, 1), Button::Left);
        h.exec.move_pointer(cell(h, "a.txt", 2, 4));
        assert_eq!((caret(h, "a.txt"), selected(h, "a.txt")), (at(2, 1), None));
        h.exec.release(cell(h, "a.txt", 2, 4), Button::Left);
    });
}

/// Ползунок движется за указателем; под указателем полоса не исчезает.
#[test]
fn thumb_is_dragged_and_the_bar_stays_under_the_pointer() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.open("a.txt", false);
        h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE);
        let area = place(h, "a.txt");
        let on = |y: f64| Point {
            x: area.x + area.width - 7.0,
            y: area.y + y,
        };
        let frames = |h: &Harness| h.exec.frame_count();
        let before = frames(h);
        h.exec.move_pointer(on(5.0));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert!(frames(h) > before, "полоса показалась");
        let shown = frames(h);
        h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE);
        assert_eq!((frames(h), h.exec.sleep_until()), (shown, None), "и стоит");
        let carets = caret(h, "a.txt");
        h.exec.press(on(5.0), Button::Left);
        assert_eq!(top(h, "a.txt"), 0.0, "взят - стоит");
        h.exec.move_pointer(on(105.0));
        let part = top(h, "a.txt");
        assert!(part > 0.0);
        // Указатель в стороне - ползунок у него в руках.
        h.exec.move_pointer(Point { x: 10.0, ..on(1e4) });
        assert_eq!(top(h, "a.txt"), 200.0);
        h.exec.release(on(1e4), Button::Left);
        h.exec.move_pointer(on(5.0));
        assert_eq!((top(h, "a.txt"), caret(h, "a.txt")), (200.0, carets));
        // Ушёл - исчезает, как после прокрутки.
        h.exec.move_pointer(cell(h, "a.txt", 0, 3));
        assert!(h.exec.sleep_until().is_some());
        h.wait(3000);
        assert_eq!(h.exec.sleep_until(), None);
    });
}

/// Значки у строк: рука, подсветка, нажатие сворачивает; выделение не трогают.
#[test]
fn fold_sign_is_hovered_and_folds_by_a_press() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let decor = TextDecorations {
            foldable: Arc::new(vec![(0, 1)]),
            ..TextDecorations::default()
        };
        h.exec
            .send(ObserverProbeMsg::Decorate(path.clone(), Box::new(decor)));
        h.click_times(cell(h, "a.txt", 2, 1), Button::Left, 1);
        let area = h.text_area("a.txt");
        let sign = |h: &Harness, row: f64| {
            let (place, grid) = (place(h, "a.txt"), h.see::<Viewport>(&path).unwrap().grid);

            Point {
                x: place.x + f64::from(grid.gutter) - 14.0,
                y: place.y + (row + 0.5) * grid.line as f64,
            }
        };
        h.exec.move_pointer(sign(h, 0.0));
        assert_eq!(h.exec.views().hovered_spot(&area), Some(HitSpot::Fold(0)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.exec.move_pointer(sign(h, 1.0));
        assert_eq!(
            h.exec.views().hovered_spot(&area),
            Some(HitSpot::Text),
            "знака нет"
        );
        let rows = |h: &Harness| h.see::<Viewport>(&path).unwrap().rows.len();
        let before = rows(h);
        h.click_times(sign(h, 0.0), Button::Left, 1);
        assert_eq!(rows(h), before - 1);
        assert_eq!(caret(h, "a.txt"), at(2, 1));
        // Подпись на фоне у свёрнутых строк раскрывает их.
        let plate = cell(h, "a.txt", 0, 4);
        h.exec.move_pointer(plate);
        assert_eq!(
            h.exec.views().hovered_spot(&area),
            Some(HitSpot::FoldedLines(0))
        );
        h.click_times(plate, Button::Left, 1);
        assert_eq!(rows(h), before);
    });
}

#[test]
fn tip_of_a_sign_comes_after_a_pause() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let sign = |line| MethodIcon {
            line,
            to_parent: false,
            inherited: false,
            tooltip: format!("к методу {line}").into(),
        };
        let decor = TextDecorations {
            method_icons: Arc::new(vec![sign(0), sign(1)]),
            ..TextDecorations::default()
        };
        h.exec
            .send(ObserverProbeMsg::Decorate(h.path("a.txt"), Box::new(decor)));
        let gutter = h.see::<Viewport>(&h.path("a.txt")).unwrap().grid.gutter;
        let spot = |h: &Harness, row| Point {
            x: place(h, "a.txt").x + f64::from(gutter) - 40.0,
            ..cell(h, "a.txt", row, 0)
        };
        let told = |h: &Harness| {
            let tip = h.see::<Tooltip>(&()).unwrap().as_ref();

            tip.map(|tip| match &tip.text {
                TooltipText::Text(text) => text.to_string(),
                TooltipText::Button { name, .. } => (*name).to_owned(),
            })
        };
        let label = AreaKey::new(ComponentId::Layout, AreaId::Tooltip);
        h.exec.move_pointer(spot(h, 0));
        assert_eq!(told(h), None);
        let due = h.exec.sleep_until().expect("подсказка назначена");
        assert_eq!(due - h.exec.now(), TOOLTIP_DELAY);
        h.advance_and_wake(TOOLTIP_DELAY - Duration::from_millis(1));
        assert!(!h.visible(&label));
        h.wait(1);
        assert_eq!(told(h), Some("к методу 0".into()));
        let drawn: Vec<String> = h.rows(&label).into_iter().map(|(_, text)| text).collect();
        assert!(drawn.contains(&"к методу 0".into()), "{drawn:?}");
        // Нарисованная ввода не берёт; у соседнего значка - сразу.
        h.exec.move_pointer(spot(h, 1));
        assert_eq!(told(h), Some("к методу 1".into()));
        h.exec.move_pointer(cell(h, "a.txt", 0, 3));
        assert_eq!(told(h), None);
        h.advance_and_wake(TOOLTIP_DELAY);
        h.exec.move_pointer(spot(h, 0));
        assert_eq!(told(h), None, "пауза - заново");
    });
}

#[test]
fn border_of_the_files_panel_is_dragged_within_its_limits() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let panel = |h: &Harness| h.see::<Split>(&()).unwrap().panel;
        let editor = |h: &Harness| place_of(&h.exec, &EDITOR).unwrap().x;
        let usual = panel(h);
        let divider = Point {
            x: editor(h) - 3.0,
            y: 200.0,
        };
        h.exec.move_pointer(divider);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::EwResize);
        assert_eq!(
            h.exec.views().hovered_spot(&PANE_CORNERS),
            Some(HitSpot::PanelDivider)
        );
        h.exec.press(divider, Button::Left);
        assert_eq!(panel(h), usual, "нажатие не двигает");
        h.exec.move_pointer(Point { x: 209.0, y: 400.0 });
        assert_eq!((panel(h), editor(h)), (200.0, 212.0));
        h.exec.move_pointer(Point { x: 1.0, ..divider });
        assert_eq!(panel(h), MIN_PANEL_WIDTH);
        h.exec.move_pointer(Point {
            x: 790.0,
            ..divider
        });
        assert_eq!(panel(h), WIDTH as f32 / 2.0);
        h.exec.release(
            Point {
                x: 790.0,
                ..divider
            },
            Button::Left,
        );
        let held = Point {
            x: editor(h) - 3.0,
            ..divider
        };
        h.exec.panic_component(ComponentId::Layout);
        assert_eq!(panel(h), WIDTH as f32 / 2.0, "ширина переживает сброс");
        h.click_times(held, Button::Left, 2);
        assert_eq!(panel(h), usual, "двойной щелчок");
    });
}

#[test]
fn title_moves_the_window_and_its_buttons_work() {
    in_both_orders(FILES, |h| {
        let title = Point {
            x: 400.0,
            y: TITLE_BUTTON_Y,
        };
        h.click_times(title, Button::Left, 1);
        assert_eq!(h.exec.take_window_ops(), [WindowOp::DragMove]);
        h.click_times(title, Button::Left, 1);
        assert_eq!(h.exec.take_window_ops(), [WindowOp::ToggleMaximize]);
        h.click_times(title, Button::Left, 1);
        assert_eq!(
            h.exec.take_window_ops(),
            [WindowOp::DragMove],
            "счёт заново"
        );
        h.exec.press(title, Button::Right);
        assert_eq!(h.exec.take_window_ops(), []);
        let buttons = [
            (WIDTH - 88.0, HitSpot::Minimize, WindowOp::Minimize),
            (WIDTH - 52.0, HitSpot::Maximize, WindowOp::ToggleMaximize),
        ];
        for (x, spot, op) in buttons {
            let button = Point {
                x,
                y: TITLE_BUTTON_Y,
            };
            let before = h.exec.frame_count();
            h.exec.move_pointer(button);
            assert!(h.exec.frame_count() > before, "подсвечена");
            assert_eq!(h.exec.views().hovered_spot(&WINDOW_BACKGROUND), Some(spot));
            h.click_times(button, Button::Left, 1);
            assert_eq!(h.exec.take_window_ops(), [op]);
        }
    });
}

#[test]
fn window_edges_resize_it_unless_it_is_maximized() {
    use ResizeDirection::*;
    in_both_orders(FILES, |h| {
        let border = f64::from(RESIZE_BORDER_WIDTH);
        let (right, bottom) = (WIDTH - 1.0, HEIGHT - 1.0);
        for (x, y, side) in [
            (0.0, 0.0, NorthWest),
            (border - 1.0, 300.0, West),
            (300.0, border - 1.0, North),
            (right, 0.0, NorthEast),
            (right, 300.0, East),
            (right, bottom, SouthEast),
            (300.0, bottom, South),
            (0.0, bottom, SouthWest),
        ] {
            h.exec.move_pointer(Point { x, y });
            assert_eq!(h.exec.cursor_icon(), CursorIcon::from(side));
            h.click_times(Point { x, y }, Button::Left, 1);
            assert_eq!(h.exec.take_window_ops(), [WindowOp::DragResize(side)]);
        }
        h.exec.move_pointer(Point {
            x: border,
            y: 300.0,
        });
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        h.exec.window(WindowView {
            maximized: true,
            ..window(WIDTH, HEIGHT)
        });
        h.click_times(Point { x: 0.0, y: 300.0 }, Button::Left, 1);
        assert_eq!(h.exec.take_window_ops(), []);
    });
}

#[test]
fn code_size_follows_the_wheel_with_ctrl_and_the_pinch() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.open("a.txt", false);
        let size = |h: &Harness| (h.exec.views().style().scale.code * FONT_SIZE).round();
        let spot = cell(h, "a.txt", 1, 1);
        h.exec.move_pointer(spot);
        h.hold("Ctrl");
        h.wheel(spot, -1.0);
        assert_eq!(size(h), FONT_SIZE + 1.0, "от себя - крупнее");
        h.wheel(spot, 2.0);
        assert_eq!(size(h), FONT_SIZE, "один шаг на событие");
        assert_eq!(top(h, "a.txt"), 0.0);
        h.hold("");
        h.exec.pinch(0.05, TouchPhase::Moved);
        assert_eq!(size(h), FONT_SIZE);
        h.exec.pinch(0.12, TouchPhase::Moved);
        assert_eq!(size(h), FONT_SIZE + 2.0);
        h.key("Ctrl+0");
        assert_eq!(size(h), FONT_SIZE);
        // Над заголовком жест масштаба - тоже размер кода: всё, что само не листается.
        h.exec.move_pointer(Point {
            x: 300.0,
            y: TITLE_BUTTON_Y,
        });
        h.exec.pinch(0.5, TouchPhase::Moved);
        assert_eq!(size(h), FONT_SIZE + 6.0);
        for _ in 0..40 {
            h.exec.move_pointer(spot);
            h.exec.pinch(PINCH_STEP, TouchPhase::Moved);
        }
        assert_eq!(size(h), *FONT_SIZES.end(), "предел");
        h.exec.send(StatusMsg::Show("сказано".into()));
        h.exec.pinch(PINCH_STEP, TouchPhase::Moved);
        assert_eq!(h.notice().unwrap().0, "сказано", "менять нечего");
    });
}

/// Колесо листает текст под указателем, фокус остаётся в своём.
#[test]
fn wheel_over_the_other_side_rolls_it_and_keeps_the_keys() {
    in_both_orders(&[("a.txt", &long()), ("b.txt", &long())], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        let focus = h.focus();
        assert_eq!(focus, h.text_area("b.txt"));
        h.wheel(cell(h, "a.txt", 1, 1), 1.0);
        assert!(top(h, "a.txt") > 0.0);
        assert_eq!((top(h, "b.txt"), h.focus()), (0.0, focus));
    });
}

#[test]
fn wheel_with_shift_goes_sideways() {
    in_both_orders(
        &[("a.txt", &format!("{}\n{}", "ш".repeat(300), long()))],
        |h| {
            h.open("a.txt", false);
            let spot = cell(h, "a.txt", 1, 1);
            h.hold("Shift");
            h.wheel(spot, 2.0);
            let view = h.see::<Viewport>(&h.path("a.txt")).unwrap();
            assert_eq!((view.top, view.left), (0.0, 6.0));
            let delta = MouseScrollDelta::PixelDelta((0.0, -60.0).into());
            h.exec.wheel(spot, delta, TouchPhase::Moved);
            assert!(top(h, "a.txt") > 0.0, "пальцы - как без Shift");
        },
    );
}

/// Меню открыто чем-то другим: кнопка открывает своё, а не закрывает чужое.
#[test]
fn button_never_closes_what_another_opened() {
    in_both_orders(&[("a.rs", "fn a() {}\n")], |h| {
        h.open("a.rs", false);
        h.menu_at_caret("a.rs");
        assert!(h.popup(AreaId::Menu));
        h.menu_button();
        assert!(h.popup(AreaId::Menu), "своё");
        h.menu_button();
        assert!(!h.popup(AreaId::Menu));
    });
}

/// Средняя кнопка и кнопки "назад", "вперёд" ничего не выбирают и не закрывают.
/// Значки текста без фокуса не подсвечены; нажатие отдаёт ему фокус и тут же сворачивает.
#[test]
fn fold_sign_of_the_other_side_folds_by_the_first_press() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.key("Ctrl+1");
        let path = h.path("a.txt");
        let decor = TextDecorations {
            foldable: Arc::new(vec![(0, 1)]),
            ..TextDecorations::default()
        };
        h.exec
            .send(ObserverProbeMsg::Decorate(path.clone(), Box::new(decor)));
        h.key("Ctrl+2");
        assert_eq!(h.focus(), h.text_area("b.txt"));
        let (place, grid) = (place(h, "a.txt"), h.see::<Viewport>(&path).unwrap().grid);
        let sign = Point {
            x: place.x + f64::from(grid.gutter) - 14.0,
            y: place.y + 5.0,
        };
        h.exec.move_pointer(sign);
        assert_eq!(
            h.exec.views().hovered_spot(&h.text_area("a.txt")),
            Some(HitSpot::Text)
        );
        let rows = h.see::<Viewport>(&path).unwrap().rows.len();
        h.click_times(sign, Button::Left, 1);
        assert_eq!(h.focus(), h.text_area("a.txt"));
        assert_eq!(h.see::<Viewport>(&path).unwrap().rows.len(), rows - 1);
        assert_eq!(selected(h, "a.txt"), None);
    });
}

/// Кнопки мыши "назад" и "вперёд" - действия области с фокусом, где бы ни был указатель.
#[test]
fn back_and_forward_of_the_mouse_are_acts() {
    use pepe_ui::keys::KeyAction;

    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(ObserverProbeMsg::Tree);
        h.click_times(Point { x: 720.0, y: 350.0 }, Button::Left, 1);
        let spot = cell(h, "a.txt", 0, 2);
        for (button, act) in [
            (Button::Back, KeyAction::NavBack),
            (Button::Forward, KeyAction::NavForward),
        ] {
            let acted = (TREE, Input::Action(act, HitSpot::Unnamed));
            h.exec.counts.inputs.clear();
            h.exec.press(spot, button);
            assert!(h.exec.counts.inputs.contains(&acted), "{act:?}");
        }
    });
}

/// Нажатие в заголовке - мимо меню: оно закрыто, окно переносят.
#[test]
fn press_in_the_title_closes_the_menu_and_moves_the_window() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.click_times(cell(h, "a.txt", 0, 2), Button::Right, 1);
        let open = |h: &Harness| h.popup(AreaId::Menu);
        assert!(open(h));
        h.click_times(Point { x: 600.0, y: 15.0 }, Button::Left, 1);
        assert!(!open(h));
        assert_eq!(h.exec.take_window_ops(), [WindowOp::DragMove]);
    });
}

#[test]
fn other_buttons_leave_the_text_alone() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.menu_at_caret("a.txt");
        let spot = cell(h, "a.txt", 2, 2);
        for button in [Button::Middle, Button::Back, Button::Forward] {
            h.click_times(spot, button, 2);
        }
        assert!(h.popup(AreaId::Menu));
        assert_eq!((caret(h, "a.txt"), selected(h, "a.txt")), (at(0, 0), None));
    });
}

fn refused(h: &Harness) -> Vec<UiText> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |note| note.refused.clone())
}

#[test]
fn edit_under_a_screen_with_keys_is_refused_in_its_words() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(ObserverProbeMsg::Tree);
        h.click_times(Point { x: 720.0, y: 350.0 }, Button::Left, 1);
        assert_eq!(h.focus(), TREE);
        for key in ["Ctrl+D", "x", "Ctrl+Alt+J", "Delete"] {
            h.key(key);
        }
        assert_eq!(refused(h), [UiText::EditInFiles]);
        assert_eq!(h.text("a.txt"), FILES[0].1);
        // Сочетания окна - мимо экрана.
        h.key("Ctrl+F");
        assert_ne!(h.focus(), TREE);
    });
}

/// Файл открывается: правка показанного ждёт и говорит об этом, ход по вкладкам - нет.
#[test]
fn edit_while_a_file_opens_is_refused() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.ask_open("b.txt", true);
        h.key("x");
        h.key("Ctrl+Z");
        h.key("Right");
        assert_eq!(refused(h), [UiText::EditWhileOpening; 3]);
        assert_eq!(h.text("a.txt"), FILES[0].1);
        h.settle();
        h.key("x");
        assert_eq!(h.text("b.txt"), "xbbb\n");
        assert_eq!(refused(h).len(), 3);
    });
}

#[test]
fn edit_under_a_question_about_the_file_is_refused() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.change_on_disk("a.txt", "чужое\n");
        assert_eq!(h.questions(), 1);
        h.key("Ctrl+D");
        assert_eq!(refused(h), [UiText::EditNotEditable]);
    });
}

/// Удержание клавиши повторяет набор и ход, но не закрытие.
#[test]
fn held_key_repeats_only_what_may_be_repeated() {
    in_both_orders(FILES, |h| {
        h.open("b.txt", false);
        h.open("a.txt", false);
        h.key("Right");
        h.repeat("Right");
        assert_eq!(caret(h, "a.txt"), at(0, 2));
        h.key("Ctrl+W");
        h.repeat("Ctrl+W");
        assert!(h.see::<Text>(&h.path("b.txt")).is_some());
    });
}

#[test]
fn own_strokes_from_the_settings_replace_the_usual() {
    use pepe_ui::keys::{KeyAction, KeyName, Mods, Shortcut};

    in_both_orders(FILES, |h| {
        h.configure(|settings| {
            let shortcut = Shortcut::new(Mods::ALT, KeyName::Letter(b'D'));
            settings
                .keymap
                .set(KeyAction::EditDuplicate, vec![shortcut])
                .unwrap();
        });
        h.open("b.txt", false);
        h.key("Ctrl+D");
        assert_eq!(h.text("b.txt"), "bbb\n");
        h.key("Alt+D");
        assert_eq!(h.text("b.txt"), "bbb\nbbb\n");
    });
}

/// Сочетание, которым открывают строку, в ней её закрывает, даже если у поля на нём своё действие.
#[test]
fn stroke_that_opens_the_line_closes_it_before_the_field_takes_it() {
    use pepe_ui::keys::{KeyAction, KeyName, Mods, Shortcut};

    in_both_orders(FILES, |h| {
        h.configure(|settings| {
            let keys = [KeyName::Letter(b'F'), KeyName::Backspace];
            let shortcuts = keys.map(|key| Shortcut::new(Mods::CTRL, key));
            settings
                .keymap
                .set(KeyAction::FindInFile, shortcuts.to_vec())
                .unwrap();
        });
        h.open("a.txt", false);
        let text = h.focus();
        for key in ["Ctrl+F", "f", "o"] {
            h.key(key);
        }
        assert_ne!(h.focus(), text);
        h.key("Ctrl+Backspace");
        assert_eq!(h.focus(), text);
        assert_eq!(h.text("a.txt"), FILES[0].1);
    });
}

/// Над текстом другой панели указатель текстовый, над непрочитанным как текст - обычный.
#[test]
fn pointer_over_the_other_pane_follows_what_it_shows() {
    in_both_orders(&[("a.txt", "один\nдва\n"), ("b.txt", "б\n")], |h| {
        std::fs::write(h.path("c.dat"), [0xff, 0, 1, 2]).unwrap();
        h.open("a.txt", false);
        for (name, cursor_icon) in [("b.txt", CursorIcon::Text), ("c.dat", CursorIcon::Default)] {
            h.open(name, true);
            h.key("Ctrl+1");
            let area = h.text_area(name);
            let place = place_of(&h.exec, &area).expect("место текста");
            let middle = Point {
                x: place.x + place.width / 2.0,
                y: place.y + place.height / 2.0,
            };
            h.exec.move_pointer(middle);
            assert_ne!(h.focus(), area, "клавиши - в своей панели");
            assert_eq!(h.exec.cursor_icon(), cursor_icon, "{name}");
        }
    });
}

/// Граница окна - поверх окошка, и оно её не держит.
#[test]
fn window_edges_answer_under_a_window() {
    use ResizeDirection::*;
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+W");
        assert!(h.title().is_some(), "окошко");
        let edge = Point { x: 0.0, y: 300.0 };
        h.exec.move_pointer(edge);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::from(West));
        h.click_times(edge, Button::Left, 1);
        assert_eq!(h.exec.take_window_ops(), [WindowOp::DragResize(West)]);
        assert!(h.title().is_some(), "окошко на месте");
    });
}

/// Правая кнопка на поле другой панели: фокус - у неё, меню - её текста.
#[test]
fn right_press_around_the_other_text_opens_its_menu() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.key("Ctrl+1");
        assert_eq!(h.focus(), h.text_area("a.txt"));
        let place = place_of(&h.exec, &h.text_area("b.txt")).expect("место текста");
        let above = Point {
            x: place.x + place.width / 2.0,
            y: place.y - 2.0,
        };
        h.click_at(above, Button::Right);
        assert_eq!(h.focus(), h.text_area("b.txt"), "клавиши - другой панели");
        assert!(h.popup(AreaId::Menu), "меню её текста");
    });
}

/// Правая кнопка при выделенном курсор не двигает: меню - о выделенном.
#[test]
fn right_press_keeps_the_selection() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let area = h.text_area("a.txt");
        let word = h.at(&area, 0, 1);
        h.click_times(word, Button::Left, 2);
        let chosen = selected(h, "a.txt");
        assert!(chosen.is_some());
        h.click_at(h.at(&area, 2, 2), Button::Right);
        assert_eq!(selected(h, "a.txt"), chosen);
    });
}
