//! Кадр редактора на больших файлах, окошки, перенос строк: шаг - сообщением или нажатием
//! через исполнитель, время - шаг с обработкой события и растр кадра.

use std::path::PathBuf;

use pepe_core::{Command, TextPosition};
use pepe_ui::keys::KeyAction;
use pepe_ui::{
    draw::{DrawList, FloatingShape, Item, Raster, Rect, parts::Painter},
    measure::{self, BUDGET, FRAMES, Measure, Percentile, WRAP, time},
};

use super::MeasuredWindow;
use crate::{
    exec::view::WindowView,
    texts::{msg::TextsMsg, view::Viewport},
};

/// Окно замера кадра.
const SIZE: (usize, usize) = (1920, 1013);
/// Окно замера окошек.
const DIALOG_WINDOW_SIZE: (usize, usize) = (1440, 900);
/// Окно с тенью из кэша, мс: полкадра.
const CACHED_SHADOW_BUDGET: f64 = BUDGET / 2.0;
/// Первое окно: маска тени строится заново, мс: два кадра.
const FIRST_SHADOW_BUDGET: f64 = BUDGET * 2.0;
/// Затемнение вокруг окна, мс: полкадра.
const BACKDROP_BUDGET: f64 = BUDGET / 2.0;

/// Файл `name` с текстом `text` в своём проекте открыт и показан, работы о нём кончились.
fn open_sample_file(
    name: &str,
    file: &str,
    text: &str,
    size: (usize, usize),
) -> Option<(MeasuredWindow, PathBuf)> {
    let (root, state) = measure::create_project(name, &[(file, text)]);
    let path = root.join(file);
    let mut rig = MeasuredWindow::new(&root, &state, size);
    rig.open(&path);
    if !rig.run_until(|rig| rig.is_shown(&path)) {
        println!("{file}: не показан");
        return None;
    }
    rig.run_until_idle();

    Some((rig, path))
}

/// Кадр окна 1920x1013 на файлах в 300 тыс. строк, широких строках и длинных строках:
/// прокрутка, страница, прыжок, сдвиг вбок, правка.
pub(super) fn frames() -> Vec<Measure> {
    let mut out = Vec::new();
    for (index, (kind, content)) in measure::frame_files().into_iter().enumerate() {
        let name = format!("frames-{index}");
        let Some((mut rig, path)) = open_sample_file(&name, "frames.rs", &content, SIZE) else {
            continue;
        };
        drop(content);
        let view = rig.bench.exec.read::<Viewport>(&path).cloned();
        let Some(view) = view else {
            continue;
        };
        let (lines, page) = (view.total as f64, view.rows.len() as f64);
        let mut row = |name: &str, times, by| {
            out.push(Measure::of(format!("{kind}, {name}"), times, BUDGET, by));
        };
        for (name, step, by) in [
            ("доезд", 0.3, Percentile::P99),
            ("скролл", 3.3, Percentile::P99),
            ("страница", page, Percentile::P50),
            ("прыжок", 7919.5 * 131.0, Percentile::P50),
        ] {
            let times = (0..FRAMES)
                .map(|_| {
                    let top = rig.top(&path);
                    let target = (top + step) % lines;
                    rig.timed(|rig| rig.edit(&path, Command::Scroll(target - top)))
                })
                .collect();
            row(name, times, by);
        }
        // Прокрутка вбок туда и обратно в пределах длины строки.
        let room = (measure::SAMPLE_LINE.chars().count() * line_repeats(index)) as f64 - 60.0;
        let mut step = 3.3;
        let times = (0..FRAMES)
            .map(|_| {
                if !(0.0..=room).contains(&(rig.left(&path) + step)) {
                    step = -step;
                }
                rig.timed(|rig| rig.edit(&path, Command::ScrollSideways(step)))
            })
            .collect();
        row("вбок", times, Percentile::P99);
        // Страница при области просмотра, сдвинутой к концу строк: все строки кадра новые.
        let left = rig.left(&path);
        rig.edit(&path, Command::ScrollSideways(room - left));
        let times = (0..FRAMES)
            .map(|_| {
                let top = rig.top(&path);
                let target = (top + page) % lines;
                rig.timed(|rig| rig.edit(&path, Command::Scroll(target - top)))
            })
            .collect();
        row("страница при сдвиге", times, Percentile::P50);
        // Правка в середине файла: сначала при сдвиге к концу строк, затем без сдвига. Команда, как
        // у рабочего редактора, а не нажатие: область за курсором не идёт (нажатие - `live`).
        let middle = (lines / 2.0) as usize;
        let top = rig.top(&path);
        rig.edit(&path, Command::Scroll(middle as f64 - top));
        let caret_position = TextPosition {
            line: middle + 5,
            column: 10,
        };
        let select = false;
        rig.edit(
            &path,
            Command::SetCaret {
                caret_position,
                select,
            },
        );
        for name in ["правка при сдвиге", "правка"] {
            let mut times = Vec::new();
            for _ in 0..FRAMES {
                times.push(rig.timed(|rig| rig.edit(&path, Command::Type("я".into()))));
                rig.run_until_idle();
            }
            row(name, times, Percentile::P50);
            let left = rig.left(&path);
            rig.edit(&path, Command::ScrollSideways(-left));
        }
    }

    out
}

/// Во сколько строк замера длина строки файла кадра `index`.
fn line_repeats(index: usize) -> usize {
    [1, 30, 3_000][index]
}

/// Окно поиска по проекту на кадре 1440x900: тень окна первая (маска строится) и из кэша по
/// месту настоящего окна, затемнение вокруг него - нарисованным им самим.
pub(super) fn dialog_frames() -> Vec<Measure> {
    let (root, state) = measure::create_project("floats", &[("a.rs", "fn main() {}\n")]);
    let mut rig = MeasuredWindow::new(&root, &state, DIALOG_WINDOW_SIZE);
    rig.run_until_idle();
    rig.act(KeyAction::FindProject);
    rig.run_until_idle();
    let shadow = (rig.bench.exec.frame().flat_map(DrawList::items)).find_map(|item| match *item {
        Item::Shadow {
            edges: (left, right),
            top,
            height,
            shape: shape @ FloatingShape::Dialog,
        } => Some((
            Rect {
                left,
                top,
                width: right - left,
                height,
            },
            shape,
        )),
        _ => None,
    });
    let scrim = rig
        .bench
        .exec
        .frame()
        .find(|list| (list.items().iter()).any(|item| matches!(item, Item::Scrim { .. })));
    let (Some((rect, shape)), Some(scrim)) = (shadow, scrim.cloned()) else {
        println!("окно поиска по проекту: нет тени или затемнения");
        return Vec::new();
    };
    let views = rig.bench.exec.views();
    let (style, fonts) = (views.style(), views.fonts());
    let mut float = DrawList::default();
    Painter {
        out: &mut float,
        style,
        fonts,
    }
    .float(rect, shape);
    let mut pixels = vec![0x202020_u32; DIALOG_WINDOW_SIZE.0 * DIALOG_WINDOW_SIZE.1];
    let mut raster = Raster::default();
    let mut draw =
        |list: &DrawList| raster.draw(list, (style, fonts), &mut pixels, DIALOG_WINDOW_SIZE);
    let first = time(|| draw(&float));
    let cached = (0..100).map(|_| time(|| draw(&float))).collect();
    let shade = (0..100).map(|_| time(|| draw(&scrim))).collect();
    let name = |what: &str| format!("окно {:.0}x{}, {what}", rect.width, rect.height);

    vec![
        Measure::of(
            name("первое с маской тени"),
            vec![first],
            FIRST_SHADOW_BUDGET,
            Percentile::P50,
        ),
        Measure::of(
            name("тень из кэша"),
            cached,
            CACHED_SHADOW_BUDGET,
            Percentile::P99,
        ),
        Measure::of(name("затемнение"), shade, BACKDROP_BUDGET, Percentile::P99),
    ]
}

/// Перенос строк файла в 300 тыс. строк, каждая десятая - длинная: включение и выключение
/// командой, смена ширины окна, прокрутка, набор и вставка строк.
pub(super) fn wrap() -> Vec<Measure> {
    let Some((mut rig, path)) = open_sample_file("wrap", "wrap.txt", &measure::wrap_text(), SIZE)
    else {
        return Vec::new();
    };
    let (mut on, mut off) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        on.push(rig.timed(|rig| rig.bench.exec.send(TextsMsg::Wrap)));
        off.push(rig.timed(|rig| rig.bench.exec.send(TextsMsg::Wrap)));
    }
    rig.bench.exec.send(TextsMsg::Wrap);
    let window = |width| WindowView {
        width,
        height: SIZE.1 as f64,
        scale: 1.0,
        maximized: false,
        focused: true,
    };
    // Ширина текста - 80 и 100 колонок окна 1920 точек.
    let widths = (0..10)
        .map(|step| {
            let width = SIZE.0 as f64 - f64::from(step % 2) * 400.0;
            rig.timed(|rig| rig.bench.exec.window(window(width)))
        })
        .collect();
    rig.bench.exec.window(window(SIZE.0 as f64));
    let top = rig.top(&path);
    rig.edit(&path, Command::Scroll(150_000.0 - top));
    let scroll = (0..100)
        .map(|_| rig.timed(|rig| rig.edit(&path, Command::Scroll(1.0))))
        .collect();
    let caret_position = TextPosition {
        line: 150_000,
        column: 4,
    };
    let select = false;
    rig.edit(
        &path,
        Command::SetCaret {
            caret_position,
            select,
        },
    );
    let mut typed = Vec::new();
    for _ in 0..100 {
        typed.push(rig.timed(|rig| rig.type_text("x")));
        rig.run_until_idle();
    }
    let inserted = (0..100)
        .map(|_| rig.timed(|rig| rig.edit(&path, Command::Insert("a\nb\n".into()))))
        .collect();
    let name = |what: &str| format!("перенос, {what}");

    vec![
        Measure::of(name("включение"), on, WRAP, Percentile::P50),
        Measure::of(name("выключение"), off, WRAP, Percentile::P50),
        Measure::of(name("смена ширины"), widths, WRAP, Percentile::P50),
        Measure::of(name("кадр прокрутки"), scroll, BUDGET, Percentile::P99),
        Measure::of(name("набор буквы"), typed, BUDGET, Percentile::P99),
        Measure::of(name("вставка строк"), inserted, BUDGET, Percentile::P99),
    ]
}
