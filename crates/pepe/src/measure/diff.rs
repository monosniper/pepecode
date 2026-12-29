//! Замеры сравнения: сопоставление версий и кадр вкладки на файле в 10 тыс. строк, где изменена
//! каждая пятая и всё развёрнуто.

use std::path::Path;

use pepe_core::{Buffer, diff};
use pepe_ui::{
    draw::{
        DEFAULT_STYLE, DrawList, Fonts, Raster,
        parts::{DiffSide, DiffSpot, DiffView, Painter, diff_row_edges, diff_rows},
    },
    measure::{BUDGET, FRAMES, Measure, Percentile, php_class, time},
};

const SIZE: (usize, usize) = (1920, 1013);
const LINES: usize = 10_000;
/// Сопоставление версий, мс: отметки успевают за набором.
const COMPARISON: f64 = 50.0;

pub(super) fn rows() -> Vec<Measure> {
    let old_text = php_class(LINES);
    let new_text: Vec<String> = (old_text.lines().enumerate())
        .map(|(index, line)| match index % 5 {
            0 => format!("{} // {index}", line.replace("function", "static function")),
            _ => line.to_owned(),
        })
        .collect();
    let read = |text: &str| Buffer::decoded(Path::new("a.php"), text.as_bytes(), None).snapshot();
    let (old, new) = (read(&old_text), read(&new_text.join("\n")));
    let mut changes = Vec::new();
    let compare_times = (0..30)
        .map(|_| time(|| changes = diff::line_changes(&old, &new)))
        .collect();
    let mut out = vec![Measure::of(
        format!("сравнение, {} строк", old.line_count()),
        compare_times,
        COMPARISON,
        Percentile::P99,
    )];
    let (style, mut fonts) = (&DEFAULT_STYLE, Fonts::new());
    let mut pixels = vec![0; SIZE.0 * SIZE.1];
    for (is_split, name) in [(false, "одной колонкой"), (true, "рядом")] {
        let counts = (old.line_count(), new.line_count());
        let rows = diff_rows(&changes, counts, is_split, |_| true);
        let edges = diff_row_edges(style, &rows);
        let height = edges.last().map_or(0.0, |edges| edges.1);
        let mut raster = Raster::default();
        for (step_name, step) in [("скролл", 66.0), ("страница", SIZE.1 as f64)] {
            let mut top = 0.0;
            let times = (0..FRAMES).map(|_| {
                top = (top + step) % (height - SIZE.1 as f64);
                time(|| {
                    fonts.next_frame();
                    let view = DiffView {
                        old: DiffSide {
                            text: &old,
                            colors: None,
                        },
                        new: DiffSide {
                            text: &new,
                            colors: None,
                        },
                        first_line: 0,
                        rows: &rows,
                        edges: &edges,
                        is_split,
                        top,
                        left: 0.0,
                        tab_width: 4,
                        revert_label: Some("Откатить"),
                        hovered: Some(DiffSpot::Change(changes.len() / 2)),
                        removed_note: None,
                    };
                    let mut list = DrawList::default();
                    let painter = &mut Painter {
                        out: &mut list,
                        style,
                        fonts: &fonts,
                    };
                    view.paint(painter, SIZE);
                    raster.draw(&list, (style, &fonts), &mut pixels, SIZE);
                })
            });
            let times = times.collect();
            let name = format!("сравнение {name}, {step_name}");
            out.push(Measure::of(name, times, BUDGET, Percentile::P99));
        }
    }

    out
}
