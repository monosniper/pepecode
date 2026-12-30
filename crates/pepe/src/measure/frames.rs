//! Замеры кадра: большие файлы, окошки, перенос строк. Шаг - сообщение или нажатие; время - его
//! обработка исполнителем и рисование кадра.

use std::path::PathBuf;

use pepe_core::{Command, TextPosition};
use pepe_ui::keys::KeyAction;
use pepe_ui::{
    draw::{DrawList, FloatingShape, Item, Raster, Rect, parts::Painter},
    measure::{self, BUDGET, FRAMES, Measure, Percentile, WRAP, time},
};

use super::{MAX_WAIT, MeasuredWindow};
use crate::{
    exec::view::WindowView,
    texts::{msg::TextsMsg, view::Viewport},
};

const SIZE: (usize, usize) = (1920, 1013);
const DIALOG_WINDOW_SIZE: (usize, usize) = (1440, 900);
/// Окошко с тенью из кэша, мс: полкадра, остальное время - его содержимому.
const CACHED_SHADOW_BUDGET: f64 = BUDGET / 2.0;
/// Затемнение вокруг окошка, мс: полкадра.
const BACKDROP_BUDGET: f64 = BUDGET / 2.0;

/// Создаёт проект `name` с одним файлом, показывает файл и ждёт конца работ.
fn open_sample_file(
    project_name: &str,
    file: &str,
    text: &str,
    size: (usize, usize),
) -> Option<(MeasuredWindow, PathBuf)> {
    let (root, state) = measure::create_project(project_name, &[(file, text)]);
    let path = root.join(file);
    let mut window = MeasuredWindow::new(&root, &state, size);
    window.open(&path);
    if !window.run_until(|window| window.is_shown(&path)) {
        super::report_incomplete(format_args!("{file}: не показан"));
        return None;
    }
    window.run_until_idle();

    Some((window, path))
}

/// Кадр на файлах в 300 тыс. строк, с широкими и с длинными строками: прокрутка, страница, прыжок,
/// сдвиг вбок, правка.
pub(super) fn frames() -> Vec<Measure> {
    let mut out = Vec::new();
    for (index, (kind, content)) in measure::frame_files().into_iter().enumerate() {
        let line_len = (content.lines().map(|line| line.chars().count()).max()).unwrap_or(0);
        let name = format!("frames-{index}");
        let Some((mut window, path)) = open_sample_file(&name, "frames.rs", &content, SIZE) else {
            continue;
        };
        drop(content);
        let viewport = window.headless.exec.read::<Viewport>(&path).cloned();
        let Some(viewport) = viewport else {
            super::report_incomplete(format_args!("{kind}: у текста нет видимой части"));
            continue;
        };
        let (end, page) = (viewport.max_top, viewport.rows.len() as f64);
        let mut add_measure = |name: &str, times| {
            let name = format!("{kind}, {name}");
            out.push(Measure::of(name, times, BUDGET, Percentile::P99));
        };
        for (name, step) in [
            ("доезд", 0.3),
            ("скролл", 3.3),
            ("страница", page),
            ("прыжок", 7919.5 * 131.0),
        ] {
            let times = (0..FRAMES)
                .map(|_| {
                    let top = window.top(&path);
                    let target_top = (top + step) % end;
                    window.timed(|window| window.edit(&path, Command::Scroll(target_top - top)))
                })
                .collect();
            add_measure(name, times);
        }
        // Прокрутка вбок туда и обратно в пределах длины строки.
        let max_left = line_len as f64 - 60.0;
        let mut step = 3.3;
        let times = (0..FRAMES)
            .map(|_| {
                if !(0.0..=max_left).contains(&(window.left(&path) + step)) {
                    step = -step;
                }
                window.timed(|window| window.edit(&path, Command::ScrollSideways(step)))
            })
            .collect();
        add_measure("вбок", times);
        // Страница, когда текст сдвинут к концу строк: все строки кадра новые.
        let left = window.left(&path);
        window.edit(&path, Command::ScrollSideways(max_left - left));
        let times = (0..FRAMES)
            .map(|_| {
                let top = window.top(&path);
                let target_top = (top + page) % end;
                window.timed(|window| window.edit(&path, Command::Scroll(target_top - top)))
            })
            .collect();
        add_measure("страница при сдвиге", times);
        // Правка в середине файла: сначала при сдвиге к концу строк, затем без сдвига. Правит
        // команда, а не нажатие, поэтому текст за курсором не прокручивается; нажатия замеряет
        // `live`.
        let middle = (viewport.total as f64 / 2.0) as usize;
        let top = window.top(&path);
        window.edit(&path, Command::Scroll(middle as f64 - top));
        let caret_position = TextPosition {
            line: middle + 5,
            column: 10,
        };
        let select = false;
        window.edit(
            &path,
            Command::SetCaret {
                caret_position,
                select,
            },
        );
        for name in ["правка при сдвиге", "правка"] {
            let mut times = Vec::new();
            for _ in 0..FRAMES {
                times.push(window.timed(|window| window.edit(&path, Command::Type("я".into()))));
                window.run_until_idle();
            }
            add_measure(name, times);
            let left = window.left(&path);
            window.edit(&path, Command::ScrollSideways(-left));
        }
    }

    out
}

/// Окошко поиска по проекту в окне 1440x900: тень, для которой строится маска, тень из кэша и
/// затемнение. Место и затемнение берутся из настоящего кадра.
pub(super) fn dialog_frames() -> Vec<Measure> {
    let (root, state) = measure::create_project("floats", &[("a.rs", "fn main() {}\n")]);
    let mut window = MeasuredWindow::new(&root, &state, DIALOG_WINDOW_SIZE);
    window.run_until_idle();
    window.act(KeyAction::FindProject);
    window.run_until_idle();
    let shadow =
        (window.headless.exec.frame().flat_map(DrawList::items)).find_map(|item| match *item {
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
    let backdrop = window
        .headless
        .exec
        .frame()
        .find(|list| (list.items().iter()).any(|item| matches!(item, Item::Scrim(_))));
    let (Some((rect, shape)), Some(backdrop)) = (shadow, backdrop.cloned()) else {
        super::report_incomplete(format_args!(
            "окно поиска по проекту: нет тени или затемнения"
        ));
        return Vec::new();
    };
    let views = window.headless.exec.views();
    let (style, fonts) = (views.style(), views.fonts());
    let mut dialog = DrawList::default();
    Painter {
        out: &mut dialog,
        style,
        fonts,
    }
    .float(rect, shape);
    let mut pixels = vec![0x202020_u32; DIALOG_WINDOW_SIZE.0 * DIALOG_WINDOW_SIZE.1];
    let mut raster = Raster::default();
    let mut draw =
        |list: &DrawList| raster.draw(list, (style, fonts), &mut pixels, DIALOG_WINDOW_SIZE);
    let first_time = time(|| draw(&dialog));
    let cached_times = (0..100).map(|_| time(|| draw(&dialog))).collect();
    let backdrop_times = (0..100).map(|_| time(|| draw(&backdrop))).collect();
    let name = |case: &str| format!("окно {:.0}x{}, {case}", rect.width, rect.height);

    vec![
        Measure::of(
            name("первое с маской тени"),
            vec![first_time],
            BUDGET,
            Percentile::P50,
        ),
        Measure::of(
            name("тень из кэша"),
            cached_times,
            CACHED_SHADOW_BUDGET,
            Percentile::P99,
        ),
        Measure::of(
            name("затемнение"),
            backdrop_times,
            BACKDROP_BUDGET,
            Percentile::P99,
        ),
    ]
}

/// Перенос строк в файле на 300 тыс. строк, где каждая десятая - длинная: включение и выключение,
/// смена ширины окна, итог переноса невидимых строк, прокрутка, набор и вставка строк.
pub(super) fn wrap() -> Vec<Measure> {
    let Some((mut window, path)) =
        open_sample_file("wrap", "wrap.txt", &measure::wrap_text(), SIZE)
    else {
        return Vec::new();
    };
    let (mut enable_times, mut disable_times) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        enable_times.push(window.timed(|window| window.headless.exec.send(TextsMsg::Wrap)));
        disable_times.push(window.timed(|window| window.headless.exec.send(TextsMsg::Wrap)));
    }
    window.headless.exec.send(TextsMsg::Wrap);
    let window_view = |width| WindowView {
        width,
        height: SIZE.1 as f64,
        scale: 1.0,
        maximized: false,
        focused: true,
    };
    // Ширина текста - 80 и 100 колонок окна 1920 точек.
    let widths = |step| SIZE.0 as f64 - f64::from(step % 2) * 400.0;
    let resize_times = (0..100)
        .map(|step| window.timed(|window| window.headless.exec.window(window_view(widths(step)))))
        .collect();
    window.run_until_idle();
    let mut rest_times = Vec::new();
    for step in 0..20 {
        window.headless.exec.window(window_view(widths(step)));
        window.frame();
        window.headless.start_works();
        while window.headless.pending_count() > 0 {
            let Some(finished_work) = window.headless.wait_finished(MAX_WAIT) else {
                super::report_incomplete(format_args!("перенос невидимых строк не кончился"));
                return Vec::new();
            };
            rest_times.push(window.timed(|window| window.headless.deliver(finished_work)));
        }
    }
    window.headless.exec.window(window_view(SIZE.0 as f64));
    window.run_until_idle();
    let top = window.top(&path);
    window.edit(&path, Command::Scroll(150_000.0 - top));
    let scroll_times = (0..100)
        .map(|_| window.timed(|window| window.edit(&path, Command::Scroll(1.0))))
        .collect();
    let caret_position = TextPosition {
        line: 150_000,
        column: 4,
    };
    let select = false;
    window.edit(
        &path,
        Command::SetCaret {
            caret_position,
            select,
        },
    );
    let mut typing_times = Vec::new();
    for _ in 0..100 {
        typing_times.push(window.timed(|window| window.type_text("x")));
        window.run_until_idle();
    }
    let insert_times = (0..100)
        .map(|_| window.timed(|window| window.edit(&path, Command::Insert("a\nb\n".into()))))
        .collect();
    let name = |case: &str| format!("перенос, {case}");

    vec![
        Measure::of(name("включение"), enable_times, WRAP, Percentile::P50),
        Measure::of(name("выключение"), disable_times, WRAP, Percentile::P50),
        Measure::of(name("смена ширины"), resize_times, BUDGET, Percentile::P99),
        Measure::of(
            name("невидимые строки"),
            rest_times,
            BUDGET,
            Percentile::P99,
        ),
        Measure::of(
            name("кадр прокрутки"),
            scroll_times,
            BUDGET,
            Percentile::P99,
        ),
        Measure::of(name("набор буквы"), typing_times, BUDGET, Percentile::P99),
        Measure::of(name("вставка строк"), insert_times, BUDGET, Percentile::P99),
    ]
}
