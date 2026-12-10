//! Замеры времени отрисовки для инструмента замеров (`pepe --measure`, feature `measure`):
//! кадр редактора на больших файлах и поднятые поверхности. Строка замера - `Measure`.

use std::{sync::Arc, time::Instant};

use pepe_core::{Buffer, Command, Cursor, Editor};

use super::kit::Elevation;
use super::{Area, Canvas, Painter, Rect, TextDecorations, page};
use crate::semantic::Token;
use crate::syntax::{Class, Span};

/// Бюджет кадра при 120 Гц, мс.
pub const BUDGET: f64 = 8.3;
/// Окно с тенью из кэша, мс: полкадра.
const FLOAT: f64 = BUDGET / 2.0;
/// Первое окно: маска тени строится заново, мс: два кадра.
const FIRST_FLOAT: f64 = BUDGET * 2.0;
/// Затемнение вокруг окна, мс: полкадра.
const SCRIM: f64 = BUDGET / 2.0;
/// Повторов на замер кадра.
const FRAMES: usize = 300;

/// По какому значению замер сравнивается с порогом.
#[derive(Clone, Copy)]
pub enum By {
    /// Медиана: одиночные кадры (страница, прыжок, правка).
    P50,
    /// 99-й процентиль: кадры подряд (прокрутка), в бюджет должен попасть почти каждый.
    P99,
}

/// Строка замера: время в мс, порог и по какому значению судят.
pub struct Measure {
    pub name: String,
    pub p50: f64,
    pub p99: f64,
    pub limit: f64,
    pub by: By,
}

impl Measure {
    /// Замер по временам `times` в мс.
    pub fn of(name: String, mut times: Vec<f64>, limit: f64, by: By) -> Self {
        times.sort_by(f64::total_cmp);
        let count = times.len();
        let (p50, p99) = (times[count / 2], times[count * 99 / 100]);

        Self {
            name,
            p50,
            p99,
            limit,
            by,
        }
    }

    pub fn fits(&self) -> bool {
        match self.by {
            By::P50 => self.p50 < self.limit,
            By::P99 => self.p99 < self.limit,
        }
    }
}

/// Время `work` в мс.
pub fn time(work: impl FnOnce()) -> f64 {
    let started = Instant::now();
    work();

    started.elapsed().as_secs_f64() * 1e3
}

/// Кадр редактора 1920x1013 на файлах в 300 тыс. строк, широких строках и длинных строках с
/// токенами: прокрутка, страница, прыжок, сдвиг вбок, правка.
pub fn frames() -> Vec<Measure> {
    let (width, height) = (1920, 1013);
    let line = "    let value = compute(index, &mut state); // комментарий к строке";
    let files = [
        ("обычные строки", format!("{line}\n").repeat(300_000)),
        (
            "строки шире окна",
            format!("{}\n", line.repeat(30)).repeat(10_000),
        ),
        // Токены по всей длине: наложение не должно идти по всей строке.
        (
            "длинные строки с токенами",
            format!("{}\n", line.repeat(3_000)).repeat(300),
        ),
    ];
    let mut pixels = vec![0; width * height];
    let page = page(height, 1.0) as f64;
    let mut out = Vec::new();
    for (kind, content) in files {
        let mut painter = Painter::new();
        let mut editor = editor(&content);
        let lines = editor.buffer().line_count() as f64;
        let decor = decorations(&editor, line.chars().count());
        let paint = |painter: &mut Painter, editor: &Editor, pixels: &mut [u32]| {
            let area = Area {
                left: 0,
                top: 0,
                width,
                height,
            };
            let canvas = &mut Canvas::new(pixels, width, area);
            painter.pane(canvas, 1.0, (Some(editor), &decor, None, None), true);
        };
        let mut row = |name: &str, times, by| {
            out.push(Measure::of(format!("{kind}, {name}"), times, BUDGET, by));
        };
        for (name, step, by) in [
            ("доезд", 0.3, By::P99),
            ("скролл", 3.3, By::P99),
            ("страница", page, By::P50),
            ("прыжок", 7919.5 * 131.0, By::P50),
        ] {
            let times = (0..FRAMES)
                .map(|_| {
                    let target = (editor.top() + step) % lines;
                    editor.apply(Command::Scroll(target - editor.top()));
                    time(|| {
                        painter.begin();
                        paint(&mut painter, &editor, &mut pixels);
                    })
                })
                .collect();
            row(name, times, by);
        }
        // Прокрутка вбок туда и обратно в пределах длины строки.
        let room = editor.buffer().line_len(0) as f64 - 60.0;
        let mut step = 3.3;
        let times = (0..FRAMES)
            .map(|_| {
                if !(0.0..=room).contains(&(editor.left() + step)) {
                    step = -step;
                }
                editor.apply(Command::Shift(step));
                time(|| {
                    painter.begin();
                    paint(&mut painter, &editor, &mut pixels);
                })
            })
            .collect();
        row("вбок", times, By::P99);
        // Страница при области просмотра, сдвинутой к концу строк: все строки кадра новые.
        editor.apply(Command::Shift(room - editor.left()));
        let times = (0..FRAMES)
            .map(|_| {
                let target = (editor.top() + page) % lines;
                editor.apply(Command::Scroll(target - editor.top()));
                time(|| {
                    painter.begin();
                    paint(&mut painter, &editor, &mut pixels);
                })
            })
            .collect();
        row("страница при сдвиге", times, By::P50);
        // Правка в середине файла: сначала при сдвиге к концу строк, затем без сдвига.
        let middle = (lines / 2.0) as usize;
        editor.apply(Command::Scroll(middle as f64 - editor.top()));
        let cursor = Cursor {
            line: middle + 5,
            column: 10,
        };
        editor.apply(Command::Place {
            cursor,
            select: false,
        });
        for name in ["правка при сдвиге", "правка"] {
            let times = (0..FRAMES)
                .map(|_| {
                    time(|| {
                        editor.apply(Command::Type("я".into()));
                        paint(&mut painter, &editor, &mut pixels);
                    })
                })
                .collect();
            row(name, times, By::P50);
            editor.apply(Command::Shift(-editor.left()));
        }
    }

    out
}

/// Окно 1160x740 с тенью на кадре 1440x900: первое (маска тени строится), из кэша, затемнение.
pub fn floats() -> Vec<Measure> {
    let (width, height) = (1440, 900);
    let mut pixels = vec![0x202020_u32; width * height];
    let area = Area {
        left: 0,
        top: 0,
        width,
        height,
    };
    let rect = Rect {
        left: 140.0,
        top: 60,
        width: 1160.0,
        height: 740,
    };
    let mut painter = Painter::new();
    let first = time(|| {
        let canvas = &mut Canvas::new(&mut pixels, width, area);
        painter.float(canvas, 1.0, rect, Elevation::High);
    });
    let cached = (0..100)
        .map(|_| {
            time(|| {
                let canvas = &mut Canvas::new(&mut pixels, width, area);
                painter.float(canvas, 1.0, rect, Elevation::High);
            })
        })
        .collect();
    let scrim = (0..100)
        .map(|_| {
            time(|| {
                let canvas = &mut Canvas::new(&mut pixels, width, area);
                painter.scrim(canvas, 1.0, Some((rect, Elevation::High)));
            })
        })
        .collect();
    let name = |what: &str| format!("окно 1160x740, {what}");

    vec![
        Measure::of(
            name("первое с маской тени"),
            vec![first],
            FIRST_FLOAT,
            By::P50,
        ),
        Measure::of(name("тень из кэша"), cached, FLOAT, By::P99),
        Measure::of(name("затемнение"), scrim, SCRIM, By::P99),
    ]
}

/// Редактор над текстом `content`, записанным во временный файл.
pub fn editor(content: &str) -> Editor {
    let path = std::env::temp_dir().join(format!("pepe-measure-{}", std::process::id()));
    std::fs::write(&path, content).expect("временный файл замера");
    let buffer = Buffer::open(&path).expect("временный файл замера");
    std::fs::remove_file(&path).ok();

    Editor::new(buffer)
}

/// Подсветка, токены сервера на каждом повторе `line` и замечание на каждой строке.
fn decorations(editor: &Editor, line: usize) -> TextDecorations {
    let count = editor.buffer().line_count();
    let spans: Arc<[Span]> = [
        (4, 7, Class::Keyword),
        (16, 23, Class::Function),
        (43, 80, Class::Comment),
    ]
    .into();
    let token = |line, start, length| Token {
        line,
        start,
        length,
        class: Class::Type,
    };
    let tokens = (0..count).flat_map(|index| {
        let repeats = editor.buffer().line_len(index) / line;
        (0..repeats.max(1)).flat_map(move |at| {
            let at = at * line;
            [token(index, at + 8, 5), token(index, at + 24, 5)]
        })
    });

    TextDecorations {
        tints: Some(Arc::new(vec![spans; count])),
        tokens: Some(tokens.collect()),
        problems: Arc::new((0..count).map(|line| (line, 4, 7, line % 2 == 0)).collect()),
        ..TextDecorations::default()
    }
}
