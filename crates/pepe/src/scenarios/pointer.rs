//! Указатель: перетаскивание и удержание, счёт щелчков, границы окна и панелей, прокрутка за край,
//! размер кода и подсказки у кнопок.

use std::{sync::Arc, time::Duration};

use pepe_core::TextPosition;
use pepe_lib::{
    config::settings::FONT_SIZES,
    editor::scroll::{BAR_FADE, BAR_VISIBLE_TIME, PINCH_STEP},
};
use pepe_ui::{
    draw::{
        FONT_SIZE, MethodIcon, TextDecorations,
        code::{FOLD, TEXT_PAD},
        parts::Tone,
    },
    text::UiText,
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    harness::{HEIGHT, Harness, ROW_HEIGHT, TITLE_BUTTON_Y, WIDTH, in_both_orders, window},
    probes::{DRAWER, ObserverLog, ObserverProbeMsg, TREE},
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
    layout::view::{FilesPanelWidth, MIN_PANEL_WIDTH, PANE_CORNERS, WINDOW_BACKGROUND},
    texts::view::{Caret, Text, Viewport},
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "alpha beta\nfoo bar foo\n    baz\n"),
    ("b.txt", "bbb\n"),
];

fn position(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

fn selection(h: &Harness, name: &str) -> Option<(TextPosition, TextPosition)> {
    h.see::<Caret>(&h.path(name)).unwrap().selection
}

fn text_top(h: &Harness, name: &str) -> f64 {
    h.see::<Viewport>(&h.path(name)).unwrap().top
}

fn long_text() -> String {
    (0..200).map(|line| format!("строка {line}\n")).collect()
}

/// Середина ячейки текста `name`.
fn cell_point(h: &Harness, name: &str, row: usize, column: usize) -> Point {
    h.at(&h.text_area(name), row, column)
}

fn text_place(h: &Harness, name: &str) -> Rect {
    place_of(&h.exec, &h.text_area(name)).unwrap()
}

#[test]
fn selection_is_dragged_until_the_button_is_up() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let (start, end) = (cell_point(h, "a.txt", 0, 2), cell_point(h, "a.txt", 1, 5));
        h.exec.move_pointer(start);
        h.exec.press(start, Button::Left);
        h.exec.move_pointer(end);
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(0, 2), position(1, 5)))
        );
        // Пока кнопка нажата, указатель принадлежит тексту, где бы ни находился.
        h.exec.move_pointer(Point {
            x: 300.0,
            y: TITLE_BUTTON_Y,
        });
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(0, 0), position(0, 2)))
        );
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text, "вид прежний");
        h.exec.move_pointer(end);
        h.exec.release(end, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        let final_selection = selection(h, "a.txt");
        assert_eq!(final_selection, Some((position(0, 2), position(1, 5))));
        h.exec.move_pointer(start);
        assert_eq!(selection(h, "a.txt"), final_selection, "отпущено");
    });
}

/// Набор и движение курсора прерывают выделение мышью, а Esc и одиночный Ctrl - нет.
#[test]
fn key_that_moves_the_caret_ends_the_drag() {
    for (key, ends_drag) in [
        ("Esc", false),
        ("Ctrl", false),
        ("Right", true),
        ("x", true),
    ] {
        in_both_orders(FILES, |h| {
            h.open("a.txt", false);
            h.exec.press(cell_point(h, "a.txt", 0, 2), Button::Left);
            h.exec.move_pointer(cell_point(h, "a.txt", 0, 5));
            match key {
                "Ctrl" => h.hold("Ctrl"),
                key => h.key(key),
            }
            let initial_selection = selection(h, "a.txt");
            h.exec.move_pointer(cell_point(h, "a.txt", 1, 3));
            assert_eq!(
                selection(h, "a.txt") == initial_selection,
                ends_drag,
                "{key}"
            );
            h.exec.release(cell_point(h, "a.txt", 1, 3), Button::Left);
        });
    }
}

/// За окном отпускание кнопки не приходит, поэтому выделение кончается там, где указатель был
/// последним.
#[test]
fn pointer_out_of_the_window_ends_the_drag() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.press(cell_point(h, "a.txt", 0, 2), Button::Left);
        h.exec.move_pointer(cell_point(h, "a.txt", 0, 5));
        h.exec.pointer_left();
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        h.exec.move_pointer(cell_point(h, "a.txt", 1, 3));
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(0, 2), position(0, 5)))
        );
    });
}

/// Отпускание потерялось: следующее нажатие завершает прежнее перетаскивание и начинает новое.
#[test]
fn press_after_a_lost_release_starts_anew() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.open("a.txt", false);
        let place = text_place(h, "a.txt");
        let bar_point = Point {
            x: place.x + place.width - 3.0,
            y: place.y + 5.0,
        };
        h.exec.press(bar_point, Button::Left);
        let text_point = cell_point(h, "a.txt", 2, 1);
        h.exec.press(text_point, Button::Left);
        let release = Input::Release {
            at: text_point,
            spot: HitSpot::Scrollbar,
            is_dragged: false,
        };
        let inputs = &h.exec.counts.inputs;
        assert!(inputs.contains(&(h.text_area("a.txt"), release)));
        h.exec.move_pointer(cell_point(h, "a.txt", 2, 4));
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(2, 1), position(2, 4)))
        );
        assert_eq!(text_top(h, "a.txt"), 0.0, "ползунок не едет");
        h.exec.release(text_point, Button::Left);
    });
}

/// Когда указатель тянут за край текста, текст прокручивается шагами и останавливается, когда
/// указатель вернулся или отпущен.
#[test]
fn text_rolls_to_the_pointer_beyond_its_edge() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.open("a.txt", false);
        let place = text_place(h, "a.txt");
        h.exec.press(cell_point(h, "a.txt", 3, 2), Button::Left);
        let point_below = Point {
            x: place.x + 100.0,
            y: place.y + place.height + 40.0,
        };
        h.exec.move_pointer(point_below);
        assert_eq!(text_top(h, "a.txt"), 0.0, "сразу не едет");
        let mut tops = vec![0.0];
        for _ in 0..5 {
            let step_time = h.exec.sleep_until().expect("шаг назначен");
            h.advance_and_wake(step_time - h.exec.now());
            tops.push(text_top(h, "a.txt"));
        }
        assert!(tops.is_sorted_by(|a, b| a < b), "{tops:?}");
        // Чем дальше указатель от края, тем быстрее прокрутка.
        let slow_step = tops[5] - tops[4];
        h.exec.move_pointer(Point {
            y: 2000.0,
            ..point_below
        });
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert!(text_top(h, "a.txt") - tops[5] > slow_step);
        // Даже после долгого промежутка один шаг не больше, чем за `AUTOSCROLL_MAX_STEP`.
        let top_before_pause = text_top(h, "a.txt");
        h.wait(2000);
        assert!(
            text_top(h, "a.txt") - top_before_pause
                <= 300.0 * AUTOSCROLL_MAX_STEP.as_secs_f64() + 1e-6
        );
        // Движение указателя за краем не мешает прокрутке.
        let top_before_moves = text_top(h, "a.txt");
        for x in 0..10 {
            h.exec.move_pointer(Point {
                x: point_below.x + f64::from(x),
                ..point_below
            });
            h.wait(10);
        }
        assert!(text_top(h, "a.txt") > top_before_moves);

        h.exec.move_pointer(cell_point(h, "a.txt", 3, 8));
        let stopped_top = text_top(h, "a.txt");
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert_eq!(text_top(h, "a.txt"), stopped_top);
        h.exec.move_pointer(point_below);
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        h.exec.release(point_below, Button::Left);
        let stopped_top = text_top(h, "a.txt");
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert_eq!(text_top(h, "a.txt"), stopped_top);
        // Выделение кончается у места отпускания - в последнем видимом ряду.
        let (_, end) = selection(h, "a.txt").unwrap();
        let rows = &h.see::<Viewport>(&h.path("a.txt")).unwrap().rows;
        let last_row = rows.iter().rfind(|row| f64::from(row.top) < place.height);
        assert_eq!(end.line, last_row.unwrap().line);
    });
}

#[test]
fn text_rolls_sideways_to_the_end_of_the_longest_line() {
    in_both_orders(&[("a.txt", &"ш".repeat(300))], |h| {
        h.open("a.txt", false);
        let place = text_place(h, "a.txt");
        let left = |h: &Harness| h.see::<Viewport>(&h.path("a.txt")).unwrap().left;
        h.exec.press(cell_point(h, "a.txt", 0, 2), Button::Left);
        let y = place.y + 5.0;
        h.exec.move_pointer(Point {
            x: place.x + place.width + 50.0,
            y,
        });
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        let first_left = left(h);
        assert!(first_left > 0.0);
        for _ in 0..400 {
            h.advance_and_wake(AUTOSCROLL_INTERVAL);
        }
        let last_left = left(h);
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert!(last_left > first_left && left(h) == last_left);
        assert_eq!(h.caret_position("a.txt").column, 300);
        // Указатель левее первого столбца прокручивает текст назад.
        h.exec.move_pointer(Point {
            x: place.x + 1.0,
            y,
        });
        h.advance_and_wake(AUTOSCROLL_INTERVAL);
        assert!(left(h) < last_left);
        h.exec.release(Point { x: place.x, y }, Button::Left);
    });
}

/// Полоса прокрутки справа и значки сворачивания слева не мешают прокрутке вбок во время выделения.
#[test]
fn text_rolls_sideways_under_the_bar_and_the_signs() {
    let text = format!("{}\n", "ш".repeat(200)).repeat(100);
    in_both_orders(&[("a.txt", &text)], |h| {
        h.open("a.txt", false);
        let (path, place) = (h.path("a.txt"), text_place(h, "a.txt"));
        let decorations = TextDecorations {
            foldable: Arc::new(vec![(0, 5)]),
            ..TextDecorations::default()
        };
        h.exec
            .send(ObserverProbeMsg::Decorate(path, Box::new(decorations)));
        let left = |h: &Harness| h.see::<Viewport>(&h.path("a.txt")).unwrap().left;
        h.exec.move_pointer(cell_point(h, "a.txt", 0, 2));
        h.exec.press(cell_point(h, "a.txt", 0, 2), Button::Left);
        let y = place.y + 5.0;
        h.exec.move_pointer(Point {
            x: place.x + place.width - 2.0,
            y,
        });
        for _ in 0..250 {
            h.advance_and_wake(AUTOSCROLL_INTERVAL);
        }
        assert!(left(h) > 40.0);
        for x in 45..85 {
            let previous_left = left(h);
            h.exec.move_pointer(Point {
                x: place.x + f64::from(x),
                y,
            });
            h.advance_and_wake(AUTOSCROLL_INTERVAL);
            assert!(left(h) < previous_left, "{x}");
        }
        // Кнопка отпущена над полосой прокрутки, и теперь указатель принадлежит ей.
        let bar_point = Point {
            x: place.x + place.width - 2.0,
            y,
        };
        h.exec.move_pointer(bar_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.exec.release(bar_point, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
    });
}

/// Компонент запаниковал посреди перетаскивания: оно прерывается, а следующее нажатие работает как
/// обычно.
#[test]
fn drag_ends_with_the_panic_of_its_owner() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.press(cell_point(h, "a.txt", 0, 2), Button::Left);
        h.panic_at(ComponentId::Texts, ComponentCall::Input, 0);
        h.exec.move_pointer(cell_point(h, "a.txt", 0, 5));
        h.assert_panicked();
        h.settle();
        h.exec.move_pointer(cell_point(h, "a.txt", 1, 5));
        assert_eq!(selection(h, "a.txt"), None);
        h.exec.release(cell_point(h, "a.txt", 1, 5), Button::Left);

        h.exec.press(cell_point(h, "a.txt", 0, 1), Button::Left);
        h.exec.move_pointer(cell_point(h, "a.txt", 0, 3));
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(0, 1), position(0, 3)))
        );
        h.exec.release(cell_point(h, "a.txt", 0, 3), Button::Left);
    });
}

/// Паника другого компонента перетаскивание не прерывает.
#[test]
fn drag_outlives_the_panic_of_another() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.press(cell_point(h, "a.txt", 0, 2), Button::Left);
        h.exec.panic_component(ComponentId::Hints);
        h.exec.move_pointer(cell_point(h, "a.txt", 0, 5));
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(0, 2), position(0, 5)))
        );
        h.exec.release(cell_point(h, "a.txt", 0, 5), Button::Left);
    });
}

/// Посреди выделения показали другой файл: выделение прерывается и не продолжается, когда вернулся
/// прежний.
#[test]
fn drag_ends_when_its_text_leaves_the_screen() {
    in_both_orders(FILES, |h| {
        h.open("b.txt", false);
        h.open("a.txt", false);
        h.exec.press(cell_point(h, "a.txt", 0, 2), Button::Left);
        h.key("Ctrl+Tab");
        h.exec.move_pointer(cell_point(h, "b.txt", 0, 1));
        assert_eq!(selection(h, "b.txt"), None);
        h.key("Ctrl+Tab");
        h.exec.move_pointer(cell_point(h, "a.txt", 0, 5));
        assert_eq!(selection(h, "a.txt"), None);
        h.exec.release(cell_point(h, "a.txt", 0, 5), Button::Left);
    });
}

/// Забирает события перетаскивания, которые получила область дерева.
fn take_drag_inputs(h: &mut Harness) -> Vec<Input> {
    let inputs = std::mem::take(&mut h.exec.counts.inputs);
    let is_drag_input = |input: &Input| {
        matches!(
            input,
            Input::Drag { .. } | Input::Release { .. } | Input::Cancel(_)
        )
    };

    inputs
        .into_iter()
        .filter(|(area, _)| *area == TREE)
        .map(|(_, it)| it)
        .filter(is_drag_input)
        .collect()
}

/// Перетаскивание начинается, когда указатель ушёл дальше порога; Esc и уход из окна его отменяют.
#[test]
fn dragged_thing_starts_beyond_the_threshold_and_is_cancelled() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(ObserverProbeMsg::Tree);
        let start = Point { x: 720.0, y: 350.0 };
        let shifted_point = |x| Point {
            x: 720.0 + x,
            ..start
        };
        let spot = HitSpot::Row(0);
        let drag_input = |at| Input::Drag {
            at,
            spot,
            autoscroll_seconds: None,
        };
        h.exec.move_pointer(start);
        h.exec.press(start, Button::Left);
        h.exec.move_pointer(shifted_point(DRAG_THRESHOLD));
        assert_eq!(take_drag_inputs(h), []);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.exec.move_pointer(shifted_point(DRAG_THRESHOLD + 1.0));
        h.exec.move_pointer(shifted_point(1.0));
        assert_eq!(
            take_drag_inputs(h),
            [
                drag_input(shifted_point(DRAG_THRESHOLD + 1.0)),
                drag_input(shifted_point(1.0))
            ],
            "начавшись, идёт и назад"
        );
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        h.key("Esc");
        h.exec.move_pointer(shifted_point(20.0));
        h.exec.release(shifted_point(20.0), Button::Left);
        assert_eq!(take_drag_inputs(h), [Input::Cancel(spot)]);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);

        h.exec.press(start, Button::Left);
        h.exec.pointer_left();
        assert_eq!(take_drag_inputs(h), [Input::Cancel(spot)]);
        h.exec.press(start, Button::Left);
        h.exec.release(start, Button::Left);
        let is_dragged = false;
        assert_eq!(
            take_drag_inputs(h),
            [Input::Release {
                at: start,
                spot,
                is_dragged
            }],
            "щелчок"
        );
    });
}

/// Порог перетаскивания растёт с масштабом окна.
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
        assert_eq!(take_drag_inputs(h), []);
        h.exec.move_pointer(Point { x: 731.0, y: 350.0 });
        assert_eq!(take_drag_inputs(h).len(), 1);
        h.exec.pointer_left();
    });
}

#[test]
fn clicks_in_one_place_select_the_word_then_the_line() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let point = cell_point(h, "a.txt", 1, 5);
        h.exec.move_pointer(point);
        h.click_times(point, Button::Left, 1);
        assert_eq!(selection(h, "a.txt"), None);
        // Небольшой сдвиг в пределах той же буквы не прерывает счёт щелчков.
        h.click_times(
            Point {
                x: point.x + 1.0,
                ..point
            },
            Button::Left,
            1,
        );
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(1, 4), position(1, 7)))
        );
        h.click_times(point, Button::Left, 1);
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(1, 0), position(1, 11)))
        );
        h.click_times(point, Button::Left, 1);
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(1, 0), position(1, 11)))
        );
    });
}

#[test]
fn clicks_are_counted_anew_after_a_pause_a_move_and_a_key() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let (point, other_point) = (cell_point(h, "a.txt", 1, 5), cell_point(h, "a.txt", 0, 2));
        let resets: [&dyn Fn(&mut Harness); 3] = [
            &|h| h.advance_and_wake(DOUBLE_CLICK_TIME),
            &|h| h.click_times(other_point, Button::Left, 1),
            &|h| h.key("Esc"),
        ];
        for reset in resets {
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.click_times(point, Button::Left, 1);
            reset(h);
            h.click_times(point, Button::Left, 1);
            assert_eq!(selection(h, "a.txt"), None);
        }
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(point, Button::Left, 1);
        h.advance_and_wake(DOUBLE_CLICK_TIME - Duration::from_millis(1));
        h.click_times(point, Button::Left, 1);
        assert!(selection(h, "a.txt").is_some());
    });
}

/// Двойной щелчок выделяет слово, в какую бы часть широкой буквы ни попал указатель.
#[test]
fn double_click_on_the_last_quarter_of_a_wide_letter() {
    in_both_orders(&[("a.txt", "a漢 b\n")], |h| {
        h.open("a.txt", false);
        let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        let letter_edges = [1, 2].map(|column| viewport.rows[0].char_edge(column));
        let (gutter, place) = (viewport.grid.gutter, text_place(h, "a.txt"));
        let letter_width = letter_edges[1] - letter_edges[0];
        for part in [0.1, 0.5, 0.95] {
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            let point = Point {
                x: place.x + f64::from(gutter + letter_edges[0] + letter_width * part),
                y: place.y + 5.0,
            };
            h.click_times(point, Button::Left, 2);
            assert_eq!(
                selection(h, "a.txt"),
                Some((position(0, 0), position(0, 2))),
                "{part}"
            );
        }
    });
}

#[test]
fn modifiers_change_what_a_press_in_the_text_does() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.click_times(cell_point(h, "a.txt", 0, 2), Button::Left, 1);
        h.hold("Shift");
        h.click_times(cell_point(h, "a.txt", 0, 5), Button::Left, 1);
        assert_eq!(
            selection(h, "a.txt"),
            Some((position(0, 2), position(0, 5)))
        );
        h.hold("Alt");
        let caret_count = |h: &Harness| h.see::<Caret>(&h.path("a.txt")).unwrap().carets.len();
        h.exec.press(cell_point(h, "a.txt", 1, 1), Button::Left);
        assert_eq!(caret_count(h), 2);
        // Курсор, добавленный с Alt, не выделяет при движении указателя.
        h.exec.move_pointer(cell_point(h, "a.txt", 1, 4));
        assert_eq!(caret_count(h), 2);
        assert_eq!(selection(h, "a.txt"), None);
        h.exec.release(cell_point(h, "a.txt", 1, 4), Button::Left);
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(cell_point(h, "a.txt", 1, 1), Button::Left, 1);
        assert_eq!(caret_count(h), 1, "тот же курсор убран");
        h.hold("Ctrl");
        h.exec.press(cell_point(h, "a.txt", 2, 1), Button::Left);
        h.exec.move_pointer(cell_point(h, "a.txt", 2, 4));
        assert_eq!(
            (h.caret_position("a.txt"), selection(h, "a.txt")),
            (position(2, 1), None)
        );
        h.exec.release(cell_point(h, "a.txt", 2, 4), Button::Left);
    });
}

/// Ползунок следует за указателем, а полоса прокрутки не исчезает, пока указатель над ней.
#[test]
fn thumb_is_dragged_and_the_bar_stays_under_the_pointer() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        // Без фокуса курсор не мигает: все сроки и кадры - прокрутки и полосы.
        h.focus_window(false);
        h.open("a.txt", false);
        h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE);
        let place = text_place(h, "a.txt");
        let bar_point = |offset: f64| Point {
            x: place.x + place.width - 7.0,
            y: place.y + offset,
        };
        let frame_count = |h: &Harness| h.exec.frame_count();
        let initial_count = frame_count(h);
        h.exec.move_pointer(bar_point(5.0));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert!(frame_count(h) > initial_count, "полоса показалась");
        let visible_count = frame_count(h);
        h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE);
        assert_eq!(
            (frame_count(h), h.exec.sleep_until()),
            (visible_count, None),
            "и стоит"
        );
        let initial_caret = h.caret_position("a.txt");
        h.exec.press(bar_point(5.0), Button::Left);
        assert_eq!(text_top(h, "a.txt"), 0.0, "взят - стоит");
        h.exec.move_pointer(bar_point(105.0));
        let dragged_top = text_top(h, "a.txt");
        assert!(dragged_top > 0.0);
        // Ползунок следует за указателем, даже если тот ушёл в сторону от полосы.
        h.exec.move_pointer(Point {
            x: 10.0,
            ..bar_point(1e4)
        });
        // Последний из 201 ряда стоит у нижнего края.
        let last_top = 201.0 - (place.height / ROW_HEIGHT).floor();
        assert_eq!(text_top(h, "a.txt"), last_top);
        h.exec.release(bar_point(1e4), Button::Left);
        h.exec.move_pointer(bar_point(5.0));
        assert_eq!(
            (text_top(h, "a.txt"), h.caret_position("a.txt")),
            (last_top, initial_caret)
        );
        // Когда указатель ушёл, полоса исчезает, как после прокрутки.
        h.exec.move_pointer(cell_point(h, "a.txt", 0, 3));
        assert!(h.exec.sleep_until().is_some());
        h.wait(3000);
        assert_eq!(h.exec.sleep_until(), None);
    });
}

/// Отпущенный ползунок берут заново за другое место: текст стоит.
#[test]
fn released_thumb_is_taken_anew_by_another_place() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.open("a.txt", false);
        let place = text_place(h, "a.txt");
        for offset in [3.0, 12.0] {
            let at = Point {
                x: place.x + place.width - 7.0,
                y: place.y + offset,
            };
            h.exec.press(at, Button::Left);
            h.exec.move_pointer(at);
            h.exec.release(at, Button::Left);
            assert_eq!(text_top(h, "a.txt"), 0.0, "{offset}");
        }
    });
}

/// Над значком сворачивания указатель - рука, а нажатие сворачивает строки и не меняет выделения.
#[test]
fn fold_sign_is_hovered_and_folds_by_a_press() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let decorations = TextDecorations {
            foldable: Arc::new(vec![(0, 1)]),
            ..TextDecorations::default()
        };
        h.exec.send(ObserverProbeMsg::Decorate(
            path.clone(),
            Box::new(decorations),
        ));
        h.click_times(cell_point(h, "a.txt", 2, 1), Button::Left, 1);
        let area = h.text_area("a.txt");
        let icon_point = |h: &Harness, row: f64| {
            let (place, grid) = (
                text_place(h, "a.txt"),
                h.see::<Viewport>(&path).unwrap().grid,
            );

            Point {
                x: place.x + f64::from(grid.gutter - TEXT_PAD - FOLD / 2.0),
                y: place.y + (row + 0.5) * grid.line as f64,
            }
        };
        h.exec.move_pointer(icon_point(h, 0.0));
        assert_eq!(h.exec.views().hovered_spot(&area), Some(HitSpot::Fold(0)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.exec.move_pointer(icon_point(h, 1.0));
        assert_eq!(
            h.exec.views().hovered_spot(&area),
            Some(HitSpot::Text),
            "знака нет"
        );
        let row_count = |h: &Harness| h.see::<Viewport>(&path).unwrap().rows.len();
        let initial_count = row_count(h);
        h.click_times(icon_point(h, 0.0), Button::Left, 1);
        assert_eq!(row_count(h), initial_count - 1);
        assert_eq!(h.caret_position("a.txt"), position(2, 1));
        // Нажатие на подпись свёрнутых строк раскрывает их.
        let folded_label = cell_point(h, "a.txt", 0, 4);
        h.exec.move_pointer(folded_label);
        assert_eq!(
            h.exec.views().hovered_spot(&area),
            Some(HitSpot::FoldedLines(0))
        );
        h.click_times(folded_label, Button::Left, 1);
        assert_eq!(row_count(h), initial_count);
    });
}

#[test]
fn tip_of_a_sign_comes_after_a_pause() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let method_icon = |line| MethodIcon {
            line,
            to_parent: false,
            is_inherited: false,
            tooltip: format!("к методу {line}").into(),
        };
        let decorations = TextDecorations {
            method_icons: Arc::new(vec![method_icon(0), method_icon(1)]),
            ..TextDecorations::default()
        };
        h.exec.send(ObserverProbeMsg::Decorate(
            h.path("a.txt"),
            Box::new(decorations),
        ));
        let gutter = h.see::<Viewport>(&h.path("a.txt")).unwrap().grid.gutter;
        let icon_point = |h: &Harness, row| Point {
            x: text_place(h, "a.txt").x + f64::from(gutter) - 40.0,
            ..cell_point(h, "a.txt", row, 0)
        };
        let tooltip_text = |h: &Harness| {
            let tooltip = h.see::<Tooltip>(&()).unwrap().as_ref();

            tooltip.map(|tooltip| match &tooltip.text {
                TooltipText::Text(text) => text.to_string(),
                TooltipText::Button { name, .. } => (*name).to_owned(),
                TooltipText::Card(card) => card.title.1.clone(),
            })
        };
        let tooltip_area = AreaKey::new(ComponentId::Layout, AreaId::Tooltip);
        h.exec.move_pointer(icon_point(h, 0));
        assert_eq!(tooltip_text(h), None);
        let deadline = h.exec.sleep_until().expect("подсказка назначена");
        assert_eq!(deadline - h.exec.now(), TOOLTIP_DELAY);
        h.advance_and_wake(TOOLTIP_DELAY - Duration::from_millis(1));
        assert!(!h.is_visible(&tooltip_area));
        h.wait(1);
        assert_eq!(tooltip_text(h), Some("к методу 0".into()));
        let texts: Vec<String> = h
            .rows(&tooltip_area)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert!(texts.contains(&"к методу 0".into()), "{texts:?}");
        // Подсказка не перехватывает указатель, а у соседнего значка показывается без паузы.
        h.exec.move_pointer(icon_point(h, 1));
        assert_eq!(tooltip_text(h), Some("к методу 1".into()));
        h.exec.move_pointer(cell_point(h, "a.txt", 0, 3));
        assert_eq!(tooltip_text(h), None);
        h.advance_and_wake(TOOLTIP_DELAY);
        h.exec.move_pointer(icon_point(h, 0));
        assert_eq!(tooltip_text(h), None, "пауза - заново");
    });
}

#[test]
fn border_of_the_files_panel_is_dragged_within_its_limits() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let panel_width = |h: &Harness| *h.see::<FilesPanelWidth>(&()).unwrap();
        let editor_left = |h: &Harness| place_of(&h.exec, &EDITOR).unwrap().x;
        let default_width = panel_width(h);
        let divider = Point {
            x: editor_left(h) - 3.0,
            y: 200.0,
        };
        h.exec.move_pointer(divider);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::EwResize);
        assert_eq!(
            h.exec.views().hovered_spot(&PANE_CORNERS),
            Some(HitSpot::PanelDivider)
        );
        h.exec.press(divider, Button::Left);
        assert_eq!(panel_width(h), default_width, "нажатие не двигает");
        h.exec.move_pointer(Point { x: 209.0, y: 400.0 });
        assert_eq!((panel_width(h), editor_left(h)), (200.0, 212.0));
        h.exec.move_pointer(Point { x: 1.0, ..divider });
        assert_eq!(panel_width(h), MIN_PANEL_WIDTH);
        h.exec.move_pointer(Point {
            x: 790.0,
            ..divider
        });
        assert_eq!(panel_width(h), WIDTH as f32 / 2.0);
        h.exec.release(
            Point {
                x: 790.0,
                ..divider
            },
            Button::Left,
        );
        let moved_divider = Point {
            x: editor_left(h) - 3.0,
            ..divider
        };
        h.exec.panic_component(ComponentId::Layout);
        assert_eq!(
            panel_width(h),
            WIDTH as f32 / 2.0,
            "ширина переживает сброс"
        );
        h.click_times(moved_divider, Button::Left, 2);
        assert_eq!(panel_width(h), default_width, "двойной щелчок");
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
            let point = Point {
                x,
                y: TITLE_BUTTON_Y,
            };
            let frame_count = h.exec.frame_count();
            h.exec.move_pointer(point);
            assert!(h.exec.frame_count() > frame_count, "подсвечена");
            assert_eq!(h.exec.views().hovered_spot(&WINDOW_BACKGROUND), Some(spot));
            h.click_times(point, Button::Left, 1);
            assert_eq!(h.exec.take_window_ops(), [op]);
        }
    });
}

#[test]
fn window_edges_resize_it_unless_it_is_maximized() {
    use ResizeDirection::*;
    in_both_orders(FILES, |h| {
        let border = f64::from(crate::widget::floating::RESIZE_BORDER_WIDTH);
        let (right, bottom) = (WIDTH - 1.0, HEIGHT - 1.0);
        for (x, y, direction) in [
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
            assert_eq!(h.exec.cursor_icon(), CursorIcon::from(direction));
            h.click_times(Point { x, y }, Button::Left, 1);
            assert_eq!(h.exec.take_window_ops(), [WindowOp::DragResize(direction)]);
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
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.open("a.txt", false);
        let code_size = |h: &Harness| (h.exec.views().style().scale.code * FONT_SIZE).round();
        let point = cell_point(h, "a.txt", 1, 1);
        h.exec.move_pointer(point);
        h.hold("Ctrl");
        h.wheel(point, -1.0);
        assert_eq!(code_size(h), FONT_SIZE + 1.0, "от себя - крупнее");
        h.wheel(point, 2.0);
        assert_eq!(code_size(h), FONT_SIZE, "один шаг на событие");
        assert_eq!(text_top(h, "a.txt"), 0.0);
        h.hold("");
        h.exec.pinch(0.05, TouchPhase::Moved);
        assert_eq!(code_size(h), FONT_SIZE);
        h.exec.pinch(0.12, TouchPhase::Moved);
        assert_eq!(code_size(h), FONT_SIZE + 2.0);
        h.key("Ctrl+0");
        assert_eq!(code_size(h), FONT_SIZE);
        // Жест масштаба над заголовком и всем, что само не прокручивается, тоже меняет размер кода.
        h.exec.move_pointer(Point {
            x: 300.0,
            y: TITLE_BUTTON_Y,
        });
        h.exec.pinch(0.5, TouchPhase::Moved);
        assert_eq!(code_size(h), FONT_SIZE + 6.0);
        for _ in 0..40 {
            h.exec.move_pointer(point);
            h.exec.pinch(PINCH_STEP, TouchPhase::Moved);
        }
        assert_eq!(code_size(h), *FONT_SIZES.end(), "предел");
        h.tell(Tone::Plain, "сказано");
        h.exec.pinch(PINCH_STEP, TouchPhase::Moved);
        assert_eq!(h.notice().unwrap().0, "сказано", "менять нечего");
    });
}

/// Колесо прокручивает текст под указателем, а фокус остаётся у своего.
#[test]
fn wheel_over_the_other_side_rolls_it_and_keeps_the_keys() {
    in_both_orders(&[("a.txt", &long_text()), ("b.txt", &long_text())], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        let focus = h.focus();
        assert_eq!(focus, h.text_area("b.txt"));
        h.wheel(cell_point(h, "a.txt", 1, 1), 1.0);
        assert!(text_top(h, "a.txt") > 0.0);
        assert_eq!((text_top(h, "b.txt"), h.focus()), (0.0, focus));
    });
}

#[test]
fn wheel_with_shift_goes_sideways() {
    in_both_orders(
        &[("a.txt", &format!("{}\n{}", "ш".repeat(300), long_text()))],
        |h| {
            h.open("a.txt", false);
            let point = cell_point(h, "a.txt", 1, 1);
            h.hold("Shift");
            h.wheel(point, 2.0);
            let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
            assert_eq!((viewport.top, viewport.left), (0.0, 6.0));
            let delta = MouseScrollDelta::PixelDelta((0.0, -60.0).into());
            h.exec.wheel(point, delta, TouchPhase::Moved);
            assert!(text_top(h, "a.txt") > 0.0, "пальцы - как без Shift");
        },
    );
}

/// Кнопка меню закрывает только своё меню, а при чужом открывает своё.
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

/// Значки сворачивания у текста без фокуса не подсвечиваются, но первое же нажатие отдаёт ему фокус
/// и сворачивает строки.
#[test]
fn fold_sign_of_the_other_side_folds_by_the_first_press() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.key("Ctrl+1");
        let path = h.path("a.txt");
        let decorations = TextDecorations {
            foldable: Arc::new(vec![(0, 1)]),
            ..TextDecorations::default()
        };
        h.exec.send(ObserverProbeMsg::Decorate(
            path.clone(),
            Box::new(decorations),
        ));
        h.key("Ctrl+2");
        assert_eq!(h.focus(), h.text_area("b.txt"));
        let (place, grid) = (
            text_place(h, "a.txt"),
            h.see::<Viewport>(&path).unwrap().grid,
        );
        let icon_point = Point {
            x: place.x + f64::from(grid.gutter) - 14.0,
            y: place.y + 5.0,
        };
        h.exec.move_pointer(icon_point);
        assert_eq!(
            h.exec.views().hovered_spot(&h.text_area("a.txt")),
            Some(HitSpot::Text)
        );
        let row_count = h.see::<Viewport>(&path).unwrap().rows.len();
        h.click_times(icon_point, Button::Left, 1);
        assert_eq!(h.focus(), h.text_area("a.txt"));
        assert_eq!(h.see::<Viewport>(&path).unwrap().rows.len(), row_count - 1);
        assert_eq!(selection(h, "a.txt"), None);
    });
}

/// Кнопки мыши "назад" и "вперёд" дают команду области с фокусом, где бы ни был указатель.
#[test]
fn back_and_forward_of_the_mouse_are_acts() {
    use pepe_ui::keys::KeyAction;

    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(ObserverProbeMsg::Tree);
        h.click_times(Point { x: 720.0, y: 350.0 }, Button::Left, 1);
        let point = cell_point(h, "a.txt", 0, 2);
        for (button, action) in [
            (Button::Back, KeyAction::NavBack),
            (Button::Forward, KeyAction::NavForward),
        ] {
            let action_input = (TREE, Input::Action(action, HitSpot::Unnamed));
            h.exec.counts.inputs.clear();
            h.exec.press(point, button);
            assert!(h.exec.counts.inputs.contains(&action_input), "{action:?}");
        }
    });
}

/// Нажатие в заголовке закрывает меню и начинает перенос окна.
#[test]
fn press_in_the_title_closes_the_menu_and_moves_the_window() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.click_times(cell_point(h, "a.txt", 0, 2), Button::Right, 1);
        let is_menu_open = |h: &Harness| h.popup(AreaId::Menu);
        assert!(is_menu_open(h));
        h.click_times(Point { x: 600.0, y: 15.0 }, Button::Left, 1);
        assert!(!is_menu_open(h));
        assert_eq!(h.exec.take_window_ops(), [WindowOp::DragMove]);
    });
}

/// Средняя кнопка и кнопки "назад" и "вперёд" не закрывают меню и не меняют курсор и выделение.
#[test]
fn other_buttons_leave_the_text_alone() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.menu_at_caret("a.txt");
        let point = cell_point(h, "a.txt", 2, 2);
        for button in [Button::Middle, Button::Back, Button::Forward] {
            h.click_times(point, button, 2);
        }
        assert!(h.popup(AreaId::Menu));
        assert_eq!(
            (h.caret_position("a.txt"), selection(h, "a.txt")),
            (position(0, 0), None)
        );
    });
}

fn refusals(h: &Harness) -> Vec<UiText> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |log| log.refused.clone())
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
        assert_eq!(refusals(h), [UiText::EditInFiles]);
        assert_eq!(h.text("a.txt"), FILES[0].1);
        // Сочетания всего окна работают и отсюда.
        h.key("Ctrl+F");
        assert_ne!(h.focus(), TREE);
    });
}

/// Пока файл открывается, правки показанного текста и движение курсора отклоняются с сообщением.
#[test]
fn edit_while_a_file_opens_is_refused() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.ask_open("b.txt", true);
        h.key("x");
        h.key("Ctrl+Z");
        h.key("Right");
        assert_eq!(refusals(h), [UiText::EditWhileOpening; 3]);
        assert_eq!(h.text("a.txt"), FILES[0].1);
        h.settle();
        h.key("x");
        assert_eq!(h.text("b.txt"), "xbbb\n");
        assert_eq!(refusals(h).len(), 3);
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
        assert_eq!(refusals(h), [UiText::EditNotEditable]);
    });
}

/// Удержание клавиши повторяет движение курсора, но не закрытие вкладки.
#[test]
fn held_key_repeats_only_what_may_be_repeated() {
    in_both_orders(FILES, |h| {
        h.open("b.txt", false);
        h.open("a.txt", false);
        h.key("Right");
        h.repeat("Right");
        assert_eq!(h.caret_position("a.txt"), position(0, 2));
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

/// Сочетание, которое открывает строку поиска, в ней самой её закрывает, даже если поле понимает
/// его по-своему.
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
        let text_area = h.focus();
        for key in ["Ctrl+F", "f", "o"] {
            h.key(key);
        }
        assert_ne!(h.focus(), text_area);
        h.key("Ctrl+Backspace");
        assert_eq!(h.focus(), text_area);
        assert_eq!(h.text("a.txt"), FILES[0].1);
    });
}

/// В панели без фокуса указатель над текстом текстовый, а над файлом, который не показан текстом,
/// обычный.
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
            let center = Point {
                x: place.x + place.width / 2.0,
                y: place.y + place.height / 2.0,
            };
            h.exec.move_pointer(center);
            assert_ne!(h.focus(), area, "клавиши - в своей панели");
            assert_eq!(h.exec.cursor_icon(), cursor_icon, "{name}");
        }
    });
}

/// Граница окна лежит поверх окошка, и его размер можно менять и при открытом окошке.
#[test]
fn window_edges_answer_under_a_window() {
    use ResizeDirection::*;
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+W");
        assert!(h.title().is_some(), "окошко");
        let left_edge = Point { x: 0.0, y: 300.0 };
        h.exec.move_pointer(left_edge);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::from(West));
        h.click_times(left_edge, Button::Left, 1);
        assert_eq!(h.exec.take_window_ops(), [WindowOp::DragResize(West)]);
        assert!(h.title().is_some(), "окошко на месте");
    });
}

/// Правое нажатие рядом с текстом другой панели отдаёт ей фокус и открывает меню её текста.
#[test]
fn right_press_around_the_other_text_opens_its_menu() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.key("Ctrl+1");
        assert_eq!(h.focus(), h.text_area("a.txt"));
        let place = place_of(&h.exec, &h.text_area("b.txt")).expect("место текста");
        let point_above = Point {
            x: place.x + place.width / 2.0,
            y: place.y - 2.0,
        };
        h.click_at(point_above, Button::Right);
        assert_eq!(h.focus(), h.text_area("b.txt"), "клавиши - другой панели");
        assert!(h.popup(AreaId::Menu), "меню её текста");
    });
}

/// Правое нажатие не сдвигает курсор, если есть выделение: меню действует на выделенное.
#[test]
fn right_press_keeps_the_selection() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let area = h.text_area("a.txt");
        let word_point = h.at(&area, 0, 1);
        h.click_times(word_point, Button::Left, 2);
        let initial_selection = selection(h, "a.txt");
        assert!(initial_selection.is_some());
        h.click_at(h.at(&area, 2, 2), Button::Right);
        assert_eq!(selection(h, "a.txt"), initial_selection);
    });
}

/// Меню проекта стоит у нажатой точки своей кнопки.
#[test]
fn project_menu_stands_at_the_pressed_point() {
    in_both_orders(FILES, |h| {
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        for x in [8.0, 40.0] {
            let y = TITLE_BUTTON_Y;
            h.click_at(Point { x, y }, Button::Left);
            h.settle();
            let place = place_of(&h.exec, &menu).expect("меню");
            assert!((place.x - x).abs() < 10.0, "{x}: {place:?}");
            h.key("Esc");
        }
    });
}

/// Другой компонент запаниковал, узнав о новом месте курсора, раньше, чем текст захватил указатель:
/// протяжка всё равно выделяет.
#[test]
fn panic_of_another_component_does_not_let_the_pressed_button_go() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let area = h.text_area("a.txt");
        let (from, to) = (h.at(&area, 0, 1), h.at(&area, 0, 4));
        h.panic_at(ComponentId::Hints, ComponentCall::Changed, 0);
        h.exec.press(from, Button::Left);
        h.assert_panicked();
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        let caret = h.see::<Caret>(&h.path("a.txt")).unwrap();
        assert!(caret.carets[0].has_selection());
    });
}

/// Пальцы, оторванные на ходу, продолжают прокрутку и вбок, как вниз.
#[test]
fn text_glides_sideways_after_the_fingers_are_lifted() {
    let long_line = "слово ".repeat(200);
    in_both_orders(&[("a.txt", &long_line)], |h| {
        h.open("a.txt", false);
        let point = cell_point(h, "a.txt", 0, 1);
        for _ in 0..4 {
            h.touch(point, Some((-30.0, 0.0)));
            h.advance_and_wake(Duration::from_millis(10));
        }
        assert!(!h.exec.is_animating());
        h.touch(point, None);
        assert!(h.exec.is_animating(), "движение продолжается");
        h.wait(3000);
        assert!(!h.exec.is_animating());
    });
}

/// Полный текст надписи, которая не поместилась, показывает подсказка: владелец области о ней ничего
/// не говорит.
#[test]
fn cut_label_is_told_whole_in_a_tooltip() {
    const LABEL: &str = "очень длинная подпись в узкой области";
    in_both_orders(FILES, |h| {
        let tooltip = |h: &Harness| {
            let tooltip = h.see::<Tooltip>(&()).unwrap().as_ref();

            tooltip.map(|tooltip| (tooltip.text.clone(), tooltip.anchor))
        };
        let tooltip_area = AreaKey::new(ComponentId::Layout, AreaId::Tooltip);
        h.exec.send(ObserverProbeMsg::LabeledDrawer(LABEL));
        let place = place_of(&h.exec, &DRAWER).unwrap();
        let on_label = Point {
            x: place.x + 10.0,
            y: place.y + 10.0,
        };
        h.exec.move_pointer(on_label);
        assert_eq!(tooltip(h), None);
        h.advance_and_wake(TOOLTIP_DELAY);
        let expected = Some((
            TooltipText::Text(LABEL.into()),
            Rect::new(place.x, place.y, place.width, 20.0),
        ));
        assert_eq!(tooltip(h), expected);
        let texts = h.rows(&tooltip_area).into_iter().map(|(_, text)| text);
        assert_eq!(texts.collect::<Vec<_>>(), [LABEL]);
        // Под надписью области пусто.
        h.exec.move_pointer(Point {
            y: place.y + 30.0,
            ..on_label
        });
        assert_eq!(tooltip(h), None);
        h.exec.move_pointer(on_label);
        h.advance_and_wake(TOOLTIP_DELAY);
        // Под неподвижным указателем надпись сменилась и стала видна целиком.
        h.exec.send(ObserverProbeMsg::LabeledDrawer("имя"));
        assert_eq!(tooltip(h), None);
        h.exec.send(ObserverProbeMsg::LabeledDrawer(LABEL));
        h.advance_and_wake(TOOLTIP_DELAY);
        assert_eq!(tooltip(h), expected);
    });
}
