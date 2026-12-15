//! Кадр окна: заголовок, острова, текст, курсор, полоса - точка в точку с `Painter` main на его
//! раскладке; кадры, которых никто не просил.

use std::time::Duration;

use pepe_core::{Buffer, Command, Cursor, Editor};
use pepe_lib::editor::{
    blink::BLINK,
    scroll::{BAR_FADE, BAR_HOLD},
};
use pepe_ui::{
    draw::TextDecorations,
    paint::{Area, Canvas, Heading, Layout, Painter, PaneSplit, layout},
    picture::Picture,
    theme::Theme,
};

use super::harness::{HEIGHT, Harness, WIDTH, both, window};
use crate::{
    exec::{place_of, view::WindowView},
    layout::msg::LayoutMsg,
    texts::view::Viewport,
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
    let project = root.file_name().unwrap().to_string_lossy().into_owned();
    let heading = Heading {
        project: &project,
        branch: "",
        checkout: true,
    };
    canvas(own.title, &mut |canvas| {
        painter.title(canvas, scale, heading, false)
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

fn same(ours: &[u32], theirs: &[u32], name: &str) {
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
    both(&[("a.txt", "a\n")], |h| {
        h.exec.window(sized(1.0));
        h.open("a.txt", false);
        h.wait(3000);
        h.exec.counts = Default::default();
        let shown = frame(h);
        h.wait(3000);
        assert_eq!(h.exec.counts.frames, 0, "без фокуса кадров нет");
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
        h.exec.counts = Default::default();
        h.pass(BLINK);
        assert!(frame(h) != shown, "погас");
        h.pass(BLINK);
        assert!(frame(h) == shown, "виден");
        assert_eq!(h.exec.counts.frames, 2, "по кадру на смену фазы");
        // Набор начинает мигание заново.
        h.pass(BLINK * 3 / 2);
        h.key("Right");
        let moved = frame(h);
        h.pass(BLINK - Duration::from_millis(1));
        assert!(frame(h) == moved);
        h.pass(Duration::from_millis(1));
        assert!(frame(h) != moved);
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
        h.exec.counts = Default::default();
        h.pass(BAR_FADE / 2);
        let half = frame(h);
        h.pass(BAR_FADE);
        let gone = frame(h);
        assert!(half != full && half != gone && gone != full);
        h.exec.counts = Default::default();
        h.pass(BAR_HOLD * 3);
        assert_eq!(h.exec.counts.frames, 0);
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
    });
}

/// Номеров стало больше цифр: колонка шире, строки переносятся по оставшемуся.
#[test]
fn wider_numbers_wrap_the_text_anew() {
    let text = format!("{}{}", "\n".repeat(99_998), "слово ".repeat(100));
    both(&[("a.txt", &text)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let before = h.see::<Viewport>(&path).unwrap().grid.gutter;
        h.key("Enter");
        let view = h.see::<Viewport>(&path).unwrap();
        assert!(view.grid.gutter > before);
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        h.exec.send(crate::texts::msg::TextsMsg::Go {
            path: path.clone(),
            at: (99_999, 0),
        });
        let view = h.see::<Viewport>(&path).unwrap();
        for row in view.rows.iter().filter(|row| !row.last) {
            let right = view.grid.gutter + row.lead + row.stop(row.end);
            assert!(f64::from(right) <= place.width, "{row:?}");
        }
        assert!(view.rows.iter().any(|row| row.piece > 0));
    });
}
