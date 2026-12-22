//! Сколько работы делает одно событие ввода: сколько видов, раскладок, строк текста и элементов
//! рисования оно пересчитывает. От скорости машины это не зависит, поэтому проверяется верхняя
//! граница.

use std::{collections::BTreeMap, time::Duration};

use pepe_ui::draw::{
    DrawList,
    parts::settings_area,
    work_counts::{CountedLayout, take_work_counts},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{
        ComponentId, ViewId,
        input::Button,
        place_of,
        view::{AreaId, AreaKey, EDITOR, Point},
    },
    texts::view::Viewport,
};

/// Верхние границы работы одного события.
struct Limits {
    views: usize,
    laid_lines: usize,
    drawn_items: usize,
    layouts: &'static [(CountedLayout, usize)],
}

/// Набор буквы заново раскладывает не больше видимых строк.
const TYPING: Limits = Limits {
    views: 18,
    laid_lines: VISIBLE_ROWS,
    drawn_items: 140,
    layouts: &[(CountedLayout::TabBar, 2), (CountedLayout::CodeRows, 5)],
};
/// Щелчок колеса заново раскладывает только строки, которые он показал, и их номера.
const WHEEL: Limits = Limits {
    views: 14,
    laid_lines: 2 * WHEEL_ROWS + 2,
    drawn_items: 140,
    layouts: &[(CountedLayout::TabBar, 2), (CountedLayout::CodeRows, 7)],
};
/// Кадр плавной прокрутки видов не меняет.
const WHEEL_FRAME: Limits = Limits {
    views: 0,
    laid_lines: 2 * WHEEL_ROWS,
    drawn_items: 140,
    layouts: &[(CountedLayout::TabBar, 2), (CountedLayout::CodeRows, 4)],
};
/// Перетаскивание экрана настроек за шапку или за край не раскладывает текст совсем и не собирает
/// таблицу клавиш.
const SETTINGS_DRAG: Limits = Limits {
    views: 5,
    laid_lines: 0,
    drawn_items: 600,
    layouts: &[
        (CountedLayout::Settings, 6),
        (CountedLayout::KeysTable, 0),
        (CountedLayout::TabBar, 2),
        (CountedLayout::CodeRows, 2),
    ],
};
/// Изменение размера экрана настроек заново раскладывает только надписи, которые укорочены под
/// ширину, а таблицу клавиш не собирает.
const SETTINGS_RESIZE: Limits = Limits {
    laid_lines: 0,
    ..SETTINGS_DRAG
};
/// Перетаскивание окошка вопроса за шапку.
const DIALOG_DRAG: Limits = Limits {
    views: 4,
    laid_lines: 0,
    drawn_items: 110,
    layouts: &[
        (CountedLayout::Dialog, 7),
        (CountedLayout::TabBar, 2),
        (CountedLayout::CodeRows, 2),
    ],
};
/// Перетаскивание границы панели файлов заново раскладывает надписи, которые укорочены под её
/// ширину, но не строки текста.
const DIVIDER_DRAG: Limits = Limits {
    views: 30,
    laid_lines: 3,
    drawn_items: 140,
    layouts: &[(CountedLayout::TabBar, 4), (CountedLayout::CodeRows, 7)],
};

/// Рядов текста в окне сценария.
const VISIBLE_ROWS: usize = 15;
/// Рядов, на которые прокручивает щелчок колеса.
const WHEEL_ROWS: usize = 3;
const LINES: usize = 100_000;

/// Работа, которую сделало одно событие.
#[derive(Debug)]
struct Work {
    frames: usize,
    views: BTreeMap<ViewId, usize>,
    layouts: BTreeMap<CountedLayout, usize>,
    laid_lines: usize,
    /// Сколько элементов в списках рисования последнего кадра.
    drawn_items: usize,
}

fn work_of(h: &mut Harness, event: impl FnOnce(&mut Harness)) -> Work {
    let frames_before = h.exec.frame_count();
    h.exec.counts = Default::default();
    take_work_counts();
    event(h);
    let counts = take_work_counts();

    Work {
        frames: h.exec.frame_count() - frames_before,
        views: std::mem::take(&mut h.exec.counts.views),
        layouts: counts.layouts,
        laid_lines: counts.laid_lines,
        drawn_items: h.exec.frame().map(DrawList::items).map(<[_]>::len).sum(),
    }
}

/// Событие нарисовало один кадр, и работы в нём не больше `limits`.
fn assert_within_limits(work: &Work, limits: &Limits) {
    assert_eq!(work.frames, 1, "кадров: {work:?}");
    let probes = [ComponentId::EchoProbe, ComponentId::ObserverProbe];
    let views = (work.views.iter())
        .filter(|(view, _)| (view.publisher()).is_none_or(|publisher| !probes.contains(&publisher)))
        .map(|(_, count)| count);
    assert!(views.sum::<usize>() <= limits.views, "виды: {work:?}");
    assert!(work.laid_lines <= limits.laid_lines, "строки: {work:?}");
    assert!(
        work.drawn_items <= limits.drawn_items,
        "рисование: {work:?}"
    );
    for (layout, count) in &work.layouts {
        let limit = limits.layouts.iter().find(|(kind, _)| kind == layout);
        let limit = limit.map_or(0, |(_, limit)| *limit);
        assert!(*count <= limit, "раскладка {layout:?}: {work:?}");
    }
}

fn open_big_file(h: &mut Harness) {
    let text: String = (0..LINES).map(|line| format!("строка {line}\n")).collect();
    h.rewrite("big.txt", &text);
    h.open("big.txt", false);
    h.settle();
    let rows = h.see::<Viewport>(&h.path("big.txt")).unwrap().rows.len();
    assert_eq!(rows, VISIBLE_ROWS);
}

/// Тянет левой кнопкой от `from` и сравнивает работу каждого движения с `limits`.
fn drag(h: &mut Harness, start: Point, limits: &Limits) {
    h.exec.move_pointer(start);
    h.exec.press(start, Button::Left);
    for offset in [3.0, 7.0, 40.0] {
        let point = Point {
            x: start.x + offset,
            y: start.y + offset,
        };
        let work = work_of(h, |h| h.exec.move_pointer(point));
        assert_within_limits(&work, limits);
    }
    h.exec.release(start, Button::Left);
    // Пауза, чтобы следующее нажатие не стало двойным.
    h.advance_and_wake(Duration::from_secs(1));
}

#[test]
fn letter_in_a_big_file_lays_out_no_more_than_the_visible_lines() {
    in_both_orders(&[], |h| {
        open_big_file(h);
        for letter in ["x", "y", "z"] {
            let work = work_of(h, |h| h.key(letter));
            assert_within_limits(&work, &TYPING);
        }
    });
}

#[test]
fn wheel_lays_out_only_the_lines_it_shows() {
    in_both_orders(&[], |h| {
        open_big_file(h);
        let at = h.at(&h.text_area("big.txt"), 0, 0);
        h.exec.move_pointer(at);
        for _ in 0..3 {
            let work = work_of(h, |h| h.wheel(at, 1.0));
            assert_within_limits(&work, &WHEEL);
            let work = work_of(h, |h| h.advance_and_wake(Duration::from_millis(16)));
            assert_within_limits(&work, &WHEEL_FRAME);
        }
    });
}

#[test]
fn settings_drag_lays_out_no_text_and_does_not_multiply_key_tables() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        h.resize(1400.0, 900.0);
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        let area = settings_area((1400, 900), 1.0);
        let header = Point {
            x: area.left as f64 + 100.0,
            y: area.top as f64 + 10.0,
        };
        // Сначала открыт раздел "Вид", затем "Клавиши".
        for _ in 0..2 {
            drag(h, header, &SETTINGS_DRAG);
            // Двойное нажатие возвращает экран в середину окна.
            h.click_times(
                Point {
                    x: header.x + 40.0,
                    y: header.y + 40.0,
                },
                Button::Left,
                2,
            );
            h.advance_and_wake(Duration::from_secs(1));
            h.key("Tab");
        }
    });
}

#[test]
fn settings_resize_does_not_rebuild_the_key_table() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        h.resize(1400.0, 900.0);
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        let area = settings_area((1400, 900), 1.0);
        let corner = Point {
            x: area.left as f64 + 1.0,
            y: area.top as f64 + 1.0,
        };
        for _ in 0..2 {
            drag(h, corner, &SETTINGS_RESIZE);
            // Двойное нажатие по шапке возвращает место и размер.
            let header = Point {
                x: corner.x + 140.0,
                y: corner.y + 50.0,
            };
            h.click_times(header, Button::Left, 2);
            h.advance_and_wake(Duration::from_secs(1));
            h.key("Tab");
        }
    });
}

#[test]
fn dialog_drag_lays_out_no_text() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+W");
        let dialog = AreaKey::new(ComponentId::Popup, AreaId::Modal);
        let place = place_of(&h.exec, &dialog).unwrap();
        let header = Point {
            x: place.x + 150.0,
            y: place.y + 8.0,
        };
        drag(h, header, &DIALOG_DRAG);
    });
}

#[test]
fn divider_drag_in_a_big_file_keeps_the_laid_out_lines() {
    in_both_orders(&[], |h| {
        open_big_file(h);
        let divider = Point {
            x: place_of(&h.exec, &EDITOR).unwrap().x - 3.0,
            y: 200.0,
        };
        drag(h, divider, &DIVIDER_DRAG);
    });
}
