//! Сценарии пределов: наименьший размер панели при перетаскивании границы, разрезе, броске вкладки и
//! уменьшении окна, а также полоса вкладок узкой панели.

use pepe_ui::draw::layout::{MIN_PANE_HEIGHT, MIN_PANE_WIDTH};
use pepe_ui::{
    draw::parts::{TAB_ROWS, Tone, tab_row_top},
    keys::KeyAction,
    text::{UiText, t},
};

use super::harness::{HEIGHT, Harness, in_both_orders, window};
use crate::{
    exec::{
        input::{Button, CursorIcon, HitSpot},
        place_of,
        view::{AreaKey, Point, Rect, WindowView},
    },
    panes::view::{DropPreview, EDGE_SHARE, SplitLayout, Tabs, pane_limits},
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "а\nб\nв\nг\nд\nе\nж\nз\n"),
    ("b.txt", "б"),
    ("c.txt", "в"),
    ("d.txt", "г"),
];
const NAMES: [&str; 12] = [
    "01.txt", "02.txt", "03.txt", "04.txt", "05.txt", "06.txt", "07.txt", "08.txt", "09.txt",
    "10.txt", "11.txt", "12.txt",
];

const MIN_WIDTH: usize = MIN_PANE_WIDTH as usize;
const MIN_HEIGHT: usize = MIN_PANE_HEIGHT as usize;
/// Ширина окна вне панелей редактора: панель файлов и зазоры.
const AROUND_EDITOR: f64 = 290.0;

const SPLIT_RIGHT: &str = "Ctrl+Backslash";
const SPLIT_DOWN: &str = "Ctrl+Shift+Backslash";

fn open_files(h: &mut Harness, names: &[&str]) {
    for name in names {
        h.open(name, false);
    }
}

fn many_files() -> Vec<(&'static str, &'static str)> {
    NAMES.iter().map(|name| (*name, "x")).collect()
}

/// Места панелей по порядку.
fn panes(h: &Harness) -> Vec<Rect> {
    let places = h.see::<SplitLayout>(&()).unwrap();

    places
        .panes
        .iter()
        .map(|(_, rect)| (*rect).into())
        .collect()
}

fn widths(h: &Harness) -> Vec<usize> {
    panes(h).iter().map(|rect| rect.width as usize).collect()
}

fn heights(h: &Harness) -> Vec<usize> {
    panes(h).iter().map(|rect| rect.height as usize).collect()
}

fn area_place(h: &Harness, area: &AreaKey) -> Rect {
    place_of(&h.exec, area).unwrap_or_default()
}

/// Нажимает границу с номером `index` и ведёт её в точку `end`, не отпуская кнопку. Пауза отделяет
/// нажатие от прошлого: второе подряд делит панели поровну.
fn drag_divider(h: &mut Harness, index: usize, end: Point) {
    h.wait(1000);
    let gap = Rect::from(h.see::<SplitLayout>(&()).unwrap().dividers[index].gap);
    let start = Point {
        x: gap.x + gap.width / 2.0,
        y: gap.y + gap.height / 2.0,
    };
    h.exec.move_pointer(start);
    h.exec.press(start, Button::Left);
    h.exec.move_pointer(end);
}

/// Ведёт вкладку `name` в точку `end`, не отпуская кнопку.
fn drag_tab(h: &mut Harness, name: &str, end: Point) {
    let start = h.tab(name);
    h.exec.move_pointer(start);
    h.exec.press(start, Button::Left);
    h.exec.move_pointer(end);
}

/// Точка панели `index` у её правого или нижнего края.
fn edge_point(h: &Harness, index: usize, at_bottom: bool) -> Point {
    let pane = panes(h)[index];
    let tabs = area_place(h, &h.tab_bar(index)).height;
    let page_height = pane.height - tabs;
    let (x, y) = match at_bottom {
        true => (0.5, 1.0 - EDGE_SHARE / 2.0),
        false => (1.0 - EDGE_SHARE / 2.0, 0.5),
    };

    Point {
        x: pane.x + pane.width * x,
        y: pane.y + tabs + page_height * y,
    }
}

fn drop_preview(h: &Harness) -> Option<Rect> {
    h.see::<DropPreview>(&()).copied().flatten()
}

fn no_room(h: &Harness) -> bool {
    h.notice() == Some((t(UiText::NoRoomToSplit), Tone::Error))
}

/// Имена вкладок, нарисованных в полосе панели `index`.
fn drawn_tabs(h: &Harness, index: usize) -> Vec<String> {
    let rows = h.rows(&h.tab_bar(index)).into_iter();

    rows.map(|(_, name)| name).collect()
}

/// Сколько рядов вкладок видно в полосе панели `index`.
fn visible_rows(h: &Harness, index: usize) -> usize {
    let height = area_place(h, &h.tab_bar(index)).height as usize;

    (0..=TAB_ROWS)
        .find(|&rows| tab_row_top(rows, 1.0) == height)
        .unwrap()
}

/// Точка стрелки полосы `index`: правой, если `is_forward`.
fn arrow_point(h: &Harness, index: usize, is_forward: bool) -> Point {
    let tab_bar = area_place(h, &h.tab_bar(index));

    Point {
        x: match is_forward {
            true => tab_bar.x + tab_bar.width - 8.0,
            false => tab_bar.x + 8.0,
        },
        y: tab_bar.y + tab_bar.height / 2.0,
    }
}

/// Файл под стрелкой: `Some`, если её можно нажать.
fn arrow_under(h: &mut Harness, index: usize, is_forward: bool) -> Option<bool> {
    let point = arrow_point(h, index, is_forward);
    h.exec.move_pointer(point);
    match h.exec.views().hovered_spot(&h.tab_bar(index)) {
        Some(HitSpot::TabArrow { is_forward, .. }) => {
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);

            Some(is_forward)
        }
        _ => None,
    }
}

/// Граница останавливается, когда панель перед ней или за ней становится наименьшей; размер следует
/// за масштабом.
#[test]
fn border_stops_at_the_smallest_pane() {
    for scale in [1.0, 1.5] {
        in_both_orders(FILES, |h| {
            h.exec.window(WindowView {
                scale,
                ..window(1600.0, 900.0)
            });
            open_files(h, &["a.txt", "b.txt"]);
            h.key(SPLIT_RIGHT);
            let limits = pane_limits(h.exec.views().style().scale);
            assert_eq!(
                limits.min_width,
                (f64::from(MIN_PANE_WIDTH) * scale) as usize
            );
            for (x, limited_pane) in [(0.0, 0), (1599.0, 1)] {
                drag_divider(h, 0, Point { x, y: 300.0 });
                assert_eq!(widths(h)[limited_pane], limits.min_width, "{scale}");
                h.exec.release(Point { x, y: 300.0 }, Button::Left);
            }
            h.key("Alt+Shift+Left");
            h.key(SPLIT_DOWN);
            for (y, limited_pane) in [(0.0, 0), (899.0, 1)] {
                drag_divider(h, 0, Point { x: 900.0, y });
                assert_eq!(heights(h)[limited_pane], limits.min_height, "{scale}");
                h.exec.release(Point { x: 900.0, y }, Button::Left);
            }
        });
    }
}

/// В наименьшей панели видны полоса вкладок и несколько строк текста.
#[test]
fn smallest_pane_shows_its_tabs_and_some_text() {
    in_both_orders(FILES, |h| {
        open_files(h, &["b.txt", "c.txt", "d.txt", "a.txt"]);
        h.key(SPLIT_DOWN);
        drag_divider(h, 0, Point { x: 500.0, y: 399.0 });
        assert_eq!(heights(h)[1], MIN_HEIGHT);
        assert_eq!(drawn_tabs(h, 1), ["a.txt"]);
        let lines = h.rows(&h.text_area("a.txt"));
        for text in ["а", "б", "в"] {
            assert!(lines.iter().any(|(_, line)| line == text), "{lines:?}");
        }
    });
}

/// Граница, за которой панели стоят рядом, оставляет место каждой из них.
#[test]
fn border_keeps_room_for_every_pane_behind_it() {
    in_both_orders(FILES, |h| {
        h.resize(1400.0, HEIGHT);
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        h.key(SPLIT_RIGHT);
        h.key("Ctrl+Alt+Shift+Left");
        h.key(SPLIT_DOWN);
        h.key("Alt+Shift+Right");
        h.key(SPLIT_DOWN);
        h.open("d.txt", false);
        h.key(SPLIT_RIGHT);
        assert_eq!(
            h.splits(),
            "(right 0.5 * 0.5 (down 0.5 * 0.5 (right 0.5 * 0.5 *)))"
        );
        drag_divider(
            h,
            0,
            Point {
                x: 1399.0,
                y: 100.0,
            },
        );
        assert_eq!(widths(h)[1], 2 * MIN_WIDTH + 6);
        assert_eq!(widths(h)[2..], [MIN_WIDTH, MIN_WIDTH]);
    });
}

/// Разрез, для которого нет места, не делается ни клавишей, ни меню, ни переносом вкладки, и строка
/// статуса говорит почему.
#[test]
fn split_without_room_is_refused_with_a_reason() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "c.txt", "d.txt"]);
        h.key(SPLIT_RIGHT);
        h.key("Ctrl+Alt+Shift+Left");
        assert!(!no_room(h));
        let (tabs, splits) = (h.tabs(), h.splits());
        assert_eq!(tabs, "!a.txt b.txt *c.txt|*d.txt");
        h.key(SPLIT_RIGHT);
        assert!(no_room(h));
        assert_eq!((h.tabs(), h.splits()), (tabs.clone(), splits.clone()));
        h.key("Esc");
        h.key("Alt+Shift+Left");
        assert!(no_room(h), "перенос влево - тоже новая панель");
        assert_eq!((h.tabs(), h.splits()), (tabs, splits));
        // Вниз место есть, но только на две панели.
        h.key(SPLIT_DOWN);
        h.key("Ctrl+Alt+Shift+Up");
        assert_eq!(h.tabs(), "!a.txt *b.txt|*c.txt|*d.txt");
        let tab_point = h.tab("a.txt");
        h.click_at(tab_point, Button::Right);
        let menu = h.see::<crate::popup::view::OpenMenu>(&()).unwrap();
        let split_down = KeyAction::TabsSplitDown.name();
        let row = menu.items.iter().position(|item| item.text == split_down);
        for _ in 0..row.unwrap() {
            h.key("Down");
        }
        h.key("Enter");
        h.settle();
        assert!(no_room(h));
        assert_eq!(h.tabs(), "!a.txt *b.txt|*c.txt|*d.txt");
        // В просторном окне тот же разрез делается.
        h.resize(1600.0, 900.0);
        h.key(SPLIT_RIGHT);
        assert_eq!(h.tabs(), "*a.txt|!*b.txt|*c.txt|*d.txt");
    });
}

/// Файл, который просили открыть в соседней панели, открывается в этой, если соседней нет и ей не
/// хватит места.
#[test]
fn file_for_another_pane_opens_here_without_room() {
    in_both_orders(FILES, |h| {
        h.resize(AROUND_EDITOR + 2.0 * MIN_PANE_WIDTH as f64, HEIGHT);
        h.open("a.txt", false);
        h.open("b.txt", true);
        assert_eq!(h.tabs(), "!a.txt *b.txt|");
        assert!(no_room(h));
        h.resize(AROUND_EDITOR + 2.0 * MIN_PANE_WIDTH as f64 + 6.0, HEIGHT);
        h.open("c.txt", true);
        assert_eq!(h.tabs(), "a.txt *b.txt|!*c.txt", "место ровно на две");
        assert_eq!(widths(h), [MIN_WIDTH, MIN_WIDTH]);
        // Открытая вкладка идёт в уже стоящую панель и в тесном окне.
        h.resize(600.0, HEIGHT);
        h.open("d.txt", true);
        assert_eq!(
            h.tabs(),
            "a.txt b.txt *d.txt|*c.txt".replace("a.txt b", "!a.txt b")
        );
    });
}

/// Край панели, где новой не хватит места, не подсвечивается, а брошенная там вкладка остаётся.
#[test]
fn edge_without_room_takes_no_tab() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        h.key(SPLIT_RIGHT);
        h.key("Ctrl+Alt+Shift+Left");
        let (tabs, splits) = (h.tabs(), h.splits());
        for index in [0, 1] {
            let right_edge = edge_point(h, index, false);
            drag_tab(h, "b.txt", right_edge);
            assert_eq!(drop_preview(h), None, "{index}");
            h.exec.release(right_edge, Button::Left);
            assert!(no_room(h), "{index}");
            assert_eq!((h.tabs(), h.splits()), (tabs.clone(), splits.clone()));
            h.wait(1000);
            assert!(!h.exec.is_animating());
        }
        // Вниз место есть.
        let bottom_edge = edge_point(h, 1, true);
        drag_tab(h, "b.txt", bottom_edge);
        assert!(drop_preview(h).unwrap().contains(bottom_edge));
        h.exec.release(bottom_edge, Button::Left);
        assert_eq!(h.tabs(), "*a.txt|*c.txt|!*b.txt");
        h.wait(1000);
        // Панель с единственной вкладкой закроется, и её место достанется новой.
        let right_edge = edge_point(h, 1, false);
        drag_tab(h, "a.txt", right_edge);
        assert!(drop_preview(h).is_some());
        h.exec.release(right_edge, Button::Left);
        assert_eq!(h.tabs(), "*c.txt|!*a.txt|*b.txt");
        assert!(widths(h).iter().all(|&width| width >= MIN_WIDTH));
    });
}

/// Панели ужимаются по долям до наименьшей. Когда не хватает места и на наименьшие, лишнее отрезано
/// по краю редактора, а активная панель видна. Прежнее окно возвращает прежние размеры.
#[test]
fn smaller_window_shrinks_the_panes_down_to_the_limit() {
    in_both_orders(FILES, |h| {
        h.resize(1600.0, 900.0);
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        h.key(SPLIT_RIGHT);
        h.key("Ctrl+Alt+Shift+Left");
        h.key(SPLIT_RIGHT);
        let initial = widths(h);
        assert!(initial[2] > 2 * MIN_WIDTH, "{initial:?}");
        h.resize(1200.0, 900.0);
        let shrunk = widths(h);
        assert!(
            shrunk[0] > MIN_WIDTH && shrunk[2] < initial[2],
            "{shrunk:?}"
        );
        assert!(shrunk[2].abs_diff(shrunk[0] + shrunk[1]) <= 2, "{shrunk:?}");
        h.resize(1000.0, 900.0);
        let held_widths = widths(h);
        assert_eq!(held_widths[..2], [MIN_WIDTH, MIN_WIDTH]);
        assert!(held_widths[2] > MIN_WIDTH, "{held_widths:?}");
        h.key("Ctrl+Alt+Shift+Right");
        assert_eq!(h.focus(), h.text_area("c.txt"));
        for (width, height) in [(800.0, 900.0), (700.0, 100.0), (500.0, 300.0)] {
            h.resize(width, height);
            for (index, pane) in panes(h).into_iter().enumerate() {
                assert!(pane.x + pane.width <= width, "{pane:?}");
                assert!(
                    index != 2 || height < 200.0 || pane.width >= 200.0,
                    "{pane:?}"
                );
            }
            h.check();
        }
        h.resize(800.0, 900.0);
        assert_eq!(widths(h)[2], MIN_WIDTH);
        assert!(h.is_visible(&h.text_area("c.txt")));
        h.key("x");
        assert_eq!(h.text("c.txt"), "xв");
        // Фокус первой панели открывает её целиком.
        h.key("Ctrl+1");
        assert_eq!(widths(h)[..2], [MIN_WIDTH, MIN_WIDTH]);
        h.key("Ctrl+Z");
        h.resize(1600.0, 900.0);
        assert_eq!(widths(h), initial);
    });
}

/// Граница следует за указателем и тогда, когда панель перед ней держится наименьшей.
#[test]
fn border_follows_the_pointer_beside_a_held_pane() {
    in_both_orders(FILES, |h| {
        h.resize(2000.0, HEIGHT);
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        h.key(SPLIT_RIGHT);
        h.key("Ctrl+Alt+Shift+Left");
        h.key(SPLIT_RIGHT);
        drag_divider(h, 0, Point { x: 0.0, y: 200.0 });
        h.exec.release(Point { x: 0.0, y: 200.0 }, Button::Left);
        h.resize(1200.0, HEIGHT);
        assert_eq!(widths(h)[0], MIN_WIDTH);
        let third_width = widths(h)[2];
        let divider_gap =
            |h: &Harness| Rect::from(h.see::<SplitLayout>(&()).unwrap().dividers[0].gap);
        let end = Point {
            x: divider_gap(h).x + 60.0,
            y: 200.0,
        };
        drag_divider(h, 0, end);
        let gap = divider_gap(h);
        assert!((gap.x + gap.width / 2.0 - end.x).abs() <= 1.0, "{gap:?}");
        assert!(widths(h)[2].abs_diff(third_width) <= 1, "третья стоит");
        h.exec.release(end, Button::Left);
    });
}

/// Три вкладки не занимают узкую или низкую панель: рядов не больше двух или одного, и текст виден.
#[test]
fn tabs_leave_room_for_the_text() {
    in_both_orders(&many_files(), |h| {
        open_files(h, &NAMES[..11]);
        assert_eq!(visible_rows(h, 0), TAB_ROWS);
        assert_eq!(arrow_under(h, 0, true), None, "в просторной стрелок нет");
        h.open(NAMES[11], true);
        assert_eq!(visible_rows(h, 0), 2, "узкая");
        assert_eq!(visible_rows(h, 1), 1);
        h.key("Ctrl+1");
        h.key(SPLIT_DOWN);
        h.key("Ctrl+Alt+Shift+Up");
        assert!(heights(h)[0] < 2 * MIN_HEIGHT);
        assert_eq!(visible_rows(h, 0), 1, "низкая");
        let text = area_place(h, &h.text_area(NAMES[9]));
        assert!(text.height >= MIN_PANE_HEIGHT as f64 / 2.0, "{text:?}");
    });
}

/// В узкой панели к остальным вкладкам ведут колесо и стрелки; стрелка в сторону, где рядов больше
/// нет, не нажимается.
#[test]
fn narrow_strip_is_scrolled_by_the_wheel_and_the_arrows() {
    in_both_orders(&many_files(), |h| {
        open_files(h, &NAMES[..11]);
        h.open(NAMES[11], true);
        h.key("Ctrl+1");
        assert!(drawn_tabs(h, 0).contains(&NAMES[10].to_owned()));
        assert_eq!(arrow_under(h, 0, true), None, "последний ряд");
        assert_eq!(arrow_under(h, 0, false), Some(false));
        let mut seen_tabs = drawn_tabs(h, 0);
        while arrow_under(h, 0, false).is_some() {
            let point = arrow_point(h, 0, false);
            h.click_at(point, Button::Left);
            seen_tabs.extend(drawn_tabs(h, 0));
            assert!(seen_tabs.len() < 100, "полоса не прокручена: {seen_tabs:?}");
        }
        seen_tabs.sort();
        seen_tabs.dedup();
        assert_eq!(seen_tabs, NAMES[..11]);
        assert_eq!(h.focus(), h.text_area(NAMES[10]), "вкладка та же");
        let point = arrow_point(h, 0, true);
        h.wheel(point, 1.0);
        assert!(!drawn_tabs(h, 0).contains(&NAMES[0].to_owned()));
        h.wheel(point, -1.0);
        assert!(drawn_tabs(h, 0).contains(&NAMES[0].to_owned()));
        h.click_at(point, Button::Left);
        assert!(!drawn_tabs(h, 0).contains(&NAMES[0].to_owned()));
        // Вкладки под стрелками не лежат: слева от имени у вкладки 34 точки, справа - 28.
        let tab_bar = area_place(h, &h.tab_bar(0));
        for (rect, name) in h.rows(&h.tab_bar(0)) {
            assert!(rect.x - 34.0 >= tab_bar.x + 20.0, "{name}");
            assert!(rect.x + rect.width + 28.0 <= tab_bar.x + tab_bar.width - 20.0);
        }
    });
}

/// Стрелка полосы неактивной панели отдаёт ей фокус и прокручивает её.
#[test]
fn arrow_of_the_other_pane_takes_the_focus_and_scrolls() {
    in_both_orders(&many_files(), |h| {
        open_files(h, &NAMES[..11]);
        h.open(NAMES[11], true);
        assert_eq!(h.focus(), h.text_area(NAMES[11]));
        let old_tabs = drawn_tabs(h, 0);
        let point = arrow_point(h, 0, false);
        h.click_at(point, Button::Left);
        assert_eq!(h.focus(), h.text_area(NAMES[10]));
        assert_ne!(drawn_tabs(h, 0), old_tabs);
    });
}

/// Активная вкладка узкой панели видна после перехода к ней, закрытия соседних, перетаскивания границы
/// и смены размера окна.
#[test]
fn active_tab_of_a_narrow_strip_stays_visible() {
    in_both_orders(&many_files(), |h| {
        open_files(h, &NAMES[..11]);
        h.open(NAMES[11], true);
        h.key("Ctrl+1");
        let assert_shown = |h: &Harness, cause: &str| {
            let shown_path = h.see::<Tabs>(&()).unwrap().panes[0]
                .shown_path
                .clone()
                .unwrap();
            let name = shown_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let drawn_names = drawn_tabs(h, 0);
            assert!(
                drawn_names.contains(&name),
                "{cause}: {name} {drawn_names:?}"
            );
        };
        for _ in 0..12 {
            h.key("Ctrl+Tab");
            assert_shown(h, "переход");
        }
        // Дальше показана вкладка в середине: её ряд меняют и ширина панели, и закрытие соседних.
        let middle_tab = h.path(NAMES[8]);
        let shows_middle = |h: &Harness| {
            h.see::<Tabs>(&()).unwrap().panes[0].shown_path.as_ref() == Some(&middle_tab)
        };
        for _ in 0..NAMES.len() {
            if !shows_middle(h) {
                h.key("Ctrl+Tab");
            }
        }
        assert!(shows_middle(h), "Ctrl+Tab обходит все вкладки");
        let far_point = Point { x: 0.0, y: 200.0 };
        drag_divider(h, 0, far_point);
        assert_shown(h, "граница влево");
        h.exec.move_pointer(Point {
            x: 799.0,
            ..far_point
        });
        assert_shown(h, "граница вправо");
        h.exec.move_pointer(far_point);
        h.exec.release(far_point, Button::Left);
        for name in &NAMES[2..6] {
            h.close(name);
            h.settle();
            assert_shown(h, name);
        }
        for width in [1600.0, 760.0, 900.0] {
            h.resize(width, HEIGHT);
            assert_shown(h, "окно");
        }
    });
}

/// Вкладка с длинным именем сжимается до ширины полосы, и её крестик остаётся под рукой.
#[test]
fn long_name_fits_the_narrow_strip() {
    let name = "очень_длинное_имя_файла_которое_не_помещается_в_панель.txt";
    in_both_orders(&[("a.txt", "а"), (name, "б"), ("c.txt", "в")], |h| {
        open_files(h, &["a.txt", name]);
        h.open("c.txt", true);
        h.key("Ctrl+1");
        let tab_bar = area_place(h, &h.tab_bar(0));
        let drawn_rows = h.rows(&h.tab_bar(0));
        let (rect, label) = drawn_rows
            .iter()
            .find(|(_, text)| text.ends_with('…'))
            .unwrap();
        let start = label.trim_end_matches('…');
        assert!(!start.is_empty() && name.starts_with(start), "{label}");
        assert!(rect.x + rect.width < tab_bar.x + tab_bar.width);
        let cross = Point {
            x: tab_bar.x + tab_bar.width - 18.0,
            y: rect.y + rect.height / 2.0,
        };
        h.click_at(cross, Button::Left);
        h.settle();
        assert_eq!(h.tabs(), "!*a.txt|*c.txt");
    });
}
