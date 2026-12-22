//! Кадр окна: заголовок, панели, текст, курсор, полоса; кадры, которых никто не просил.

use std::time::Duration;

use pepe_lib::editor::{
    blink::BLINK_INTERVAL,
    scroll::{BAR_FADE, BAR_VISIBLE_TIME},
};
use pepe_ui::{
    draw::{Item, TextDecorations},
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

fn long() -> String {
    (0..200)
        .map(|at| format!("строка {at} {}\n", "длинная ".repeat(at % 30)))
        .collect()
}

fn sized(scale: f64) -> WindowView {
    WindowView {
        scale,
        maximized: scale == 1.5,
        ..window(SIZE.0 as f64, SIZE.1 as f64)
    }
}

fn frame(h: &mut Harness) -> Vec<u32> {
    let mut points = vec![0; SIZE.0 * SIZE.1];
    h.exec.raster(&mut points, SIZE);

    points
}

fn picture() -> Picture {
    let pixels = (0..64 * 64u32).map(|at| ((at % 256) << 24) | (at * 977 % 0xff_ffff));

    Picture {
        width: 64,
        height: 64,
        pixels: pixels.collect(),
        frames: Vec::new(),
    }
}

#[test]
fn animation_is_drawn_between_its_ends() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        let start = frame(h);
        let at = h.at(&h.text_area("a.txt"), 3, 3);
        h.wheel(at, 9.0);
        h.wait(40);
        let middle = frame(h);
        h.wait(600);
        assert!(middle != start && middle != frame(h));
    });
}

#[test]
fn caret_blinks_only_in_a_focused_window() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        h.click(&h.text_area("a.txt"), 6, 0);
        h.wait(3000);
        let frames = h.exec.frame_count();
        let shown = frame(h);
        h.wait(3000);
        assert_eq!(h.exec.frame_count(), frames, "без фокуса кадров нет");
        assert_eq!(h.exec.sleep_until(), None);
        assert!(frame(h) == shown);

        let focused = true;
        h.exec.window(WindowView {
            focused,
            ..sized(1.0)
        });
        let start = h.exec.now();
        assert_eq!(h.exec.sleep_until(), Some(start + BLINK_INTERVAL));
        assert!(frame(h) == shown);
        let frames = h.exec.frame_count();
        h.advance_and_wake(BLINK_INTERVAL);
        assert!(frame(h) != shown, "погас");
        h.advance_and_wake(BLINK_INTERVAL);
        assert!(frame(h) == shown, "виден");
        assert_eq!(h.exec.frame_count(), frames + 2, "по кадру на смену фазы");
        // Набор начинает мигание заново.
        h.advance_and_wake(BLINK_INTERVAL * 3 / 2);
        h.key("Right");
        let moved = frame(h);
        h.advance_and_wake(BLINK_INTERVAL - Duration::from_millis(1));
        assert!(frame(h) == moved);
        h.advance_and_wake(Duration::from_millis(1));
        assert!(frame(h) != moved);
        // Пока текст плавно прокручивается, курсор виден; мигает он с остановки.
        let at = h.at(&h.text_area("a.txt"), 0, 0);
        h.wheel(at, 1.0);
        let end = h
            .see::<Viewport>(&h.path("a.txt"))
            .unwrap()
            .vertical_animation
            .unwrap()
            .end();
        let left = end - h.exec.now();
        h.advance_and_wake(left + BLINK_INTERVAL - Duration::from_millis(1));
        assert_eq!(carets(h, "a.txt"), [1]);
        h.advance_and_wake(Duration::from_millis(1));
        assert_eq!(carets(h, "a.txt"), [0]);
    });
}

/// Сколько курсоров в каждом нарисованном месте текста.
fn carets(h: &Harness, name: &str) -> Vec<usize> {
    let caret = |item: &&Item| {
        let position = Theme::DARK.cursor;

        matches!(item, Item::Fill { edges, color, .. }
            if *color == position && edges.0 > 0.0 && edges.1 - edges.0 <= 2.0)
    };
    let area = h.text_area(name);
    let lists = h.exec.drawn(&area);

    lists
        .map(|list| list.items().iter().filter(caret).count())
        .collect()
}

/// Отметки и ползунок - только у вкладки с фокусом; курсор - там, где набирают.
#[test]
fn caret_and_bar_are_only_where_the_keys_are() {
    in_both_orders(&[("a.txt", &long()), ("b.txt", &long())], |h| {
        let bars = |h: &Harness, name: &str| -> Vec<bool> {
            let pill = |item: &Item| matches!(item, Item::Pill { .. });
            let area = h.text_area(name);
            let lists = h.exec.drawn(&area);

            lists.map(|list| list.items().iter().any(pill)).collect()
        };
        h.open("a.txt", false);
        h.open("b.txt", true);
        for name in ["a.txt", "b.txt"] {
            h.wheel(h.at(&h.text_area(name), 2, 2), -1.0);
            h.wheel(h.at(&h.text_area(name), 2, 2), 1.0);
        }
        assert_eq!((carets(h, "a.txt"), carets(h, "b.txt")), (vec![0], vec![1]));
        assert_eq!(
            (bars(h, "a.txt"), bars(h, "b.txt")),
            (vec![false], vec![true])
        );
        h.click(&h.text_area("a.txt"), 2, 0);
        assert_eq!((carets(h, "a.txt"), carets(h, "b.txt")), (vec![1], vec![0]));

        h.peek("a.txt");
        h.settle();
        assert_eq!(carets(h, "a.txt"), [0, 0], "клавиши у окошка");
        let at = h.at(&h.text_area("a.txt"), 2, 0);
        h.click(&h.text_area("a.txt"), 2, 0);
        h.wheel(at, 1.0);
        let mut drawn = carets(h, "a.txt");
        drawn.sort();
        assert_eq!(drawn, [0, 1], "в предпросмотре");
        assert_eq!(bars(h, "a.txt"), [false, false]);
    });
}

/// Оформление рисуется, чьё бы оно ни было, и перерисовывается, сменившись.
#[test]
fn published_decor_is_drawn() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let plain = frame(h);
        let decor = TextDecorations {
            changed_lines: vec![1].into(),
            ..TextDecorations::default()
        };
        h.exec
            .send(ObserverProbeMsg::Decorate(path.clone(), decor.into()));
        let filled = |h: &Harness| {
            let list = h.exec.drawn(&h.text_area("a.txt")).next().unwrap();
            let changed = Theme::DARK.changed;
            let fill = |it: &&Item| matches!(it, Item::Fill { color, .. } if *color == changed);

            list.items().iter().filter(fill).count()
        };
        assert_eq!(filled(h), 1);
        assert!(frame(h) != plain);
        h.exec.send(ObserverProbeMsg::Decorate(
            path,
            TextDecorations::default().into(),
        ));
        assert!(frame(h) == plain);
    });
}

/// Длинная строка левой панели не выходит ни за свою страницу, ни за верх и низ области.
#[test]
fn text_stays_within_its_place() {
    let text = "ш".repeat(400);
    in_both_orders(
        &[("a.txt", &vec![text; 80].join("\n")), ("b.txt", "")],
        |h| {
            h.exec.window(sized(1.0));
            h.open("a.txt", false);
            h.open("b.txt", true);
            let at = h.at(&h.text_area("a.txt"), 2, 2);
            h.wheel(at, 1.0);
            h.wait(40);
            let drawn = frame(h);
            let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap().area();
            let chrome = Theme::DARK.chrome;
            let right = place.left + place.width;
            for y in place.top..place.top + place.height {
                assert_eq!(drawn[y * SIZE.0 + right], chrome, "строка {y}");
            }
            let background = Theme::DARK.background;
            for x in place.left..right {
                assert_eq!(
                    drawn[(place.top - 1) * SIZE.0 + x],
                    background,
                    "столбец {x}"
                );
                assert_eq!(drawn[(place.top + place.height) * SIZE.0 + x], chrome);
            }
        },
    );
}

/// Кнопки заголовка: закрытие - круг от 772 до 796, соседняя кончается в 760.
#[test]
fn title_buttons_are_pressed_only_where_they_are_drawn() {
    in_both_orders(&[], |h| {
        let mut over = |x: f64, y: f64| {
            h.exec.move_pointer(Point { x, y });

            h.exec.cursor_icon()
        };
        for (x, y) in [(773.0, 19.0), (794.0, 19.0), (759.0, 19.0), (5.0, 6.0)] {
            assert_eq!(over(x, y), CursorIcon::Pointer, "{x} {y}");
        }
        for (x, y) in [(766.0, 19.0), (784.0, 6.0), (300.0, 19.0)] {
            assert_eq!(over(x, y), CursorIcon::Default, "{x} {y}");
        }
        // Граница окна - поверх кнопок.
        assert_eq!(over(795.0, 19.0), CursorIcon::EResize);
        h.click_at(Point { x: 766.0, y: 19.0 }, Button::Left);
        assert!(!h.exec.should_close());
        h.close_button();
        h.settle();
        assert!(h.exec.should_close());
    });
}

/// Раскладка запаниковала и поднялась: значок второй раз не прочтут, он остаётся.
#[test]
fn favicon_outlives_the_panic_of_the_layout() {
    in_both_orders(&[("a.txt", "a\n")], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        let plain = frame(h);
        h.exec.send(LayoutMsg::Favicon(picture()));
        let before = frame(h);
        assert!(before != plain);
        h.panic_at(ComponentId::Layout, ComponentCall::HitTest, 0);
        h.exec.move_pointer(Point { x: 300.0, y: 19.0 });
        h.assert_panicked();
        // Сообщение о панике исчезает с командой тексту.
        h.key("Home");
        assert!(frame(h) == before);
    });
}

/// Прокрутка другой панели мигания не трогает.
#[test]
fn caret_blinks_by_its_own_text() {
    in_both_orders(&[("a.txt", &long()), ("b.txt", &long())], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.exec.window(WindowView {
            focused: true,
            ..sized(1.0)
        });
        h.advance_and_wake(BLINK_INTERVAL / 2);
        let at = h.at(&h.text_area("a.txt"), 2, 2);
        h.wheel(at, 1.0);
        h.advance_and_wake(BLINK_INTERVAL / 2);
        assert_eq!(carets(h, "b.txt"), [0]);
        h.advance_and_wake(BLINK_INTERVAL);
        assert_eq!(carets(h, "b.txt"), [1]);
    });
}

#[test]
fn bar_shows_after_the_scroll_and_fades() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        h.wait(3000);
        let at = h.at(&h.text_area("a.txt"), 3, 3);
        h.wheel(at, 1.0);
        h.wait(500);
        let (full, end) = (frame(h), h.exec.sleep_until().unwrap());
        h.advance_and_wake(end - h.exec.now());
        assert!(frame(h) == full, "ещё не гаснет");
        h.advance_and_wake(BAR_FADE / 2);
        let half = frame(h);
        h.advance_and_wake(BAR_FADE);
        let gone = frame(h);
        assert!(half != full && half != gone && gone != full);
        let frames = h.exec.frame_count();
        h.advance_and_wake(BAR_VISIBLE_TIME * 3);
        assert_eq!(h.exec.frame_count(), frames);
    });
}

/// Масштаб сменился: разложенное под прежний не годится.
#[test]
fn text_is_laid_anew_for_another_scale_and_code_size() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.open("a.txt", false);
        let (path, area) = (h.path("a.txt"), h.text_area("a.txt"));
        let grid = |h: &Harness| h.see::<Viewport>(&path).unwrap().grid;
        let (plain, place) = (grid(h), place_of(&h.exec, &area).unwrap());
        h.exec.window(WindowView {
            scale: 2.0,
            ..window(WIDTH, HEIGHT)
        });
        assert_eq!(
            (grid(h).line, grid(h).cell),
            (2 * plain.line, 2.0 * plain.cell)
        );
        assert!(place_of(&h.exec, &area).unwrap().y > place.y);
        h.exec.window(window(WIDTH, HEIGHT));
        assert_eq!(grid(h), plain);
        h.configure(|settings| settings.code_size = Some(26.0));
        assert_eq!(grid(h).line, 2 * plain.line);
        assert_eq!(place_of(&h.exec, &area), Some(place), "интерфейс прежний");

        let rows = |h: &Harness| {
            let rows = &h.see::<Viewport>(&path).unwrap().rows;

            rows.iter().filter(|row| row.line == 3).count()
        };
        h.configure(|settings| settings.wrap = true);
        let wide = rows(h);
        h.configure(|settings| {
            settings.wrap = true;
            settings.code_size = Some(26.0);
        });
        assert!(rows(h) > wide, "символ шире - рядов больше");
    });
}

/// Номеров стало больше цифр: колонка шире, строки переносятся по оставшемуся.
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
        let before = grid(h).gutter;
        h.key("Enter");
        assert!(grid(h).gutter > before);
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let view = h.see::<Viewport>(&path).unwrap();
        let long = view.rows.iter().filter(|row| !row.last);
        assert!(long.clone().count() > 1);
        for row in long {
            // Справа от ряда остаётся место курсору.
            let right = view.grid.gutter
                + row.continuation_indent
                + row.char_edge(row.end)
                + view.grid.cell;
            assert!(f64::from(right) <= place.width, "{row:?}");
        }
    });
}

/// Плавная прокрутка прервана набором на ходу: полоса прокрутки видна и исчезает с этого
/// времени.
#[test]
fn animation_stopped_on_its_way_leaves_the_bar() {
    in_both_orders(&[("a.txt", &long())], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        h.wait(3000);
        let at = h.at(&h.text_area("a.txt"), 12, 3);
        // Курсор виден и после плавной прокрутки: набор текст не двигает.
        h.click(&h.text_area("a.txt"), 12, 3);
        h.wait(3000);
        h.wheel(at, 1.0);
        h.wait(40);
        h.key("x");
        h.settle();
        h.wait(100);
        let frames = h.exec.frame_count();
        h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE * 2);
        assert!(
            h.exec.frame_count() > frames,
            "полоса видна и гаснет кадрами"
        );
    });
}
