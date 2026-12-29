//! Сценарии поля слева в сравнении: номера, знак изменения, значок свёртки и текст не лежат друг на
//! друге, а текст всех строк начинается на одном месте.

use pepe_lib::config::settings::FONT_SIZES;
use pepe_ui::draw::{
    Icon,
    draw_log::{self, Bounds, DrawnItem, Kind},
    parts::{DiffHeaderSpot, DiffTabSpot},
};

use super::{
    git_diffs::{click, compare, page},
    harness::Harness,
    vcs::{both_repo, refresh, review_window},
};
use crate::exec::{
    place_of,
    view::{AreaKey, Point, Window, WindowView},
};

const SCALES: [f64; 4] = [1.0, 1.25, 1.5, 2.0];
const SIZE: (f64, f64) = (2400.0, 2400.0);

/// Прежний и новый текст: перед изменением стоит `line_count` строк. В новом есть вложенные блоки,
/// и у первых их строк стоят и знак, и значок свёртки.
fn texts(line_count: usize) -> (String, String) {
    let head = format!("<?php\n{}$a = [\n", "$b = 1;\n".repeat(line_count));
    let added = "'c' => [\n'd' => [\n1,\n],\n],\n";

    (
        format!("{head}'old' => 1,\n];\n"),
        format!("{head}{added}];\n"),
    )
}

/// Нарисованное в области `area`.
fn drawn_in(h: &mut Harness, area: &AreaKey) -> Vec<DrawnItem> {
    let window = *h.see::<Window>(&()).unwrap();
    let size = (window.width as usize, window.height as usize);
    let place = place_of(&h.exec, area).unwrap();
    let mut points = vec![0; size.0 * size.1];
    let mut items = draw_log::drawn_by(|| h.exec.raster(&mut points, size));
    items.retain(|item| {
        place.contains(Point {
            x: item.bounds.left.into(),
            y: item.bounds.top.into(),
        })
    });

    items
}

fn is_in_row(one: Bounds, other: Bounds) -> bool {
    one.top < other.bottom && other.top < one.bottom
}

/// Сверяет поле в каждом ряду со знаком. Возвращает, сколько в области знаков и сколько из них
/// стоит в одном ряду со значком свёртки.
fn check_gutter(h: &mut Harness, area: &AreaKey, case: &str) -> (usize, usize) {
    let items = drawn_in(h, area);
    let labels = || {
        items.iter().filter_map(|item| match &item.kind {
            Kind::Text { text, .. } => Some((&**text, item.bounds)),
            _ => None,
        })
    };
    let chevrons = || {
        let chevrons = items
            .iter()
            .filter(|item| item.kind == Kind::Icon(Icon::ChevronDown));

        chevrons.map(|item| item.bounds)
    };
    let code_lefts = |text: &str| -> Vec<f32> {
        let lines = labels().filter(|(label, _)| *label == text);

        lines.map(|(_, bounds)| bounds.left).collect()
    };
    let (mut sign_count, mut chevron_count) = (0, 0);
    for (_, sign) in labels().filter(|(text, _)| ["+", "−"].contains(text)) {
        sign_count += 1;
        let row = labels()
            .filter(|(text, bounds)| !["+", "−"].contains(text) && is_in_row(*bounds, sign));
        let row: Vec<(&str, Bounds)> = row.collect();
        for (text, bounds) in &row {
            assert!(
                bounds.right <= sign.left || bounds.left >= sign.right,
                "{case}: знак {sign:?} лежит на {text:?} {bounds:?}"
            );
        }
        for chevron in chevrons().filter(|chevron| is_in_row(*chevron, sign)) {
            chevron_count += 1;
            assert!(
                sign.right <= chevron.left,
                "{case}: знак {sign:?}, значок свёртки {chevron:?}"
            );
            for (text, bounds) in &row {
                assert!(
                    bounds.right <= sign.left || bounds.left >= chevron.right,
                    "{case}: значок свёртки {chevron:?} лежит на {text:?} {bounds:?}"
                );
            }
        }
    }
    // Строка со значком и знаком, строка с одним знаком и строка без них.
    let lefts: Vec<f32> = (["'c' => [", "1,", "];"].iter())
        .filter_map(|text| code_lefts(text).last().copied())
        .collect();
    assert_eq!(lefts.len(), 3, "{case}: строки видны");
    assert!(
        lefts.iter().all(|left| *left == lefts[0]),
        "{case}: текст сдвинут: {lefts:?}"
    );

    (sign_count, chevron_count)
}

/// Проверяет поле во всех масштабах и с самым крупным кодом.
fn check_scales(h: &mut Harness, area: &AreaKey, case: &str, expected: (usize, usize)) {
    for code_size in [None, Some(*FONT_SIZES.end())] {
        h.configure(|settings| settings.code_size = code_size);
        for scale in SCALES {
            h.exec.window(WindowView {
                width: SIZE.0,
                height: SIZE.1,
                scale,
                maximized: false,
                focused: true,
            });
            h.settle();
            let case = format!("{case}, масштаб {scale}, код {code_size:?}");
            assert_eq!(check_gutter(h, area, &case), expected, "{case}");
        }
    }
}

#[test]
fn sign_and_fold_icon_of_a_request_stand_apart() {
    // Номера из 1-6 цифр.
    for (digits, line_count) in [
        (1, 0),
        (2, 10),
        (3, 100),
        (4, 1000),
        (5, 10_000),
        (6, 100_000),
    ] {
        pepe_core::local_revisions(1);
        let (old, new) = texts(line_count);
        let mut h = review_window(&[("a.php", &old)], &[("a.php", &new)], digits % 2 == 0);
        let area = h.text_area("a.php");
        // Удалена одна строка, добавлено пять, и с двух из них начинаются блоки.
        check_scales(&mut h, &area, &format!("цифр {digits}"), (6, 2));
        h.check();
    }
}

/// Изменения перед коммитом: в одной колонке и рядом.
#[test]
fn sign_of_a_comparison_stands_apart_from_the_numbers_and_the_text() {
    for line_count in [0, 100_000] {
        let (old, new) = texts(line_count);
        both_repo(&[("a.php", &old)], |h| {
            h.resize(SIZE.0, SIZE.1);
            std::fs::write(h.path("a.php"), &new).unwrap();
            refresh(h);
            compare(h);
            let area = page(h);
            for view in [DiffHeaderSpot::Unified, DiffHeaderSpot::Split] {
                click(h, DiffTabSpot::Header(view));
                let case = format!("{view:?}, строк {line_count}");
                check_scales(h, &area, &case, (6, 0));
                h.configure(|settings| settings.code_size = None);
                h.resize(SIZE.0, SIZE.1);
                h.settle();
            }
        });
    }
}
