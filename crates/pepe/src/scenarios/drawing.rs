//! Кадр окна: что нарисовано в заголовке, панелях, тексте, у курсора и у полосы прокрутки, и что
//! лишних кадров нет.

use std::time::Duration;

use pepe_core::diff::LineChange;
use pepe_lib::editor::{
    blink::BLINK_INTERVAL,
    scroll::{BAR_FADE, BAR_VISIBLE_TIME},
};
use pepe_ui::{
    draw::{Item, TextDecorations, blend, code::CHANGE_MARK_ALPHA},
    picture::Picture,
    theme::Theme,
};

use super::{
    harness::{HEIGHT, Harness, WIDTH, in_both_orders, window},
    probes::ObserverProbeMsg,
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon},
        place_of,
        view::{Point, WindowView},
    },
    layout::msg::LayoutMsg,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::Viewport,
    },
};

const SIZE: (usize, usize) = (900, 600);

fn long_text() -> String {
    (0..200)
        .map(|line| format!("строка {line} {}\n", "длинная ".repeat(line % 30)))
        .collect()
}

fn window_view(scale: f64) -> WindowView {
    WindowView {
        scale,
        maximized: scale == 1.5,
        ..window(SIZE.0 as f64, SIZE.1 as f64)
    }
}

/// Без фокуса курсор не мигает.
fn unfocused(scale: f64) -> WindowView {
    WindowView {
        focused: false,
        ..window_view(scale)
    }
}

fn render_frame(h: &mut Harness) -> Vec<u32> {
    let mut pixels = vec![0; SIZE.0 * SIZE.1];
    h.exec.raster(&mut pixels, SIZE);

    pixels
}

fn favicon_picture() -> Picture {
    let pixels = (0..64 * 64u32).map(|index| ((index % 256) << 24) | (index * 977 % 0xff_ffff));

    Picture {
        width: 64,
        height: 64,
        pixels: pixels.collect(),
        frames: Vec::new(),
    }
}

#[test]
fn animation_is_drawn_between_its_ends() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.exec.window(window_view(1.0));
        h.open("a.txt", false);
        let first_frame = render_frame(h);
        let point = h.at(&h.text_area("a.txt"), 3, 3);
        h.wheel(point, 9.0);
        h.wait(40);
        let middle_frame = render_frame(h);
        h.wait(600);
        assert!(middle_frame != first_frame && middle_frame != render_frame(h));
    });
}

#[test]
fn caret_blinks_only_in_a_focused_window() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.exec.window(unfocused(1.0));
        h.open("a.txt", false);
        h.click(&h.text_area("a.txt"), 6, 0);
        h.wait(3000);
        let frame_count = h.exec.frame_count();
        let visible_caret_frame = render_frame(h);
        h.wait(3000);
        assert_eq!(h.exec.frame_count(), frame_count, "без фокуса кадров нет");
        assert_eq!(h.exec.sleep_until(), None);
        assert!(render_frame(h) == visible_caret_frame);

        h.exec.window(window_view(1.0));
        let focused_at = h.exec.now();
        assert_eq!(h.exec.sleep_until(), Some(focused_at + BLINK_INTERVAL));
        assert!(render_frame(h) == visible_caret_frame);
        let frame_count = h.exec.frame_count();
        h.advance_and_wake(BLINK_INTERVAL);
        assert!(render_frame(h) != visible_caret_frame, "погас");
        h.advance_and_wake(BLINK_INTERVAL);
        assert!(render_frame(h) == visible_caret_frame, "виден");
        assert_eq!(
            h.exec.frame_count(),
            frame_count + 2,
            "по кадру на смену фазы"
        );
        // После нажатия клавиши мигание начинается заново.
        h.advance_and_wake(BLINK_INTERVAL * 3 / 2);
        h.key("Right");
        let moved_caret_frame = render_frame(h);
        h.advance_and_wake(BLINK_INTERVAL - Duration::from_millis(1));
        assert!(render_frame(h) == moved_caret_frame);
        h.advance_and_wake(Duration::from_millis(1));
        assert!(render_frame(h) != moved_caret_frame);
        // Пока текст плавно прокручивается, курсор не мигает; мигание начинается, когда прокрутка
        // остановилась.
        let point = h.at(&h.text_area("a.txt"), 0, 0);
        h.wheel(point, 1.0);
        let animation_end = h
            .see::<Viewport>(&h.path("a.txt"))
            .unwrap()
            .vertical_animation
            .unwrap()
            .end();
        let animation_left = animation_end - h.exec.now();
        h.advance_and_wake(animation_left + BLINK_INTERVAL - Duration::from_millis(1));
        assert_eq!(caret_counts(h, "a.txt"), [1]);
        h.advance_and_wake(Duration::from_millis(1));
        assert_eq!(caret_counts(h, "a.txt"), [0]);
    });
}

/// Сколько курсоров нарисовано в каждой области, где показан текст `name`.
fn caret_counts(h: &Harness, name: &str) -> Vec<usize> {
    let area = h.text_area(name);
    let area_left = place_of(&h.exec, &area).map_or(0, |place| place.area().left);
    // Того же цвета и ширины черта у номера строки курсора, но она стоит у края области.
    let is_caret = |&((left, _), item): &((usize, usize), &Item)| {
        let caret_color = Theme::DARK.cursor;

        matches!(item, Item::Fill { edges, color, .. }
            if *color == caret_color
                && (left > area_left || edges.0 > 0.0)
                && edges.1 - edges.0 <= 2.0)
    };
    let draw_lists = h.exec.drawn(&area);

    draw_lists
        .map(|list| list.placed().filter(is_caret).count())
        .collect()
}

/// Отметки и ползунок полосы рисуются только у вкладки с фокусом, а курсор - только там, куда идёт
/// набор.
#[test]
fn caret_and_bar_are_only_where_the_keys_are() {
    in_both_orders(&[("a.txt", &long_text()), ("b.txt", &long_text())], |h| {
        let has_thumb = |h: &Harness, name: &str| -> Vec<bool> {
            let is_pill = |item: &Item| matches!(item, Item::Pill { .. });
            let area = h.text_area(name);
            let draw_lists = h.exec.drawn(&area);

            draw_lists
                .map(|list| list.items().iter().any(is_pill))
                .collect()
        };
        h.open("a.txt", false);
        h.open("b.txt", true);
        for name in ["a.txt", "b.txt"] {
            h.wheel(h.at(&h.text_area(name), 2, 2), -1.0);
            h.wheel(h.at(&h.text_area(name), 2, 2), 1.0);
        }
        assert_eq!(
            (caret_counts(h, "a.txt"), caret_counts(h, "b.txt")),
            (vec![0], vec![1])
        );
        assert_eq!(
            (has_thumb(h, "a.txt"), has_thumb(h, "b.txt")),
            (vec![false], vec![true])
        );
        h.click(&h.text_area("a.txt"), 2, 0);
        assert_eq!(
            (caret_counts(h, "a.txt"), caret_counts(h, "b.txt")),
            (vec![1], vec![0])
        );

        h.peek("a.txt");
        h.settle();
        assert_eq!(caret_counts(h, "a.txt"), [0, 0], "клавиши у окошка");
        let point = h.at(&h.text_area("a.txt"), 2, 0);
        h.click(&h.text_area("a.txt"), 2, 0);
        h.wheel(point, 1.0);
        assert_eq!(caret_counts(h, "a.txt"), [0, 1], "в предпросмотре поверх");
        assert_eq!(has_thumb(h, "a.txt"), [false, false]);
    });
}

/// Оформление рисуется, какой бы компонент его ни опубликовал, и перерисовывается, когда меняется.
#[test]
fn published_decor_is_drawn() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let plain_frame = render_frame(h);
        let decorations = TextDecorations {
            line_changes: vec![LineChange {
                old: 1..2,
                new: 1..2,
            }]
            .into(),
            ..TextDecorations::default()
        };
        h.exec
            .send(ObserverProbeMsg::Decorate(path.clone(), decorations.into()));
        let changed_mark_count = |h: &Harness| {
            let draw_list = h.exec.drawn(&h.text_area("a.txt")).next().unwrap();
            let theme = Theme::DARK;
            let changed_color = blend(theme.background, theme.modified, CHANGE_MARK_ALPHA);
            let is_changed_mark =
                |it: &&Item| matches!(it, Item::Fill { color, .. } if *color == changed_color);

            draw_list.items().iter().filter(is_changed_mark).count()
        };
        assert_eq!(changed_mark_count(h), 1);
        assert!(render_frame(h) != plain_frame);
        h.exec.send(ObserverProbeMsg::Decorate(
            path,
            TextDecorations::default().into(),
        ));
        assert!(render_frame(h) == plain_frame);
    });
}

/// Длинные строки левой панели не выходят за её правый край, а текст - за верх и низ своей области.
#[test]
fn text_stays_within_its_place() {
    let text = "ш".repeat(400);
    in_both_orders(
        &[("a.txt", &vec![text; 80].join("\n")), ("b.txt", "")],
        |h| {
            h.exec.window(window_view(1.0));
            h.open("a.txt", false);
            h.open("b.txt", true);
            let point = h.at(&h.text_area("a.txt"), 2, 2);
            h.wheel(point, 1.0);
            h.wait(40);
            let pixels = render_frame(h);
            let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap().area();
            let chrome = Theme::DARK.chrome;
            let right = place.left + place.width;
            for y in place.top..place.top + place.height {
                assert_eq!(pixels[y * SIZE.0 + right], chrome, "строка {y}");
            }
            let background = Theme::DARK.background;
            for x in place.left..right {
                assert_eq!(
                    pixels[(place.top - 1) * SIZE.0 + x],
                    background,
                    "столбец {x}"
                );
                assert_eq!(pixels[(place.top + place.height) * SIZE.0 + x], chrome);
            }
        },
    );
}

/// Кнопка закрытия - круг от 772 до 796 по горизонтали, соседняя кончается на 760.
#[test]
fn title_buttons_are_pressed_only_where_they_are_drawn() {
    in_both_orders(&[], |h| {
        let mut cursor_icon_at = |x: f64, y: f64| {
            h.exec.move_pointer(Point { x, y });

            h.exec.cursor_icon()
        };
        for (x, y) in [(773.0, 19.0), (794.0, 19.0), (759.0, 19.0), (5.0, 6.0)] {
            assert_eq!(cursor_icon_at(x, y), CursorIcon::Pointer, "{x} {y}");
        }
        for (x, y) in [(766.0, 19.0), (784.0, 6.0), (300.0, 19.0)] {
            assert_eq!(cursor_icon_at(x, y), CursorIcon::Default, "{x} {y}");
        }
        // Граница окна перекрывает кнопки.
        assert_eq!(cursor_icon_at(795.0, 19.0), CursorIcon::EResize);
        h.click_at(Point { x: 766.0, y: 19.0 }, Button::Left);
        assert!(!h.exec.should_close());
        h.close_button();
        h.settle();
        assert!(h.exec.should_close());
    });
}

/// В узком окне длинное имя проекта укорочено, и кнопка закрытия закрывает окно.
#[test]
fn close_button_of_a_narrow_window_works_under_a_long_name() {
    in_both_orders(&[], |h| {
        h.resize(240.0, HEIGHT);
        let names: Vec<String> = h
            .rows(&crate::layout::view::WINDOW_BACKGROUND)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert!(names.iter().any(|name| name.ends_with('…')), "{names:?}");
        h.click_at(Point { x: 222.0, y: 19.0 }, Button::Left);
        h.settle();
        assert!(h.exec.should_close());
    });
}

/// Значок сайта читается один раз, поэтому после паники раскладки он должен остаться.
#[test]
fn favicon_outlives_the_panic_of_the_layout() {
    in_both_orders(&[("a.txt", "a\n")], |h| {
        h.exec.window(window_view(1.0));
        h.open("a.txt", false);
        let plain_frame = render_frame(h);
        h.exec.send(LayoutMsg::Favicon(favicon_picture()));
        let favicon_frame = render_frame(h);
        assert!(favicon_frame != plain_frame);
        h.panic_at(ComponentId::Layout, ComponentCall::HitTest, 0);
        h.exec.move_pointer(Point { x: 300.0, y: 19.0 });
        h.assert_panicked();
        // Команда тексту убирает сообщение о панике.
        h.key("Home");
        assert!(render_frame(h) == favicon_frame);
    });
}

/// Прокрутка соседней панели не сбивает мигание курсора.
#[test]
fn caret_blinks_by_its_own_text() {
    in_both_orders(&[("a.txt", &long_text()), ("b.txt", &long_text())], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.exec.window(window_view(1.0));
        h.advance_and_wake(BLINK_INTERVAL / 2);
        let point = h.at(&h.text_area("a.txt"), 2, 2);
        h.wheel(point, 1.0);
        h.advance_and_wake(BLINK_INTERVAL / 2);
        assert_eq!(caret_counts(h, "b.txt"), [0]);
        h.advance_and_wake(BLINK_INTERVAL);
        assert_eq!(caret_counts(h, "b.txt"), [1]);
    });
}

#[test]
fn bar_shows_after_the_scroll_and_fades() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.exec.window(unfocused(1.0));
        h.open("a.txt", false);
        h.wait(3000);
        let point = h.at(&h.text_area("a.txt"), 3, 3);
        h.wheel(point, 1.0);
        h.wait(500);
        let (visible_frame, fade_start) = (render_frame(h), h.exec.sleep_until().unwrap());
        h.advance_and_wake(fade_start - h.exec.now());
        assert!(render_frame(h) == visible_frame, "ещё не гаснет");
        h.advance_and_wake(BAR_FADE / 2);
        let fading_frame = render_frame(h);
        h.advance_and_wake(BAR_FADE);
        let hidden_frame = render_frame(h);
        assert!(
            fading_frame != visible_frame
                && fading_frame != hidden_frame
                && hidden_frame != visible_frame
        );
        let frame_count = h.exec.frame_count();
        h.advance_and_wake(BAR_VISIBLE_TIME * 3);
        assert_eq!(h.exec.frame_count(), frame_count);
    });
}

/// После смены масштаба или размера шрифта кода текст раскладывается заново.
#[test]
fn text_is_laid_anew_for_another_scale_and_code_size() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.open("a.txt", false);
        let (path, area) = (h.path("a.txt"), h.text_area("a.txt"));
        let grid = |h: &Harness| h.see::<Viewport>(&path).unwrap().grid;
        let (initial_grid, initial_place) = (grid(h), place_of(&h.exec, &area).unwrap());
        h.exec.window(WindowView {
            scale: 2.0,
            ..window(WIDTH, HEIGHT)
        });
        assert_eq!(
            (grid(h).line, grid(h).cell),
            (2 * initial_grid.line, 2.0 * initial_grid.cell)
        );
        assert!(place_of(&h.exec, &area).unwrap().y > initial_place.y);
        h.exec.window(window(WIDTH, HEIGHT));
        assert_eq!(grid(h), initial_grid);
        h.configure(|settings| settings.code_size = Some(26.0));
        assert_eq!(grid(h).line, 2 * initial_grid.line);
        assert_eq!(
            place_of(&h.exec, &area),
            Some(initial_place),
            "интерфейс прежний"
        );

        let rows = |h: &Harness| {
            let rows = &h.see::<Viewport>(&path).unwrap().rows;

            rows.iter().filter(|row| row.line == 3).count()
        };
        h.configure(|settings| settings.wrap = true);
        let row_count = rows(h);
        h.configure(|settings| {
            settings.wrap = true;
            settings.code_size = Some(26.0);
        });
        assert!(rows(h) > row_count, "символ шире - рядов больше");
    });
}

/// В номерах строк прибавилась цифра: колонка номеров стала шире, и строки переносятся по
/// оставшейся ширине.
#[test]
fn wider_numbers_wrap_the_text_anew() {
    let text = format!("{}{}", "\n".repeat(998), "ш".repeat(300));
    in_both_orders(&[("a.txt", &text)], |h| {
        h.configure(|settings| {
            settings.wrap = true;
            settings.code_size = Some(26.0);
        });
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let grid = |h: &Harness| h.see::<Viewport>(&path).unwrap().grid;
        h.exec.send(TextsMsg::MoveCaret {
            path: path.clone(),
            at: (998, 0).into(),
            cause: JumpCause::NoHistory,
        });
        let initial_gutter = grid(h).gutter;
        h.key("Enter");
        assert!(grid(h).gutter > initial_gutter);
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let viewport = h.see::<Viewport>(&path).unwrap();
        let wrapped_rows = viewport.rows.iter().filter(|row| !row.last);
        assert!(wrapped_rows.clone().count() > 1);
        for row in wrapped_rows {
            // Справа от ряда остаётся место для курсора.
            let right = viewport.grid.gutter
                + row.continuation_indent
                + row.char_edge(row.end)
                + viewport.grid.cell;
            assert!(f64::from(right) <= place.width, "{row:?}");
        }
    });
}

/// Набор прервал плавную прокрутку: полоса прокрутки остаётся видна и исчезает через своё время
/// после остановки.
#[test]
fn animation_stopped_on_its_way_leaves_the_bar() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.exec.window(window_view(1.0));
        h.open("a.txt", false);
        h.wait(3000);
        let point = h.at(&h.text_area("a.txt"), 12, 3);
        // Курсор остаётся на виду и после прокрутки, поэтому набор текст не двигает.
        h.click(&h.text_area("a.txt"), 12, 3);
        h.wait(3000);
        h.wheel(point, 1.0);
        h.wait(40);
        h.key("x");
        h.settle();
        // Без фокуса курсор не мигает, и кадров, кроме угасания полосы, нет.
        h.focus_window(false);
        h.wait(100);
        let bar_count = |h: &Harness| {
            let area = h.text_area("a.txt");
            let items = h.exec.drawn(&area).flat_map(|list| list.items());

            items
                .filter(|item| matches!(item, Item::Pill { .. }))
                .count()
        };
        assert_eq!(bar_count(h), 1, "полоса видна");
        h.advance_and_wake(BAR_VISIBLE_TIME);
        assert_eq!(bar_count(h), 1, "полоса ещё гаснет");
        h.advance_and_wake(BAR_FADE * 2);
        assert_eq!(bar_count(h), 0, "полоса погасла");
    });
}

/// Мигание начинается заново, когда клавиши вернулись тексту, а окошко, которое клавиш не берёт,
/// его не трогает.
#[test]
fn caret_blinks_anew_when_the_keys_come_back() {
    in_both_orders(&[("a.txt", &long_text())], |h| {
        h.open("a.txt", false);
        let next_blink = |h: &mut Harness| h.exec.sleep_until().map(|at| at - h.exec.now());
        h.advance_and_wake(BLINK_INTERVAL / 4);
        h.key("Alt+1");
        assert_eq!(caret_counts(h, "a.txt"), [0]);
        h.advance_and_wake(BLINK_INTERVAL / 4);
        h.key("Esc");
        assert_eq!(caret_counts(h, "a.txt"), [1]);
        assert_eq!(next_blink(h), Some(BLINK_INTERVAL), "клавиши вернулись");
        h.advance_and_wake(BLINK_INTERVAL / 4);
        h.exec.send(ObserverProbeMsg::Drawer);
        assert_eq!(next_blink(h), Some(BLINK_INTERVAL * 3 / 4), "окошко");
    });
}
