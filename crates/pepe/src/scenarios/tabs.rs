//! Сценарии вкладок и панелей: ряды вкладок и их прокрутка, перетаскивание и перенос, закрытие,
//! меню, граница между панелями, пустой редактор.

use pepe_lib::editor::{
    split_tree::{PaneDivider, SplitTree},
    tabs::tab_row_count,
};
use pepe_ui::{
    draw::{
        Face, FontDatabase, Item,
        parts::{TAB_ROWS, TabStrip, Tone, tab_row_top, tab_width},
    },
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::harness::{BOUND_SHORTCUT, Harness, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::{Button, CursorIcon, DRAG_THRESHOLD, HitSpot, TOOLTIP_DELAY},
        place_of,
        view::{AreaId, AreaKey, EDITOR, Point, Rect, Tooltip},
    },
    layout::{
        msg::LayoutMsg,
        view::{DEFAULT_PANEL_WIDTH, PANE_CORNERS, WindowLayout},
    },
    panes::view::{
        DropPreview, EDGE_SHARE, MIN_PANE_HEIGHT, MIN_PANE_WIDTH, PaneRects, SplitLayout, Tabs,
    },
    popup::view::{OpenMenu, OpenMenuView},
};

const FILES: &[(&str, &str)] = &[("a.txt", "а\nб\n"), ("b.txt", "б"), ("c.txt", "в")];

const DRAG_PREVIEW: AreaKey = AreaKey {
    component: ComponentId::Panes,
    area: AreaId::DragPreview,
};

/// Открывает файлы по порядку. Файл, перед именем которого стоит "|", открыт в соседней панели.
fn open_files(h: &mut Harness, names: &[&str]) {
    for name in names {
        match name.strip_prefix('|') {
            Some(name) => h.open(name, true),
            None => h.open(name, false),
        }
    }
}

/// Точка крестика вкладки `name`.
fn close_icon_point(h: &Harness, name: &str) -> Point {
    let label_point = h.tab(name);
    let panes = h.see::<Tabs>(&()).unwrap().panes.len();
    let (rect, _) = (0..panes)
        .flat_map(|index| h.rows(&h.tab_bar(index)))
        .find(|(_, text)| text == name)
        .unwrap();

    Point {
        x: label_point.x + rect.width + 12.0,
        ..label_point
    }
}

/// Берёт вкладку `name` и ведёт её в точку `end`, не отпуская кнопку.
fn drag_tab(h: &mut Harness, name: &str, end: Point) {
    let start = h.tab(name);
    h.exec.move_pointer(start);
    h.exec.press(start, Button::Left);
    h.exec.move_pointer(end);
}

/// Точка страницы панели с номером `index`; её положение - в долях ширины и высоты.
fn page_point(h: &Harness, index: usize, (x, y): (f64, f64)) -> Point {
    let (_, parts) = h.see::<PaneRects>(&()).unwrap().panes[index];
    let page = Rect::from(parts.page);

    Point {
        x: page.x + page.width * x,
        y: page.y + page.height * y,
    }
}

fn area_place(h: &Harness, area: &AreaKey) -> Rect {
    place_of(&h.exec, area).unwrap_or_default()
}

/// Имена вкладок панели с номером `pane` в том порядке, в каком они нарисованы: слева направо по
/// рядам.
fn tab_names(h: &Harness, pane: usize) -> Vec<String> {
    let mut rows = h.rows(&h.tab_bar(pane));
    rows.sort_by(|(first, _), (second, _)| {
        (first.y, first.x)
            .partial_cmp(&(second.y, second.x))
            .unwrap()
    });

    rows.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn press_shows_the_tab_and_its_cross_closes_it() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "|c.txt"]);
        assert_eq!(h.tabs(), "a.txt *b.txt|!*c.txt");
        let tab_point = h.tab("a.txt");
        h.click_at(tab_point, Button::Left);
        assert_eq!(h.tabs(), "!*a.txt b.txt|*c.txt");
        assert_eq!(h.focus(), h.text_area("a.txt"));
        // Нажатие мимо вкладок отдаёт фокус панели этой полосы.
        let tab_bar = area_place(h, &h.tab_bar(1));
        let empty_point = Point {
            x: tab_bar.x + tab_bar.width - 3.0,
            y: tab_bar.y + 10.0,
        };
        h.click_at(empty_point, Button::Left);
        assert_eq!(h.tabs(), "*a.txt b.txt|!*c.txt");
        // Крестик закрывает и ту вкладку, которая не показана.
        let close_point = close_icon_point(h, "b.txt");
        h.click_at(close_point, Button::Left);
        assert_eq!(h.tabs(), "!*a.txt|*c.txt");
        // О вкладке с правками крестик спрашивает.
        h.key("x");
        let close_point = close_icon_point(h, "a.txt");
        h.click_at(close_point, Button::Left);
        assert!(h.title().is_some());
        h.key("Esc");
        assert_eq!(h.tabs(), "!*a.txt|*c.txt");
    });
}

#[test]
fn tab_under_the_pointer_is_hovered_and_tells_its_path() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt"]);
        let close_icon_count = |h: &Harness| {
            let draw_list = h.exec.drawn(&h.tab_bar(0)).next().unwrap();
            let close_icons = draw_list.items().iter().filter(|item| {
                matches!(
                    item,
                    Item::Icon {
                        icon: pepe_ui::draw::Icon::X,
                        ..
                    }
                )
            });

            close_icons.count()
        };
        h.exec.move_pointer(Point { x: 5.0, y: 5.0 });
        assert_eq!(close_icon_count(h), 1, "крестик - у показанной");
        let tab_point = h.tab("a.txt");
        h.exec.move_pointer(tab_point);
        assert_eq!(close_icon_count(h), 2);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert_eq!(
            h.see::<Tooltip>(&()),
            Some(&None),
            "подсказка - после паузы"
        );
        h.advance_and_wake(TOOLTIP_DELAY);
        let tooltip = h.see::<Tooltip>(&()).cloned().flatten().unwrap();
        assert_eq!(
            tooltip.text,
            crate::exec::input::TooltipText::Text("a.txt".into())
        );
        // У крестика подсказки нет.
        let close_point = close_icon_point(h, "a.txt");
        h.exec.move_pointer(close_point);
        h.advance_and_wake(TOOLTIP_DELAY);
        assert_eq!(h.see::<Tooltip>(&()), Some(&None));
        let views = h.exec.views();
        let hovered_spot = views.hovered_spot(&h.tab_bar(0));
        assert!(matches!(
            hovered_spot,
            Some(HitSpot::Tab {
                index: 0,
                cross: true,
                ..
            })
        ));
    });
}

#[test]
fn edited_tab_has_a_dot_instead_of_the_cross() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt"]);
        let item_count = |h: &Harness| h.exec.drawn(&h.tab_bar(0)).next().unwrap().items().len();
        h.exec.move_pointer(Point { x: 5.0, y: 5.0 });
        let has_close_icon = |h: &Harness| {
            let draw_list = h.exec.drawn(&h.tab_bar(0)).next().unwrap();

            draw_list.items().iter().any(|it| {
                matches!(
                    it,
                    Item::Icon {
                        icon: pepe_ui::draw::Icon::X,
                        ..
                    }
                )
            })
        };
        let initial_count = item_count(h);
        assert!(has_close_icon(h));
        h.key("x");
        assert!(!has_close_icon(h));
        assert_eq!(item_count(h), initial_count);
        let tab_point = h.tab("a.txt");
        h.exec.move_pointer(tab_point);
        assert!(has_close_icon(h), "под указателем - крестик");
        h.key("Ctrl+Z");
    });
}

const MANY_NAMES: [&str; 18] = [
    "01.txt", "02.txt", "03.txt", "04.txt", "05.txt", "06.txt", "07.txt", "08.txt", "09.txt",
    "10.txt", "11.txt", "12.txt", "13.txt", "14.txt", "15.txt", "16.txt", "17.txt", "18.txt",
];

fn many_files() -> Vec<(&'static str, &'static str)> {
    MANY_NAMES.iter().map(|name| (*name, "x")).collect()
}

fn first_visible_rows(h: &Harness) -> Vec<usize> {
    let panes = h.see::<Tabs>(&()).unwrap().panes.iter();

    panes.map(|pane| pane.first_visible_row).collect()
}

#[test]
fn rows_of_tabs_are_three_at_most_and_roll_by_whole_rows() {
    in_both_orders(&many_files(), |h| {
        let tab_bar_height = |h: &Harness| area_place(h, &h.tab_bar(0)).height;
        h.open(MANY_NAMES[0], false);
        let one_row_height = tab_bar_height(h);
        open_files(h, &MANY_NAMES[1..]);
        let full_height = tab_bar_height(h);
        assert_eq!(
            full_height - one_row_height,
            (TAB_ROWS - 1) as f64 * 30.0,
            "рядов на экране - три"
        );
        assert_eq!(
            area_place(h, &h.text_area(MANY_NAMES[17])).y,
            38.0 + full_height + 6.0
        );
        // Показана последняя вкладка, поэтому виден её ряд.
        let last_top_row = first_visible_rows(h)[0];
        assert!(last_top_row > 0);
        assert!(tab_names(h, 0).contains(&MANY_NAMES[17].to_owned()));
        assert!(!tab_names(h, 0).contains(&MANY_NAMES[0].to_owned()));
        // Щелчок колеса прокручивает на один ряд, сразу и без анимации.
        let tab_bar = area_place(h, &h.tab_bar(0));
        let point = Point {
            x: tab_bar.x + 50.0,
            y: tab_bar.y + 20.0,
        };
        h.wheel(point, -1.0);
        assert_eq!(first_visible_rows(h)[0], last_top_row - 1);
        assert!(!h.exec.is_animating());
        h.wheel(point, -9.0);
        h.wheel(point, -1.0);
        h.wheel(point, -1.0);
        assert_eq!(first_visible_rows(h)[0], 0);
        // Движения пальцев складываются, пока не наберётся целый ряд.
        h.touch(point, Some((0.0, -12.0)));
        assert_eq!(first_visible_rows(h)[0], 0);
        h.touch(point, Some((0.0, -12.0)));
        assert_eq!(first_visible_rows(h)[0], 1);
        // Переход к вкладке прокручивает полосу к её ряду.
        h.key("Ctrl+Tab");
        assert!(tab_names(h, 0).contains(&MANY_NAMES[0].to_owned()));
        assert_eq!(first_visible_rows(h)[0], 0);
        // В более широком окне рядов меньше, и прокрутка не выходит за их число.
        h.key("Ctrl+Shift+Tab");
        assert_eq!(first_visible_rows(h)[0], last_top_row);
        h.resize(2400.0, 400.0);
        assert_eq!(first_visible_rows(h)[0], 0);
        assert_eq!(tab_bar_height(h), one_row_height);
    });
}

#[test]
fn only_the_panel_with_the_keys_rolls_and_the_other_shows_its_tab() {
    in_both_orders(&many_files(), |h| {
        open_files(h, &MANY_NAMES[..17]);
        h.open(MANY_NAMES[17], true);
        assert!(h.tabs().ends_with("|!*18.txt"));
        let initial_rows = first_visible_rows(h);
        let tab_bar = area_place(h, &h.tab_bar(0));
        let point = Point {
            x: tab_bar.x + 50.0,
            y: tab_bar.y + 20.0,
        };
        h.wheel(point, -1.0);
        assert_eq!(
            first_visible_rows(h),
            initial_rows,
            "полоса без клавиш не листается"
        );
        assert!(tab_names(h, 0).contains(&MANY_NAMES[16].to_owned()));
        // В более узком окне рядов больше, а показанная вкладка другой панели остаётся видна.
        h.resize(700.0, 400.0);
        assert!(first_visible_rows(h)[0] > initial_rows[0]);
        assert!(tab_names(h, 0).contains(&MANY_NAMES[16].to_owned()));
    });
}

#[test]
fn rolled_rows_stay_when_the_tab_goes_to_the_other_panel() {
    in_both_orders(&many_files(), |h| {
        open_files(h, &MANY_NAMES);
        let last_top_row = first_visible_rows(h)[0];
        h.key("Alt+Shift+Right");
        assert!(h.tabs().ends_with("*17.txt|!*18.txt"));
        assert!(
            first_visible_rows(h)[0] >= last_top_row,
            "{:?}",
            first_visible_rows(h)
        );
        assert_eq!(first_visible_rows(h)[1], 0);
        assert!(tab_names(h, 0).contains(&MANY_NAMES[16].to_owned()));
    });
}

#[test]
fn neighbours_make_room_and_the_dropped_tab_takes_it() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        let (first_tab, second_tab) = (h.tab("a.txt"), h.tab("b.txt"));
        // Сдвиг меньше порога ещё не перетаскивание.
        let point_within_threshold = Point {
            x: second_tab.x + DRAG_THRESHOLD - 1.0,
            ..second_tab
        };
        drag_tab(h, "b.txt", point_within_threshold);
        assert!(!h.is_visible(&DRAG_PREVIEW));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.exec.move_pointer(first_tab);
        assert!(h.is_visible(&DRAG_PREVIEW));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        assert_eq!(tab_names(h, 0), ["a.txt", "c.txt"], "b.txt - над окном");
        // `a.txt` плавно движется на место `b.txt` и доходит до него.
        let moving_x = h.tab("a.txt").x;
        assert!(
            first_tab.x < moving_x && moving_x < second_tab.x,
            "{moving_x}"
        );
        h.wait(1000);
        let final_x = h.tab("a.txt").x;
        assert!(
            (final_x - second_tab.x).abs() < 1.0,
            "{final_x} {}",
            second_tab.x
        );
        // Перетаскиваемая вкладка держится под указателем той же точкой, за которую её взяли.
        assert!((area_place(h, &DRAG_PREVIEW).x - (first_tab.x - 2.0 - 34.0)).abs() < 1.0);
        h.exec.release(first_tab, Button::Left);
        assert_eq!(h.tabs(), "!*b.txt a.txt c.txt|");
        assert_eq!(h.focus(), h.text_area("b.txt"));
        // Отпущенная вкладка плавно движется к своему месту, а соседние уже стоят.
        assert!(h.is_visible(&DRAG_PREVIEW) && h.exec.is_animating());
        assert_eq!(tab_names(h, 0), ["a.txt", "c.txt"]);
        h.wait(1000);
        assert!(!h.is_visible(&DRAG_PREVIEW) && !h.exec.is_animating());
        assert_eq!(tab_names(h, 0), ["b.txt", "a.txt", "c.txt"]);
    });
}

/// Место, куда попадёт вкладка, считается по рядам без неё самой. Отпущенная вкладка плавно
/// движется туда от точки, где её отпустили.
#[test]
fn drop_slot_is_counted_without_the_dragged_tab() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        let (rect, _) = h
            .rows(&h.tab_bar(0))
            .into_iter()
            .find(|(_, name)| name == "b.txt")
            .unwrap();
        let drop_point = Point {
            x: rect.x + rect.width,
            y: rect.y + rect.height / 2.0,
        };
        drag_tab(h, "a.txt", drop_point);
        h.wait(1000);
        let dragged_rect = area_place(h, &DRAG_PREVIEW);
        h.exec.release(drop_point, Button::Left);
        assert_eq!(h.tabs(), "!b.txt c.txt *a.txt|");
        assert!(
            (area_place(h, &DRAG_PREVIEW).x - dragged_rect.x).abs() < 1.0,
            "доезжает от точки броска"
        );
        assert!(h.exec.is_animating());
        h.wait(1000);
        assert!(!h.is_visible(&DRAG_PREVIEW));
        assert_eq!(tab_names(h, 0), ["b.txt", "c.txt", "a.txt"]);
    });
}

/// Колесо над полосой панели без фокуса не прокручивает ни её, ни полосу панели с фокусом.
#[test]
fn wheel_over_the_other_strip_leaves_the_own_rows() {
    in_both_orders(&many_files(), |h| {
        open_files(h, &MANY_NAMES[..17]);
        h.open(MANY_NAMES[17], true);
        h.click(&h.text_area(MANY_NAMES[16]), 0, 0);
        assert!(h.tabs().starts_with('!'), "{}", h.tabs());
        let initial_rows = first_visible_rows(h);
        assert!(initial_rows[0] > 0, "{initial_rows:?}");
        let tab_bar = area_place(h, &h.tab_bar(1));
        let point = Point {
            x: tab_bar.x + 30.0,
            y: tab_bar.y + 10.0,
        };
        h.wheel(point, -1.0);
        assert_eq!(first_visible_rows(h), initial_rows);
    });
}

/// Ctrl+2 при одной панели оставляет фокус на месте.
#[test]
fn keys_stay_when_there_is_no_right_panel() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+2");
        h.key("x");
        assert_eq!(h.text("a.txt"), "xа\nб\n");
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

#[test]
fn cancelled_tab_goes_back_home() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        for cancellation in ["Esc", "окно", "мимо"] {
            let (first_tab, initial_point) = (h.tab("a.txt"), h.tab("c.txt"));
            drag_tab(h, "c.txt", first_tab);
            match cancellation {
                "Esc" => h.key("Esc"),
                "окно" => h.exec.pointer_left(),
                _ => {
                    let text_point = page_point(h, 0, (0.5, 0.5));
                    h.exec.move_pointer(text_point);
                    h.exec.release(text_point, Button::Left);
                }
            }
            assert_eq!(h.tabs(), "!a.txt b.txt *c.txt|", "{cancellation}");
            assert!(h.exec.is_animating(), "{cancellation}");
            h.wait(1000);
            assert!(!h.is_visible(&DRAG_PREVIEW), "{cancellation}");
            assert_eq!(h.tab("c.txt"), initial_point, "{cancellation}");
            assert_eq!(h.tab("a.txt"), first_tab, "{cancellation}");
            h.exec.release(first_tab, Button::Left);
        }
    });
}

#[test]
fn tab_dropped_at_the_right_edge_opens_a_pane() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt"]);
        let is_target_shown = |h: &Harness| {
            let draw_list = h.exec.drawn(&PANE_CORNERS).next().unwrap();

            draw_list
                .items()
                .iter()
                .any(|it| matches!(it, Item::FillAlpha { .. }))
        };
        let middle = page_point(h, 0, (0.5, 0.5));
        let right_edge = page_point(h, 0, (1.0 - EDGE_SHARE + 0.02, 0.5));
        drag_tab(h, "b.txt", middle);
        assert!(!is_target_shown(h), "середина своей панели - не цель");
        h.exec.move_pointer(right_edge);
        assert!(is_target_shown(h));
        h.exec.release(right_edge, Button::Left);
        assert!(!is_target_shown(h));
        assert_eq!(h.tabs(), "*a.txt|!*b.txt");
        h.wait(1000);
        // Вкладка, брошенная в другую полосу, встаёт перед той, что под указателем.
        let drop_point = h.tab("b.txt");
        drag_tab(h, "a.txt", drop_point);
        assert!(!is_target_shown(h));
        h.exec.release(drop_point, Button::Left);
        assert_eq!(h.tabs(), "!*a.txt b.txt|", "левая опустела и закрыта");
        h.wait(1000);
        // Единственную вкладку в новую панель не перенести.
        h.close("b.txt");
        h.settle();
        drag_tab(h, "a.txt", right_edge);
        assert!(!is_target_shown(h));
        h.exec.release(right_edge, Button::Left);
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

#[test]
fn drag_follows_the_renamed_file_and_ends_with_the_closed_one() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt"]);
        let first_tab = h.tab("a.txt");
        drag_tab(h, "b.txt", first_tab);
        h.rename("b.txt", "d.txt");
        h.settle();
        assert!(h.is_visible(&DRAG_PREVIEW));
        h.exec.release(first_tab, Button::Left);
        assert_eq!(h.tabs(), "!*d.txt a.txt|");
        h.wait(1000);
        let renamed_tab = h.tab("d.txt");
        drag_tab(h, "a.txt", renamed_tab);
        h.close("a.txt");
        h.settle();
        assert!(!h.is_visible(&DRAG_PREVIEW));
        h.exec.move_pointer(Point { x: 600.0, y: 250.0 });
        assert_ne!(h.exec.cursor_icon(), CursorIcon::Grabbing, "нести нечего");
        h.exec.release(Point { x: 600.0, y: 250.0 }, Button::Left);
        assert_eq!(h.tabs(), "!*d.txt|");
        h.wait(1000);
        assert!(!h.exec.is_animating());
    });
}

#[test]
fn keys_move_tabs_between_the_panels() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        h.key("Alt+Shift+Left");
        assert_eq!(h.tabs(), "!*c.txt|a.txt *b.txt");
        h.key("Alt+Shift+Left");
        assert_eq!(h.tabs(), "!*c.txt|a.txt *b.txt", "уже слева");
        h.key("Ctrl+2");
        h.key("Ctrl+Tab");
        assert_eq!(h.tabs(), "*c.txt|!*a.txt b.txt");
        h.key("Ctrl+Shift+Tab");
        assert_eq!(h.tabs(), "*c.txt|!a.txt *b.txt");
        h.key("Alt+Shift+Left");
        assert_eq!(h.tabs(), "!c.txt *b.txt|*a.txt");
        h.key("Ctrl+2");
        h.key("Ctrl+W");
        assert_eq!(h.tabs(), "!c.txt *b.txt|");
        h.key("Ctrl+2");
        assert_eq!(h.tabs(), "!c.txt *b.txt|", "правой нет");
    });
}

#[test]
fn acts_close_the_tabs_of_their_panel() {
    let expected_tabs = [
        (KeyAction::TabsCloseOthers, "!*b.txt|*d.txt"),
        (KeyAction::TabsCloseRight, "!a.txt *b.txt|*d.txt"),
        (KeyAction::TabsClosePane, "!*d.txt|"),
        (KeyAction::TabsClose, "!a.txt *c.txt|*d.txt"),
    ];
    let files = [FILES, &[("d.txt", "г")]].concat();
    for (action, expected) in expected_tabs {
        in_both_orders(&files, |h| {
            open_files(h, &["a.txt", "b.txt", "c.txt", "|d.txt"]);
            let second_tab = h.tab("b.txt");
            h.click_at(second_tab, Button::Left);
            h.bind(action);
            h.key(BOUND_SHORTCUT);
            h.settle();
            assert_eq!(h.tabs(), expected, "{action:?}");
        });
    }
}

fn open_menu(h: &Harness) -> Option<&OpenMenuView> {
    h.see::<OpenMenu>(&())
}

#[test]
fn menu_of_a_tab_acts_on_that_tab() {
    let full_path = |h: &Harness| h.path("a.txt").display().to_string();
    let expected_tabs = [
        (t(UiText::CloseItem), "!b.txt *c.txt|"),
        (t(UiText::CloseOthers), "!*a.txt|"),
        (t(UiText::CloseRight), "!*a.txt|"),
        (t(UiText::CloseAll), "!|"),
        (KeyAction::TabsSplitRight.name(), "b.txt *c.txt|!*a.txt"),
        (KeyAction::TabsSplitDown.name(), "b.txt *c.txt|!*a.txt"),
        (t(UiText::CopyPath), "!a.txt b.txt *c.txt|"),
        (t(UiText::CopyPathFromRoot), "!a.txt b.txt *c.txt|"),
        (t(UiText::CopyName), "!a.txt b.txt *c.txt|"),
    ];
    for (row, (label, expected)) in expected_tabs.into_iter().enumerate() {
        in_both_orders(FILES, |h| {
            open_files(h, &["a.txt", "b.txt", "c.txt"]);
            let tab_point = h.tab("a.txt");
            h.click_at(tab_point, Button::Right);
            assert_eq!(
                h.tabs(),
                "!a.txt b.txt *c.txt|",
                "меню вкладку не показывает"
            );
            assert_eq!(open_menu(h).unwrap().items.len(), 9);
            assert_eq!(open_menu(h).unwrap().items[row].text, label);
            for _ in 0..row {
                h.key("Down");
            }
            h.key("Enter");
            h.settle();
            assert!(open_menu(h).is_none());
            assert_eq!(h.tabs(), expected, "{label:?}");
            let copied = match label {
                it if it == t(UiText::CopyPath) => Some(full_path(h)),
                it if [t(UiText::CopyPathFromRoot), t(UiText::CopyName)].contains(&it) => {
                    Some("a.txt".to_owned())
                }
                _ => None,
            };
            assert_eq!(h.copied_text(), copied);
            if let Some(copied_text) = copied {
                let expected_message = Phrase::CopiedText(&copied_text).to_string();
                assert_eq!(h.notice(), Some((&*expected_message, Tone::Done)));
            }
        });
    }
}

#[test]
fn second_press_closes_the_menu_and_another_tab_opens_its_own() {
    in_both_orders(FILES, |h| {
        h.resize(1600.0, 400.0);
        open_files(h, &["a.txt", "b.txt", "|c.txt"]);
        let (first_tab, second_tab, third_tab) = (h.tab("a.txt"), h.tab("b.txt"), h.tab("c.txt"));
        h.click_at(first_tab, Button::Right);
        assert_eq!(h.tabs(), "!a.txt *b.txt|*c.txt", "клавиши - панели вкладки");
        assert!(open_menu(h).is_some());
        // Меню открылось под указателем, поэтому вкладку нажимают левее него.
        h.click_at(
            Point {
                x: first_tab.x - 10.0,
                ..first_tab
            },
            Button::Right,
        );
        assert!(open_menu(h).is_none());
        h.click_at(first_tab, Button::Right);
        h.click_at(third_tab, Button::Right);
        assert!(open_menu(h).is_some(), "такая же первая, но правой панели");
        assert_eq!(h.tabs(), "a.txt *b.txt|!*c.txt");
        // Вкладка, для которой открыто меню, закрыта: выбор пункта ничего не делает.
        h.click_at(second_tab, Button::Right);
        h.close("b.txt");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.tabs(), "!*a.txt|*c.txt");
    });
}

#[test]
fn delete_in_a_tab_menu_closes_no_tab() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt"]);
        let tab_point = h.tab("a.txt");
        h.click_at(tab_point, Button::Right);
        h.key("Delete");
        assert!(open_menu(h).is_none());
        assert_eq!(h.tabs(), "!a.txt *b.txt|");
    });
}

#[test]
fn path_of_the_shown_file_is_copied_by_its_keys() {
    in_both_orders(FILES, |h| {
        std::fs::create_dir(h.path("директория")).unwrap();
        std::fs::write(h.path("директория/d.txt"), "г\n").unwrap();
        open_files(h, &["a.txt", "директория/d.txt"]);
        for (action, text) in [
            (
                KeyAction::PathCopy,
                h.path("директория/d.txt").display().to_string(),
            ),
            (KeyAction::PathCopyFromRoot, "директория/d.txt".into()),
            (KeyAction::PathCopyName, "d.txt".into()),
        ] {
            h.bind(action);
            h.key(BOUND_SHORTCUT);
            assert_eq!(h.copied_text(), Some(text), "{action:?}");
        }
    });
}

fn divider(h: &Harness, index: usize) -> PaneDivider {
    h.see::<SplitLayout>(&()).unwrap().dividers[index]
}

/// Ширина и высота каждой панели.
fn pane_sizes(h: &Harness) -> Vec<(usize, usize)> {
    let panes = h.see::<SplitLayout>(&()).unwrap().panes.iter();

    panes.map(|(_, rect)| (rect.width, rect.height)).collect()
}

fn first_share(h: &Harness) -> f32 {
    match &h.see::<Tabs>(&()).unwrap().splits {
        SplitTree::Split(_, parts) => parts[0].0,
        SplitTree::Pane(_) => panic!("панель одна"),
    }
}

#[test]
fn border_between_the_panels_is_dragged_within_its_limits() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "|b.txt"]);
        let divider_point = |h: &Harness| Point {
            x: divider(h, 0).gap.left as f64 + 3.0,
            y: 200.0,
        };
        let drag_start = divider_point(h);
        h.exec.move_pointer(drag_start);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::EwResize);
        h.exec.press(drag_start, Button::Left);
        let drag_end = Point {
            x: drag_start.x + 20.0,
            ..drag_start
        };
        h.exec.move_pointer(drag_end);
        assert!((divider_point(h).x - drag_end.x).abs() <= 1.0);
        let left_width = divider(h, 0).sizes.0;
        let labels: Vec<String> = h
            .rows(&PANE_CORNERS)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(
            labels,
            [format!("{left_width} px"), t(UiText::SplitEven).into()]
        );
        assert_eq!(
            area_place(h, &h.text_area("a.txt")).width,
            left_width as f64
        );
        for (x, limited_pane) in [(0.0, 0), (800.0, 1)] {
            h.exec.move_pointer(Point { x, ..drag_start });
            assert_eq!(pane_sizes(h)[limited_pane].0, MIN_PANE_WIDTH as usize);
        }
        h.exec.release(drag_end, Button::Left);
        // Второе нажатие подряд делит панели поровну.
        let point = divider_point(h);
        h.exec.move_pointer(point);
        h.click_times(point, Button::Left, 2);
        assert_eq!(first_share(h), 0.5);
    });
}

#[test]
fn hidden_panel_of_files_leaves_a_rail_and_comes_back_as_wide() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt"]);
        let window_layout = |h: &Harness| *h.see::<WindowLayout>(&()).unwrap();
        let initial_layout = window_layout(h);
        assert_eq!(
            (
                initial_layout.panel.width,
                initial_layout.collapsed_panel.width
            ),
            (DEFAULT_PANEL_WIDTH as usize, 0)
        );
        h.exec.send(LayoutMsg::ExpandPanel);
        assert_eq!(window_layout(h), initial_layout, "показанная показана");
        h.exec.send(LayoutMsg::TogglePanel);
        let collapsed_layout = window_layout(h);
        assert_eq!(
            (
                collapsed_layout.panel.width,
                collapsed_layout.collapsed_panel.width
            ),
            (0, 30)
        );
        assert_eq!(collapsed_layout.panel_divider, None);
        assert_eq!(area_place(h, &EDITOR).x, 30.0);
        h.exec.send(LayoutMsg::ExpandPanel);
        assert_eq!(window_layout(h), initial_layout);
        // Без проекта нет ни панели файлов, ни её свёрнутой полоски.
        h.exec.set_project("".into());
        assert_eq!(
            (
                window_layout(h).panel.width,
                window_layout(h).collapsed_panel.width
            ),
            (0, 0)
        );
        let root = h.path("");
        h.exec.set_project(root);
    });
}

#[test]
fn empty_editor_offers_the_searches() {
    in_both_orders(FILES, |h| {
        let editor_texts = |h: &Harness| -> Vec<String> {
            h.rows(&EDITOR).into_iter().map(|(_, text)| text).collect()
        };
        assert_eq!(editor_texts(h)[0], t(UiText::NoOpenFiles));
        let (rect, _) = h
            .rows(&EDITOR)
            .into_iter()
            .find(|(_, text)| text == t(UiText::FindFile))
            .unwrap();
        let find_file_point = Point {
            x: rect.x + 3.0,
            y: rect.y + 5.0,
        };
        h.exec.move_pointer(find_file_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(find_file_point, Button::Left);
        let prompt = h.see::<crate::search::view::Prompt>(&());
        assert_eq!(
            prompt.map(|it| it.kind),
            Some(crate::search::view::SearchKind::File)
        );
        h.key("Esc");
        h.open("a.txt", false);
        assert_eq!(editor_texts(h), [] as [String; 0], "есть вкладка");
        h.key("Ctrl+W");
        assert_eq!(editor_texts(h)[0], t(UiText::NoOpenFiles));
    });
}

/// Когда приходят системные шрифты, имена с символами, которых нет в своих шрифтах, меняют ширину,
/// и вкладки раскладываются заново.
#[test]
fn rows_are_laid_anew_when_the_fonts_of_the_system_come() {
    let names: Vec<String> = (0..6)
        .map(|number| format!("漢字漢字漢字漢字{number}"))
        .collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, "x")).collect();
    in_both_orders(&files, |h| {
        for name in &names {
            h.open(name, false);
        }
        let bar_height = |h: &Harness| h.see::<PaneRects>(&()).unwrap().panes[0].1.tabs.height;
        let old_height = bar_height(h);
        let mut fonts = FontDatabase::new();
        for path in pepe_replay::FONTS {
            fonts.load_font_file(path).expect("шрифт прочитан");
        }
        h.exec.system_fonts(&fonts);
        assert_ne!(bar_height(h), old_height, "вкладки разложены заново");
        let views = h.exec.views();
        let pane = h.see::<PaneRects>(&()).unwrap().panes[0].1;
        let tab_width_of = |name: &String| {
            let name_width = views.fonts().width(Face::Body, name, views.style().scale);

            tab_width(name_width, 1.0)
        };
        let widths: Vec<f32> = names.iter().map(tab_width_of).collect();
        let rows = tab_row_count(
            TabStrip {
                scale: 1.0,
                width: pane.tabs.width,
                has_arrows: false,
            },
            &widths,
        );
        assert_eq!(pane.tabs.height, tab_row_top(rows.min(3), 1.0));
    });
}

#[test]
fn renamed_files_keep_their_places_in_both_panels() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "|c.txt"]);
        h.rename("b.txt", "e.txt");
        h.rename("c.txt", "f.txt");
        h.settle();
        assert_eq!(h.tabs(), "a.txt *e.txt|!*f.txt");
        assert_eq!(tab_names(h, 0), ["a.txt", "e.txt"]);
        assert_eq!(h.focus(), h.text_area("f.txt"));
        assert!(h.is_visible(&h.text_area("e.txt")));
    });
}

/// Во время перетаскивания закрыта другая вкладка: перетаскиваемая остаётся под указателем.
#[test]
fn dragged_tab_outlives_another_closed() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        let first_tab = h.tab("a.txt");
        drag_tab(h, "b.txt", first_tab);
        assert!(h.is_visible(&DRAG_PREVIEW));
        h.exec.send(crate::texts::msg::TextsMsg::Close {
            paths: vec![h.path("c.txt")],
        });
        h.settle();
        assert!(h.is_visible(&DRAG_PREVIEW), "несомая - в руке");
        assert_eq!(h.tabs(), "!a.txt *b.txt|");
        h.exec.release(first_tab, Button::Left);
        h.wait(1000);
        assert!(!h.is_visible(&DRAG_PREVIEW), "вкладку отпустили");
        assert_eq!(h.tabs(), "!*b.txt a.txt|");
    });
}

/// Перетаскивание к каждому краю страницы: подсвечена половина панели с этой стороны, и там встаёт
/// новая панель с вкладкой.
#[test]
fn edges_of_a_pane_open_new_ones() {
    let near_edge = EDGE_SHARE / 2.0;
    let edges = [
        ((near_edge, 0.5), "!*b.txt|*a.txt", "(right 0.5 * 0.5 *)"),
        (
            (1.0 - near_edge, 0.5),
            "*a.txt|!*b.txt",
            "(right 0.5 * 0.5 *)",
        ),
        ((0.5, near_edge), "!*b.txt|*a.txt", "(down 0.5 * 0.5 *)"),
        (
            (0.5, 1.0 - near_edge),
            "*a.txt|!*b.txt",
            "(down 0.5 * 0.5 *)",
        ),
    ];
    for (shares, tabs, splits) in edges {
        in_both_orders(FILES, |h| {
            open_files(h, &["a.txt", "b.txt"]);
            let point = page_point(h, 0, shares);
            drag_tab(h, "b.txt", point);
            let page = page_place(h, 0);
            let preview = h.see::<DropPreview>(&()).copied().flatten().unwrap();
            assert!(preview.contains(point), "{preview:?} {point:?}");
            let half_area = page.width * page.height / 2.0;
            let preview_area = preview.width * preview.height;
            assert!(
                (preview_area - half_area).abs() <= page.width.max(page.height),
                "половина страницы: {preview:?} {page:?}"
            );
            h.exec.release(point, Button::Left);
            assert_eq!(h.see::<DropPreview>(&()).copied().flatten(), None);
            assert_eq!((&*h.tabs(), &*h.splits()), (tabs, splits));
            assert_eq!(h.focus(), h.text_area("b.txt"));
            for name in ["a.txt", "b.txt"] {
                assert!(h.is_visible(&h.text_area(name)), "{name}");
            }
            h.wait(1000);
            assert!(!h.exec.is_animating());
        });
    }
}

fn page_place(h: &Harness, index: usize) -> Rect {
    h.see::<PaneRects>(&()).unwrap().panes[index].1.page.into()
}

/// Вкладка, брошенная в середину чужой страницы, встаёт в конец её вкладок. Опустевшая панель
/// исчезает, и её место занимает соседняя.
#[test]
fn middle_of_another_pane_takes_the_tab() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "|c.txt"]);
        let whole_width = page_place(h, 1).x + page_place(h, 1).width - page_place(h, 0).x;
        let middle = page_point(h, 1, (0.5, 0.5));
        drag_tab(h, "a.txt", middle);
        assert_eq!(
            h.see::<DropPreview>(&()).copied().flatten(),
            Some(page_place(h, 1)),
            "вся страница"
        );
        h.exec.release(middle, Button::Left);
        assert_eq!(h.tabs(), "*b.txt|!c.txt *a.txt");
        h.wait(1000);
        drag_tab(h, "b.txt", middle);
        h.exec.release(middle, Button::Left);
        assert_eq!(h.tabs(), "!c.txt a.txt *b.txt|");
        assert_eq!(page_place(h, 0).width, whole_width);
        h.check();
    });
}

/// Сочетания: разрез вправо и вниз, фокус и вкладка - к соседней панели по стрелкам. Там, где
/// соседней нет, фокус остаётся.
#[test]
fn keys_split_and_walk_the_panes() {
    in_both_orders(&many_files(), |h| {
        open_files(h, &MANY_NAMES[..4]);
        h.key("Ctrl+Backslash");
        assert_eq!(h.tabs(), "01.txt 02.txt *03.txt|!*04.txt");
        h.key("Ctrl+Backslash");
        assert_eq!(h.tabs(), "01.txt 02.txt *03.txt|!*04.txt");
        assert_eq!(
            h.notice(),
            Some((t(UiText::NothingToSplit), Tone::Error)),
            "вкладка одна"
        );
        h.key("Ctrl+Alt+Shift+Left");
        h.key("Ctrl+Shift+Backslash");
        assert_eq!(h.tabs(), "01.txt *02.txt|!*03.txt|*04.txt");
        assert_eq!(h.splits(), "(right 0.5 (down 0.5 * 0.5 *) 0.5 *)");
        let steps = [
            ("Up", "02.txt"),
            ("Up", "02.txt"),
            ("Right", "04.txt"),
            ("Down", "04.txt"),
            ("Left", "02.txt"),
            ("Down", "03.txt"),
            ("Left", "03.txt"),
        ];
        for (arrow, file_name) in steps {
            h.key(&format!("Ctrl+Alt+Shift+{arrow}"));
            assert_eq!(h.focus(), h.text_area(file_name), "{arrow}");
        }
        h.key("Alt+Shift+Up");
        assert_eq!(h.tabs(), "!01.txt 02.txt *03.txt|*04.txt");
        h.key("Alt+Shift+Down");
        assert_eq!(h.tabs(), "01.txt *02.txt|!*03.txt|*04.txt");
        h.key("Alt+Shift+Right");
        assert_eq!(h.tabs(), "01.txt *02.txt|!04.txt *03.txt");
        // Закрытие последней вкладки убирает панель и отдаёт фокус соседней.
        h.key("Ctrl+W");
        h.key("Ctrl+W");
        h.settle();
        assert_eq!(h.tabs(), "!01.txt *02.txt|");
        assert_eq!(h.focus(), h.text_area("02.txt"));
        h.check();
    });
}

/// Граница между верхней и нижней панелью тянется по высоте.
#[test]
fn border_between_stacked_panes_is_dragged_down() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt"]);
        h.key("Ctrl+Shift+Backslash");
        let middle_of_gap = |h: &Harness| {
            let gap = Rect::from(divider(h, 0).gap);

            Point {
                x: gap.x + gap.width / 2.0,
                y: gap.y + gap.height / 2.0,
            }
        };
        let start = middle_of_gap(h);
        h.exec.move_pointer(start);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::NsResize);
        h.exec.press(start, Button::Left);
        let end = Point {
            y: start.y + 20.0,
            ..start
        };
        h.exec.move_pointer(end);
        assert!((middle_of_gap(h).y - end.y).abs() <= 1.0);
        let labels: Vec<String> = (h.rows(&PANE_CORNERS).into_iter())
            .map(|(_, text)| text)
            .collect();
        assert_eq!(labels[0], format!("{} px", divider(h, 0).sizes.0));
        for (y, limited_pane) in [(0.0, 0), (900.0, 1)] {
            h.exec.move_pointer(Point { y, ..start });
            assert_eq!(pane_sizes(h)[limited_pane].1, MIN_PANE_HEIGHT as usize);
        }
        h.exec.release(end, Button::Left);
        let point = middle_of_gap(h);
        h.exec.move_pointer(point);
        h.click_times(point, Button::Left, 2);
        assert_eq!(first_share(h), 0.5);
    });
}

/// Правая кнопка и щелчок за правым краем относятся к ближайшей панели, а меню вкладки предлагает
/// только стороны, где есть соседняя.
#[test]
fn margin_press_goes_to_the_nearest_pane() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt"]);
        h.key("Ctrl+Shift+Backslash");
        assert_eq!(h.tabs(), "*a.txt|!*b.txt");
        for (index, name) in [(0, "a.txt"), (1, "b.txt")] {
            let page = page_place(h, index);
            let margin = Point {
                x: page.x + page.width + 0.5,
                y: page.y + page.height / 2.0,
            };
            h.click_at(margin, Button::Left);
            assert_eq!(h.focus(), h.text_area(name));
        }
        let tab_point = h.tab("a.txt");
        h.click_at(tab_point, Button::Right);
        const PANE_ACTIONS: [KeyAction; 7] = [
            KeyAction::PaneMerge,
            KeyAction::TabsClosePane,
            KeyAction::TabsCloseAllPanes,
            KeyAction::TabsToLeftPane,
            KeyAction::TabsToRightPane,
            KeyAction::TabsToUpperPane,
            KeyAction::TabsToLowerPane,
        ];
        let items = &open_menu(h).unwrap().items;
        let moves: Vec<&str> = (items.iter())
            .filter(|item| item.key.is_some_and(|key| PANE_ACTIONS.contains(&key)))
            .map(|item| &*item.text)
            .collect();
        let to_lower_pane = KeyAction::TabsToLowerPane.name();
        let [close_all, merge] = [KeyAction::TabsCloseAllPanes, KeyAction::PaneMerge];
        assert_eq!(moves, [close_all.name(), to_lower_pane, merge.name()]);
        let row = items.iter().position(|item| item.text == to_lower_pane);
        for _ in 0..row.unwrap() {
            h.key("Down");
        }
        h.key("Enter");
        assert_eq!(h.tabs(), "!b.txt *a.txt|");
    });
}

/// Панелей столько, сколько помещается; окно остаётся целым и когда им уже нет места.
#[test]
fn many_splits_keep_the_window_whole() {
    in_both_orders(&many_files(), |h| {
        h.resize(1400.0, 800.0);
        open_files(h, &MANY_NAMES);
        for index in 0..MANY_NAMES.len() - 1 {
            h.key(match index % 3 {
                0 => "Ctrl+Backslash",
                _ => "Ctrl+Shift+Backslash",
            });
            h.key("Ctrl+Alt+Shift+Left");
            h.key("Ctrl+Alt+Shift+Up");
        }
        let panes = h.see::<Tabs>(&()).unwrap().panes.len();
        assert!(panes > 6, "{}", h.tabs());
        h.resize(500.0, 200.0);
        assert_eq!(h.see::<Tabs>(&()).unwrap().panes.len(), panes);
        assert!(h.is_visible(&h.focus()), "активная панель видна");
        h.resize(1400.0, 800.0);
        for _ in 0..MANY_NAMES.len() {
            h.key("Ctrl+W");
            h.settle();
        }
        assert_eq!(h.tabs(), "!|");
        h.check();
    });
}

/// Предпросмотр и картинка стоят внутри своей панели, в какой бы из них их ни показали.
#[test]
fn preview_and_picture_stay_inside_their_pane() {
    let files = [FILES, &[("d.md", "# Заголовок\n"), ("e.csv", "а;б\n1;2\n")]].concat();
    in_both_orders(&files, |h| {
        std::fs::write(h.path("p.png"), super::viewers::PNG).unwrap();
        h.resize(1200.0, 700.0);
        let pane_place = |h: &Harness, index: usize| {
            Rect::from(h.see::<SplitLayout>(&()).unwrap().panes[index].1)
        };
        let is_inside = |inner: Rect, outer: Rect| {
            inner.x >= outer.x
                && inner.y >= outer.y
                && inner.x + inner.width <= outer.x + outer.width
                && inner.y + inner.height <= outer.y + outer.height
        };
        for name in ["d.md", "e.csv", "p.png"] {
            open_files(h, &["a.txt", name]);
            h.key("Ctrl+Shift+Backslash");
            h.settle();
            assert_eq!(h.tabs(), format!("*a.txt|!*{name}"));
            let area = match name {
                "p.png" => AreaKey::new(ComponentId::Viewers, AreaId::Viewer(h.path(name))),
                _ => crate::preview::view::preview_area(h.path(name)),
            };
            let place = area_place(h, &area);
            let pane = pane_place(h, 1);
            assert!(!place.is_empty(), "{name}");
            assert!(is_inside(place, pane), "{name}: {place:?} {pane:?}");
            // Верхняя панель остаётся доступна по всей ширине.
            let upper_pane = pane_place(h, 0);
            let point = Point {
                x: upper_pane.x + upper_pane.width - 60.0,
                y: upper_pane.y + upper_pane.height / 2.0,
            };
            h.click_at(point, Button::Left);
            assert_eq!(h.focus(), h.text_area("a.txt"), "{name}");
            h.close("a.txt");
            h.close(name);
            h.settle();
        }
    });
}

/// Черта цвета фокуса - только у вкладки активной панели.
#[test]
fn only_the_active_pane_has_the_accent_line() {
    in_both_orders(FILES, |h| {
        open_files(h, &["a.txt", "b.txt", "c.txt"]);
        h.key("Ctrl+Backslash");
        h.key("Ctrl+Shift+Backslash");
        h.key("Ctrl+Alt+Shift+Left");
        h.key("Ctrl+Shift+Backslash");
        assert_eq!(h.tabs(), "*a.txt|!*b.txt|*c.txt");
        let accent = h.exec.views().style().theme.accent;
        let has_accent = |h: &Harness, index: usize| {
            let tab_bar = h.tab_bar(index);
            let mut draw_lists = h.exec.drawn(&tab_bar);

            draw_lists.any(|list| {
                let mut items = list.items().iter();

                items.any(|item| matches!(item, Item::Fill { color, .. } if *color == accent))
            })
        };
        assert_eq!(
            [0, 1, 2].map(|index| has_accent(h, index)),
            [false, true, false]
        );
        h.key("Ctrl+Alt+Shift+Right");
        assert_eq!(
            [0, 1, 2].map(|index| has_accent(h, index)),
            [false, false, true]
        );
    });
}

/// Нажатая вкладка вернулась туда, откуда её потянули: её всё ещё тянут, и подсказки нет.
#[test]
fn tab_dragged_back_has_no_tooltip() {
    in_both_orders(&[("a.txt", "а\n"), ("b.txt", "б\n")], |h| {
        h.open("a.txt", false);
        h.open("b.txt", false);
        let tab_point = h.tab("b.txt");
        h.exec.move_pointer(tab_point);
        h.exec.press(tab_point, Button::Left);
        h.exec.move_pointer(Point {
            x: tab_point.x + 6.0,
            ..tab_point
        });
        h.exec.move_pointer(tab_point);
        h.advance_and_wake(TOOLTIP_DELAY);
        assert_eq!(h.see::<Tooltip>(&()), Some(&None));
        h.exec.release(tab_point, Button::Left);
    });
}
