//! Сценарии панелей, на которые разрезан редактор: прокрутка вбок колесом, тачпадом и выделением,
//! курсор, перенос строк, нажатия, списки и подсказки у курсора, поиск, предпросмотр Markdown.

use pepe_core::cells;
use pepe_lib::editor::scroll::{TOUCHPAD_SPEED, WHEEL_LINES};
use serde_json::json;

use pepe_ui::draw::Item;

use super::harness::{HEIGHT, Harness, ROW_HEIGHT, WIDTH, in_both_orders, window};
use crate::{
    completion::view::CompletionList,
    exec::{
        ComponentId,
        input::{AUTOSCROLL_INTERVAL, Button},
        place_of,
        view::{AreaId, AreaKey, Point, Rect},
    },
    preview::view::{PreviewState, preview_area},
    search::view::INPUT_LINE,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Viewport},
    },
};

/// Раскладки: сколько в них панелей и какими клавишами они получаются из одной.
const LAYOUTS: [(usize, &[&str]); 6] = [
    (1, &[]),
    (2, &[SPLIT_RIGHT]),
    (2, &[SPLIT_DOWN]),
    (3, &[SPLIT_RIGHT, "Ctrl+Alt+Shift+Left", SPLIT_DOWN]),
    (3, &[SPLIT_DOWN, "Ctrl+Alt+Shift+Up", SPLIT_RIGHT]),
    (3, &[SPLIT_DOWN, "Ctrl+Alt+Shift+Up", SPLIT_DOWN]),
];
const SPLIT_RIGHT: &str = "Ctrl+Backslash";
const SPLIT_DOWN: &str = "Ctrl+Shift+Backslash";

const TAB_WIDTH: usize = 8;
const EDITORCONFIG: (&str, &str) = (".editorconfig", "root = true\n[*]\ntab_width = 8\n");

/// Строка, в которой символов меньше, чем ячеек в самой узкой панели, а ячеек больше, чем в целом
/// окне.
fn tabbed_line() -> String {
    format!("{}конец", "\t".repeat(25))
}

fn repeated(line: &str) -> String {
    format!("{line}\n").repeat(80)
}

/// Для каждой раскладки открывает файлы `names` по одному в панели и вызывает `scenario` с именем
/// каждого показанного. Окно вдвое больше обычного в обе стороны.
fn in_every_pane(
    names: [&str; 3],
    text: &str,
    settings: impl Fn(&mut Harness),
    scenario: impl Fn(&mut Harness, &str),
) {
    let files = [
        (names[0], text),
        (names[1], text),
        (names[2], text),
        EDITORCONFIG,
    ];
    for (pane_count, keys) in LAYOUTS {
        in_both_orders(&files, |h| {
            settings(h);
            h.exec.window(window(2.0 * WIDTH, 2.0 * HEIGHT));
            for name in &names[..pane_count] {
                h.open(name, false);
            }
            for key in keys {
                h.key(key);
            }
            h.settle();
            for name in &names[..pane_count] {
                assert!(h.is_visible(&h.text_area(name)), "{name}: {}", h.splits());
                scenario(h, name);
            }
        });
    }
}

const TEXTS: [&str; 3] = ["a.txt", "b.txt", "c.txt"];

fn viewport<'a>(h: &'a Harness, name: &str) -> &'a crate::texts::view::ViewportView {
    h.see::<Viewport>(&h.path(name)).unwrap()
}

fn text_place(h: &Harness, name: &str) -> Rect {
    place_of(&h.exec, &h.text_area(name)).unwrap()
}

fn area_place(h: &Harness, component: ComponentId, area: AreaId) -> Rect {
    place_of(&h.exec, &AreaKey { component, area }).unwrap_or_default()
}

fn is_inside(inner: Rect, outer: Rect) -> bool {
    !inner.is_empty()
        && inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

/// Сколько ячеек по ширине видно в области текста `name`.
fn visible_columns(h: &Harness, name: &str) -> f64 {
    let grid = viewport(h, name).grid;

    (text_place(h, name).width - f64::from(grid.gutter)) / f64::from(grid.cell)
}

/// Проверяет, что текст `name` сдвинут вбок на `left` ячеек и нарисован с этим сдвигом;
/// `drawn_left` - где ряд нарисован без сдвига.
fn assert_left(h: &Harness, name: &str, left: f64, drawn_left: f64) {
    let actual = viewport(h, name).left;
    assert!(
        (actual - left).abs() < 0.01,
        "{name} {}: {actual} {left}",
        h.splits()
    );
    let shift = drawn_left - h.rows(&h.text_area(name))[0].0.x;
    assert!(
        (shift - left * f64::from(viewport(h, name).grid.cell)).abs() <= 1.0,
        "{name}: нарисован сдвиг {shift}"
    );
}

/// Проверяет, что у правого края области нарисован конец строки и место курсора за ним.
fn assert_line_end_shown(h: &Harness, name: &str) {
    let place = text_place(h, name);
    let (row, _) = h.rows(&h.text_area(name))[0].clone();
    let cell = f64::from(viewport(h, name).grid.cell);
    let right_gap = place.x + place.width - row.x - row.width;
    assert!(
        (right_gap - cell).abs() <= 1.0,
        "{name} {}: {right_gap}",
        h.splits()
    );
}

/// Прокручивает каждую панель вбок щелчком `click` - на `WHEEL_LINES` ячеек, а затем до упора: там
/// виден конец строки.
fn assert_wheel_moves_every_pane(click: impl Fn(&mut Harness, Point, f32)) {
    let line = tabbed_line();
    let width = cells::advance(&line, 0, TAB_WIDTH) as f64;
    in_every_pane(
        TEXTS,
        &repeated(&line),
        |_| {},
        |h, name| {
            let at = h.at(&h.text_area(name), 2, 3);
            let drawn_left = h.rows(&h.text_area(name))[0].0.x;
            click(h, at, 1.0);
            h.wait(1000);
            let max_left = width + 1.0 - visible_columns(h, name);
            assert!(max_left > WHEEL_LINES, "{name}: строка шире панели");
            assert_left(h, name, WHEEL_LINES, drawn_left);
            click(h, at, 1000.0);
            h.wait(1000);
            assert_line_end_shown(h, name);
            click(h, at, -1000.0);
            h.wait(1000);
            assert_left(h, name, 0.0, drawn_left);
        },
    );
}

#[test]
fn sideways_wheel_moves_every_pane() {
    assert_wheel_moves_every_pane(Harness::wheel_sideways);
}

#[test]
fn wheel_with_the_modifier_moves_every_pane_sideways() {
    assert_wheel_moves_every_pane(|h, at, clicks| {
        h.hold("Shift");
        h.wheel(at, clicks);
        h.hold("");
    });
}

#[test]
fn touchpad_moves_every_pane_sideways() {
    in_every_pane(
        TEXTS,
        &repeated(&tabbed_line()),
        |_| {},
        |h, name| {
            let at = h.at(&h.text_area(name), 2, 3);
            let drawn_left = h.rows(&h.text_area(name))[0].0.x;
            h.touch(at, Some((-20.0, 5.0)));
            let cell = f64::from(viewport(h, name).grid.cell);
            assert_left(h, name, 20.0 * TOUCHPAD_SPEED / cell, drawn_left);
            assert_eq!(viewport(h, name).top, 0.0);
        },
    );
}

/// Выделение мышью за правый край прокручивает строку до её конца.
#[test]
fn selection_rolls_every_pane_to_the_end_of_the_line() {
    let line = tabbed_line();
    in_every_pane(
        TEXTS,
        &repeated(&line),
        |_| {},
        |h, name| {
            let start = h.at(&h.text_area(name), 1, 0);
            let end = Point {
                x: text_place(h, name).x + text_place(h, name).width + 60.0,
                ..start
            };
            h.exec.press(start, Button::Left);
            h.exec.move_pointer(end);
            for _ in 0..60 {
                h.advance_and_wake(AUTOSCROLL_INTERVAL);
            }
            h.exec.release(end, Button::Left);
            let caret = h.see::<Caret>(&h.path(name)).unwrap();
            assert_eq!(caret.position.column, line.chars().count(), "{name}");
        },
    );
}

/// Широкие знаки и подсказки в коде занимают больше ячеек, чем символов, и таб - не единственная
/// причина мерить строку в ячейках. Самая длинная строка экрана может стоять в любом его ряду.
#[test]
fn wide_signs_and_inlays_count_in_the_width_of_the_line() {
    let wide_line = format!("коротко\n\n{}", "漢".repeat(40));
    let hinted_line = "x".repeat(50);
    let files = [
        ("a.txt", &*wide_line),
        ("b.rs", &*hinted_line),
        ("c.txt", ""),
    ];
    in_both_orders(&files, |h| {
        h.configure(|settings| settings.inlays = true);
        let label = "подсказка: ";
        h.answers(
            "textDocument/inlayHint",
            Ok(json!([{"position": {"line": 0, "character": 4}, "label": label}])),
        );
        h.open("c.txt", false);
        for name in ["a.txt", "b.rs"] {
            h.open(name, false);
            h.settle();
            let at = h.at(&h.text_area(name), 0, 3);
            h.wheel_sideways(at, 1000.0);
            h.wait(1000);
            let row = viewport(h, name).rows.last().unwrap();
            let cell = f64::from(viewport(h, name).grid.cell);
            let width = f64::from(row.char_edge(usize::MAX)) / cell;
            let max_left = (width + 1.0 - visible_columns(h, name)).max(0.0);
            assert!(max_left > 0.0, "{name}: {width}");
            assert!(
                (viewport(h, name).left - max_left).abs() < 0.1,
                "{name}: {} {max_left}",
                viewport(h, name).left
            );
        }
    });
}

/// Место курсора текста `name` в окне; `None` - его ряд не на экране.
fn caret_rect(h: &Harness, name: &str) -> Option<Rect> {
    let place = text_place(h, name);
    let position = h.see::<Caret>(&h.path(name)).unwrap().position;
    let at = viewport(h, name).find((position.line, position.column))?;

    Some(Rect::new(place.x + at.x, place.y + at.y, 1.0, ROW_HEIGHT))
}

/// Виден ли курсор целиком: в области текста, правее номеров строк.
fn is_caret_shown(h: &Harness, name: &str) -> bool {
    let place = text_place(h, name);
    let gutter = f64::from(viewport(h, name).grid.gutter);
    let columns = Rect::new(
        place.x + gutter,
        place.y,
        place.width - gutter,
        place.height,
    );

    caret_rect(h, name).is_some_and(|caret| is_inside(caret, columns))
}

/// Набор в конце длинной строки держит курсор на экране.
#[test]
fn typing_at_the_end_of_a_long_line_shows_the_caret_in_every_pane() {
    let line = "слово ".repeat(60);
    in_every_pane(
        TEXTS,
        &repeated(&line),
        |_| {},
        |h, name| {
            h.click(&h.text_area(name), 2, 1);
            h.key("End");
            for _ in 0..3 {
                h.type_in("конец");
                assert!(is_caret_shown(h, name), "{name}: {}", h.splits());
            }
            let column = h.see::<Caret>(&h.path(name)).unwrap().position.column as f64;
            let left = column + 1.0 - visible_columns(h, name);
            assert!((viewport(h, name).left - left).abs() < 0.01, "{name}");
        },
    );
}

/// Видимый курсор остаётся на экране, когда разрез отнимает у его панели место справа или снизу.
/// Текст, прокрученный от курсора, не сдвигается.
#[test]
fn split_keeps_the_visible_caret_on_the_screen() {
    let text = repeated(&"слово ".repeat(60));
    in_both_orders(&[("a.txt", &text), ("b.txt", &text)], |h| {
        for key in [SPLIT_RIGHT, SPLIT_DOWN] {
            h.open("a.txt", false);
            h.open("b.txt", false);
            let path = h.path("b.txt");
            let position = (12, 45);
            h.exec.send(TextsMsg::MoveCaret {
                path,
                at: position.into(),
                cause: JumpCause::NoHistory,
            });
            h.settle();
            assert!(is_caret_shown(h, "b.txt"));
            h.key(key);
            h.settle();
            assert!(is_caret_shown(h, "b.txt"), "{key}");
            h.close("b.txt");
            h.open("b.txt", false);
            h.key("Ctrl+Home");
            h.wheel(h.at(&h.text_area("b.txt"), 2, 3), 5.0);
            h.wait(1000);
            let top = viewport(h, "b.txt").top;
            h.key(key);
            h.settle();
            assert_eq!(viewport(h, "b.txt").top, top, "{key}");
            h.close("b.txt");
        }
    });
}

/// Смена размера окна, в отличие от разреза, текст к курсору не прокручивает.
#[test]
fn window_resize_does_not_scroll_to_the_caret() {
    let text = repeated(&"слово ".repeat(60));
    in_both_orders(&[("a.txt", &text)], |h| {
        h.open("a.txt", false);
        h.click(&h.text_area("a.txt"), 12, 45);
        h.resize(WIDTH, HEIGHT / 2.0);
        assert!(!is_caret_shown(h, "a.txt"));
        assert_eq!(viewport(h, "a.txt").top, 0.0);
        h.resize(WIDTH * 0.8, HEIGHT);
        assert_eq!(viewport(h, "a.txt").left, 0.0);
    });
}

/// Перенесённые ряды занимают ширину своей панели, и курсор в конце ряда виден.
#[test]
fn lines_wrap_by_the_width_of_their_pane() {
    in_every_pane(
        TEXTS,
        &repeated(&"x".repeat(400)),
        |h| h.configure(|settings| settings.wrap = true),
        |h, name| {
            let row = &viewport(h, name).rows[0];
            let columns = visible_columns(h, name).floor() as usize;
            assert_eq!(row.end - row.start, columns - 1, "{name}: {}", h.splits());
            h.click(&h.text_area(name), 0, 1);
            h.key("End");
            assert!(is_caret_shown(h, name), "{name}");
        },
    );
}

/// Нажатие ставит курсор на символ под указателем и в тексте, сдвинутом в обе стороны.
#[test]
fn press_hits_the_symbol_of_the_shifted_text_in_every_pane() {
    in_every_pane(
        TEXTS,
        &repeated(&"x".repeat(400)),
        |_| {},
        |h, name| {
            let area = h.text_area(name);
            let at = h.at(&area, 2, 5);
            h.wheel_sideways(at, 4.0);
            h.wheel(at, 2.0);
            h.wait(1000);
            h.click(&area, 2, 5);
            let position = h.see::<Caret>(&h.path(name)).unwrap().position;
            let shift = WHEEL_LINES as usize;
            assert_eq!(
                (position.line, position.column),
                (2 * shift + 2, 4 * shift + 5),
                "{name}: {}",
                h.splits()
            );
        },
    );
}

/// Список дополнения, меню, подсказка о слове и поиск стоят внутри своей панели, у места текста, а
/// найденное видно.
#[test]
fn popups_and_search_stay_inside_their_pane() {
    let text = repeated(&"слово alpha ".repeat(30));
    in_every_pane(
        ["a.rs", "b.rs", "c.rs"],
        &text,
        |h| h.answers("textDocument/completion", Ok(json!([{"label": "alpha"}]))),
        |h, name| {
            let (area, place) = (h.text_area(name), text_place(h, name));
            let last_row = (place.height / ROW_HEIGHT) as usize - 1;
            let is_near = |popup: Rect, caret: Rect| {
                let gap = (popup.y - caret.y - ROW_HEIGHT).max(caret.y - popup.y - popup.height);

                gap.abs() < ROW_HEIGHT
            };
            for row in [1, last_row] {
                h.click(&area, row, 1);
                h.key("End");
                h.type_in("a");
                h.settle();
                assert!(h.see::<CompletionList>(&()).is_some(), "{name} {row}");
                let caret = caret_rect(h, name).unwrap();
                let list = area_place(h, ComponentId::Completion, AreaId::Completion);
                assert!(is_inside(list, place), "{name} {row}: {list:?} {place:?}");
                assert!(is_near(list, caret), "{name} {row}: {list:?} {caret:?}");
                h.key("Esc");
                h.menu_at_caret(name);
                let menu = area_place(h, ComponentId::Popup, AreaId::Menu);
                assert!(is_inside(menu, place), "{name} {row}: {menu:?} {place:?}");
                h.key("Esc");
                h.key("Home");
                h.point(name, row, 1);
                h.settle();
                let card = area_place(h, ComponentId::Hints, AreaId::InfoPopup);
                assert!(is_inside(card, place), "{name} {row}: {card:?} {place:?}");
            }
            h.key("Ctrl+F");
            h.type_in("alpha");
            h.wait(1000);
            h.settle();
            let line = place_of(&h.exec, &INPUT_LINE).unwrap();
            assert!(is_inside(line, place), "{name}: {line:?} {place:?}");
            for _ in 0..40 {
                h.key("Enter");
                h.settle();
                let caret = h.see::<Caret>(&h.path(name)).unwrap();
                let (start, end) = caret.selection.unwrap();
                let left = viewport(h, name).left;
                assert!(
                    start.column as f64 >= left
                        && end.column as f64 + 1.0 <= left + visible_columns(h, name)
                        && caret_rect(h, name).is_some_and(|caret| is_inside(caret, place)),
                    "{name}: найденное {start:?} за краем, сдвиг {left}"
                );
            }
            h.key("Esc");
        },
    );
}

/// Широкий блок предпросмотра сдвигается вбок колесом, колесом с модификатором и пальцами, в какой
/// бы панели Markdown ни показали, и до самого конца.
#[test]
fn preview_block_moves_sideways_in_every_pane() {
    let code = "aaaa bbbb ".repeat(60);
    in_every_pane(
        ["a.md", "b.md", "c.md"],
        &format!("```\n{code}\n```\n"),
        |_| {},
        |h, name| {
            h.click(&h.text_area(name), 0, 0);
            h.settle();
            let area = preview_area(h.path(name));
            let row_place = |h: &Harness| {
                let rows = h.rows(&area);
                let row = rows.iter().find(|(_, text)| text.starts_with("aaaa"));

                row.expect("код нарисован").0
            };
            let (row, place) = (row_place(h), place_of(&h.exec, &area).unwrap());
            let at = Point {
                x: place.x + place.width / 2.0,
                y: row.y + row.height / 2.0,
            };
            let shift = |h: &Harness| {
                let state = h.see::<PreviewState>(&h.path(name)).unwrap();

                state.wide_block_shifts.first().map_or(0.0, |it| it.1)
            };
            let notch_shift = WHEEL_LINES * row.width / code.trim_end().len() as f64;
            h.wheel_sideways(at, 1.0);
            h.wait(1000);
            assert!((shift(h) - notch_shift).abs() < 0.5, "{name}: {}", shift(h));
            h.hold("Shift");
            h.wheel(at, 1.0);
            h.hold("");
            h.wait(1000);
            assert!(
                (shift(h) - 2.0 * notch_shift).abs() < 1.0,
                "{name}: {}",
                shift(h)
            );
            h.touch(at, Some((-20.0, 5.0)));
            let touch_shift = 2.0 * notch_shift + 20.0 * TOUCHPAD_SPEED;
            assert!((shift(h) - touch_shift).abs() < 1.0, "{name}: {}", shift(h));
            h.wheel_sideways(at, 1000.0);
            h.wait(5000);
            let end = row_place(h).x + row.width;
            // Место блока - самая узкая обрезка: справа и слева от него ещё поля документа.
            let items = h.exec.drawn(&area).flat_map(|list| list.items());
            let clips = items.filter_map(|item| match item {
                Item::BeginClip(clip, _) => Some(clip),
                _ => None,
            });
            let block = clips.min_by_key(|clip| clip.width).expect("блок обрезан");
            let left_padding = row.x - place.x - block.left as f64;
            let right_padding = place.x + (block.left + block.width) as f64 - end;
            let cell = row.width / code.trim_end().len() as f64;
            assert!(
                (right_padding - left_padding).abs() < cell,
                "{name}: поле блока слева {left_padding}, за концом строки {right_padding}"
            );
        },
    );
}
