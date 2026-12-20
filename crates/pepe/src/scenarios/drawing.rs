//! Кадр окна: заголовок, острова, текст, курсор, полоса - точка в точку с `Painter` main на его
//! раскладке; кадры, которых никто не просил.

use std::time::Duration;

use pepe_core::{Buffer, Command, Cursor, Editor, Tree};
use pepe_lib::{
    editor::{
        blink::BLINK,
        scroll::{BAR_FADE, BAR_HOLD},
    },
    files::file_ops,
};
use pepe_ui::{
    draw::base::{
        Area, Canvas, Head, Heading, Layout, Painter, PaneSplit, Status, TreeMarks, footer_height,
        layout,
    },
    draw::{Item, TextDecorations},
    picture::Picture,
    theme::Theme,
};

use super::{
    harness::{HEIGHT, Harness, WIDTH, both, window},
    probes::WitnessMsg,
};
use crate::{
    exec::{
        At, Part,
        input::{Button, Cursor as Pointer},
        place_of,
        view::{Point, WindowView},
    },
    layout::msg::LayoutMsg,
    texts::{
        msg::{Cause, TextsMsg},
        view::Viewport,
    },
};

const SIZE: (usize, usize) = (900, 600);
const PANEL: f32 = 272.0;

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

/// Раскладка main с одной панелью или с двумя.
fn parts(scale: f32, sides: bool, right: bool) -> Layout {
    let halves = sides.then_some(PaneSplit { share: 0.5, right });

    layout(SIZE.0, SIZE.1, scale, PANEL, true, 1, 0.0, 0.0, halves)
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

/// Строка статуса main; части, которых нет у `status`, пусты.
pub fn line<'a>(items: &'a [String], position: &'a str) -> Status<'a> {
    Status {
        path: "",
        problems: (0, 0),
        text: "",
        notice: None,
        notice_link: false,
        job: None,
        input: None,
        items,
        encoding: None,
        served: false,
        position,
    }
}

/// Кадр main: рама, тексты левой и правой панели (клавиши у правой, если она есть), заголовок.
fn painted(h: &Harness, scale: f32, theme: Theme, editors: &[&Editor], bar: u32) -> Vec<u32> {
    let mut points = vec![theme.chrome; SIZE.0 * SIZE.1];
    let mut painter = Painter::new();
    painter.set_theme(theme);
    painter.favicon(picture());
    let (sides, none) = (editors.len() > 1, TextDecorations::default());
    let own = parts(scale, sides, sides);
    let other = sides.then(|| parts(scale, true, false));
    let mut canvas = |area: Area, draw: &mut dyn FnMut(&mut Canvas)| {
        draw(&mut Canvas::new(&mut points, SIZE.0, area));
    };
    let editor = editors[editors.len() - 1];
    canvas(own.pane, &mut |canvas| {
        painter.pane(canvas, scale, (Some(editor), &none, None, None), true);
        if bar > 0 {
            painter.bar(canvas, scale, editor, bar);
        }
        painter.marks(canvas, scale, editor, &none);
    });
    if let Some(other) = &other {
        canvas(other.pane, &mut |canvas| {
            painter.other_pane(canvas, scale, (Some(editors[0]), &none, None, None));
        });
    }
    let root = h.path("");
    painter.names(&root, Default::default(), false);
    let mut tree = Tree::new(root.clone());
    tree.list(&root, file_ops::read(&root).unwrap());
    let marks = TreeMarks {
        shown: Some(editor.buffer().path()),
        found: None,
        focused: false,
        drop: None,
        cut: &[],
    };
    let segments = [("Файлы".to_owned(), None)];
    let head = Head {
        segments: &segments,
        on: 0,
        add: true,
    };
    canvas(own.panel, &mut |canvas| painter.header(canvas, scale, head));
    canvas(own.panel, &mut |canvas| painter.footer(canvas, scale));
    let side = footer_height(scale);
    let inner = Area {
        top: own.panel.top + side,
        height: own.panel.height - 2 * side,
        ..own.panel
    };
    canvas(inner, &mut |canvas| {
        painter.tree(canvas, scale, (&tree, None), marks)
    });
    let strips = std::iter::once((&own, editor, true));
    for (layout, editor, own) in strips.chain(other.iter().map(|other| (other, editors[0], false)))
    {
        canvas(layout.tabs, &mut |canvas| {
            let moved = (&[][..], None);
            painter.tabs(canvas, scale, &[editor], (0, 0, 0), own, moved, None);
        });
    }
    let project = root.file_name().unwrap().to_string_lossy().into_owned();
    let at = editor.cursor();
    let items = ["UTF-8".to_owned(), "LF · 4".to_owned()];
    let position = format!("{}:{}", at.line + 1, editor.cell_column(at) + 1);
    let name = editor
        .buffer()
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy();
    let status = Status {
        path: &name,
        encoding: Some(0),
        ..line(&items, &position)
    };
    canvas(own.status, &mut |canvas| {
        painter.status(canvas, scale, &status);
    });
    let heading = Heading {
        project: &project,
        branch: "",
        checkout: true,
    };
    canvas(own.title, &mut |canvas| {
        painter.title(canvas, scale, heading, scale == 1.5)
    });
    let all = Area {
        left: 0,
        top: 0,
        width: SIZE.0,
        height: SIZE.1,
    };
    canvas(all, &mut |canvas| {
        painter.draw_island_frame(canvas, scale, &own, other.as_ref());
    });

    points
}

pub fn same(ours: &[u32], theirs: &[u32], name: &str) {
    let off: Vec<(usize, usize)> = (0..ours.len())
        .filter(|&at| ours[at] != theirs[at])
        .map(|at| (at % SIZE.0, at / SIZE.0))
        .collect();
    let (xs, ys) = (off.iter().map(|it| it.0), off.iter().map(|it| it.1));
    assert!(
        off.is_empty(),
        "{name}: разошлось {}, x {:?}..{:?}, y {:?}..{:?}",
        off.len(),
        xs.clone().min(),
        xs.max(),
        ys.clone().min(),
        ys.max(),
    );
}

/// Редактор main с тем же файлом, верхом и курсором.
fn twin(h: &Harness, name: &str, cursor: Cursor) -> Editor {
    let view = h.see::<Viewport>(&h.path(name)).unwrap();
    let mut editor = Editor::new(Buffer::open(&h.path(name)).unwrap());
    let select = false;
    editor.apply(Command::Place { cursor, select });
    editor.apply(Command::Scroll(view.top));

    editor
}

#[test]
fn window_is_drawn_as_before_at_every_scale_and_theme() {
    for (scale, theme) in [(1.0, "dark"), (1.5, "light"), (2.0, "dark")] {
        both(
            &[("a.txt", &long()), ("b.txt", "короткий\n")],
            |h| {
                let theme = Theme::named(theme).unwrap();
                h.configure(|settings| settings.theme = theme);
                h.exec.send(LayoutMsg::Favicon(picture()));
                h.exec.window(sized(scale));
                h.open("a.txt", false);
                let cursor = Cursor { line: 2, column: 4 };
                h.click(&h.text_area("a.txt"), 2, 4);
                let a = twin(h, "a.txt", cursor);
                let theirs = painted(h, scale as f32, theme, &[&a], 0);
                same(&frame(h), &theirs, "одна панель");

                let at = h.at(&h.text_area("a.txt"), 3, 3);
                h.wheel(at, 7.0);
                h.wait(600);
                let a = twin(h, "a.txt", cursor);
                let theirs = painted(h, scale as f32, theme, &[&a], 255);
                same(&frame(h), &theirs, "прокручено, полоса видна");

                h.open("b.txt", true);
                h.wait(3000);
                let b = twin(h, "b.txt", Cursor { line: 0, column: 0 });
                let a = twin(h, "a.txt", cursor);
                let theirs = painted(h, scale as f32, theme, &[&a, &b], 0);
                same(&frame(h), &theirs, "две панели");
            },
        );
    }
}

#[test]
fn glide_is_drawn_between_its_ends() {
    both(&[("a.txt", &long())], |h| {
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
    both(&[("a.txt", &long())], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        h.click(&h.text_area("a.txt"), 6, 0);
        h.wait(3000);
        let frames = h.exec.frames();
        let shown = frame(h);
        h.wait(3000);
        assert_eq!(h.exec.frames(), frames, "без фокуса кадров нет");
        assert_eq!(h.exec.sleep_until(), None);
        assert!(frame(h) == shown);

        let focused = true;
        h.exec.window(WindowView {
            focused,
            ..sized(1.0)
        });
        let start = h.exec.now();
        assert_eq!(h.exec.sleep_until(), Some(start + BLINK));
        assert!(frame(h) == shown);
        let frames = h.exec.frames();
        h.pass(BLINK);
        assert!(frame(h) != shown, "погас");
        h.pass(BLINK);
        assert!(frame(h) == shown, "виден");
        assert_eq!(h.exec.frames(), frames + 2, "по кадру на смену фазы");
        // Набор начинает мигание заново.
        h.pass(BLINK * 3 / 2);
        h.key("Right");
        let moved = frame(h);
        h.pass(BLINK - Duration::from_millis(1));
        assert!(frame(h) == moved);
        h.pass(Duration::from_millis(1));
        assert!(frame(h) != moved);
        // Пока текст едет, курсор виден; мигает он с остановки.
        let at = h.at(&h.text_area("a.txt"), 0, 0);
        h.wheel(at, 1.0);
        let end = h
            .see::<Viewport>(&h.path("a.txt"))
            .unwrap()
            .glide
            .unwrap()
            .end();
        let left = end - h.exec.now();
        h.pass(left + BLINK - Duration::from_millis(1));
        assert_eq!(carets(h, "a.txt"), [1]);
        h.pass(Duration::from_millis(1));
        assert_eq!(carets(h, "a.txt"), [0]);
    });
}

/// Сколько курсоров в каждом нарисованном месте текста.
fn carets(h: &Harness, name: &str) -> Vec<usize> {
    let caret = |item: &&Item| {
        let cursor = Theme::DARK.cursor;

        matches!(item, Item::Fill { edges, color, .. }
            if *color == cursor && edges.0 > 0.0 && edges.1 - edges.0 <= 2.0)
    };
    let area = h.text_area(name);
    let lists = h.exec.drawn(&area);

    lists
        .map(|list| list.items().iter().filter(caret).count())
        .collect()
}

/// Отметки и ползунок - только у вкладки с клавишами; курсор - там, где набирают.
#[test]
fn caret_and_bar_are_only_where_the_keys_are() {
    both(&[("a.txt", &long()), ("b.txt", &long())], |h| {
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
    both(&[("a.txt", &long())], |h| {
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let plain = frame(h);
        let decor = TextDecorations {
            changed: vec![1].into(),
            ..TextDecorations::default()
        };
        h.exec.send(WitnessMsg::Decor(path.clone(), decor.into()));
        let filled = |h: &Harness| {
            let list = h.exec.drawn(&h.text_area("a.txt")).next().unwrap();
            let changed = Theme::DARK.changed;
            let fill = |it: &&Item| matches!(it, Item::Fill { color, .. } if *color == changed);

            list.items().iter().filter(fill).count()
        };
        assert_eq!(filled(h), 1);
        assert!(frame(h) != plain);
        h.exec
            .send(WitnessMsg::Decor(path, TextDecorations::default().into()));
        assert!(frame(h) == plain);
    });
}

/// Длинная строка левой панели не выходит ни за свой лист, ни за верх и низ области.
#[test]
fn text_stays_within_its_place() {
    let text = "ш".repeat(400);
    both(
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
    both(&[], |h| {
        let mut over = |x: f64, y: f64| {
            h.exec.pointer(Point { x, y });

            h.exec.cursor()
        };
        for (x, y) in [(773.0, 19.0), (794.0, 19.0), (759.0, 19.0), (5.0, 6.0)] {
            assert_eq!(over(x, y), Pointer::Pointer, "{x} {y}");
        }
        for (x, y) in [(766.0, 19.0), (784.0, 6.0), (300.0, 19.0)] {
            assert_eq!(over(x, y), Pointer::Default, "{x} {y}");
        }
        // Край окна - поверх кнопок.
        assert_eq!(over(795.0, 19.0), Pointer::EResize);
        h.press(Point { x: 766.0, y: 19.0 }, Button::Left);
        assert!(!h.exec.closed());
        h.close_button();
        h.settle();
        assert!(h.exec.closed());
    });
}

/// Раскладка упала и поднялась: значок второй раз не прочтут, он остаётся.
#[test]
fn favicon_outlives_the_fall_of_the_layout() {
    both(&[("a.txt", "a\n")], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        let plain = frame(h);
        h.exec.send(LayoutMsg::Favicon(picture()));
        let before = frame(h);
        assert!(before != plain);
        h.panic_at(Part::Layout, At::Under, 0);
        h.exec.pointer(Point { x: 300.0, y: 19.0 });
        h.assert_fell();
        // Сообщение о сбое гаснет с командой тексту.
        h.key("Home");
        assert!(frame(h) == before);
    });
}

/// Прокрутка другой панели мигания не трогает.
#[test]
fn caret_blinks_by_its_own_text() {
    both(&[("a.txt", &long()), ("b.txt", &long())], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.exec.window(WindowView {
            focused: true,
            ..sized(1.0)
        });
        h.pass(BLINK / 2);
        let at = h.at(&h.text_area("a.txt"), 2, 2);
        h.wheel(at, 1.0);
        h.pass(BLINK / 2);
        assert_eq!(carets(h, "b.txt"), [0]);
        h.pass(BLINK);
        assert_eq!(carets(h, "b.txt"), [1]);
    });
}

#[test]
fn bar_shows_after_the_scroll_and_fades() {
    both(&[("a.txt", &long())], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        h.wait(3000);
        let at = h.at(&h.text_area("a.txt"), 3, 3);
        h.wheel(at, 1.0);
        h.wait(500);
        let (full, end) = (frame(h), h.exec.sleep_until().unwrap());
        h.pass(end - h.exec.now());
        assert!(frame(h) == full, "ещё не гаснет");
        h.pass(BAR_FADE / 2);
        let half = frame(h);
        h.pass(BAR_FADE);
        let gone = frame(h);
        assert!(half != full && half != gone && gone != full);
        let frames = h.exec.frames();
        h.pass(BAR_HOLD * 3);
        assert_eq!(h.exec.frames(), frames);
    });
}

/// Масштаб сменился: разложенное под прежний не годится.
#[test]
fn text_is_laid_anew_for_another_scale_and_code_size() {
    both(&[("a.txt", &long())], |h| {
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
    both(&[("a.txt", &text)], |h| {
        h.configure(|settings| {
            settings.wrap = true;
            settings.code_size = Some(26.0);
        });
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let grid = |h: &Harness| h.see::<Viewport>(&path).unwrap().grid;
        h.exec.send(TextsMsg::Go {
            path: path.clone(),
            at: (998, 0).into(),
            cause: Cause::Quiet,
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
            let right = view.grid.gutter + row.lead + row.stop(row.end) + view.grid.cell;
            assert!(f64::from(right) <= place.width, "{row:?}");
        }
    });
}

/// Доезд прерван набором на ходу: полоса видна и гаснет с этого времени.
#[test]
fn glide_stopped_on_its_way_leaves_the_bar() {
    both(&[("a.txt", &long())], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        h.wait(3000);
        let at = h.at(&h.text_area("a.txt"), 12, 3);
        // Курсор виден и после доезда: набор текст не двигает.
        h.click(&h.text_area("a.txt"), 12, 3);
        h.wait(3000);
        h.wheel(at, 1.0);
        h.wait(40);
        h.key("x");
        h.settle();
        h.wait(100);
        let frames = h.exec.frames();
        h.pass(BAR_HOLD + BAR_FADE * 2);
        assert!(h.exec.frames() > frames, "полоса видна и гаснет кадрами");
    });
}
