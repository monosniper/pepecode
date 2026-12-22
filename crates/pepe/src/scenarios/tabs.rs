//! Вкладки и панели: ряды, прокрутка, перетаскивание, перенос, закрытие, меню, границы,
//! пустой редактор.

use pepe_lib::editor::tabs::tab_row;
use pepe_ui::{
    draw::{
        Face, FontDatabase, Item,
        parts::{TAB_ROWS, Tone, tab_row_top, tab_width},
    },
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::{Button, CursorIcon, DRAG_THRESHOLD, HitSpot, TOOLTIP_DELAY},
        place_of,
        view::{AreaId, AreaKey, EDITOR, Point, Rect, Tooltip},
    },
    layout::{
        msg::LayoutMsg,
        view::{DEFAULT_PANEL_WIDTH, MIN_LEFT_SHARE, PANE_CORNERS, Split, WindowLayout},
    },
    panes::view::{PaneRects, Tabs, tab_bar_area},
    popup::view::{OpenMenu, OpenMenuView},
};

const ABC: &[(&str, &str)] = &[("a.txt", "а\nб\n"), ("b.txt", "б"), ("c.txt", "в")];

const DRAG_PREVIEW: AreaKey = AreaKey {
    component: ComponentId::Panes,
    area: AreaId::DragPreview,
};

/// Файлы открыты по порядку; с символом "|" в начале - в соседней панели.
fn opened(h: &mut Harness, names: &[&str]) {
    for name in names {
        match name.strip_prefix('|') {
            Some(name) => h.open(name, true),
            None => h.open(name, false),
        }
    }
}

/// Крестик вкладки `name`.
fn cross(h: &Harness, name: &str) -> Point {
    let at = h.tab(name);
    let (rect, _) = [false, true]
        .iter()
        .flat_map(|right| h.rows(&tab_bar_area(*right)))
        .find(|(_, text)| text == name)
        .unwrap();

    Point {
        x: at.x + rect.width + 12.0,
        ..at
    }
}

/// Вкладку `name` перетаскивают в точку `to`; кнопка нажата.
fn drag_tab(h: &mut Harness, name: &str, to: Point) {
    let from = h.tab(name);
    h.exec.move_pointer(from);
    h.exec.press(from, Button::Left);
    h.exec.move_pointer(to);
}

fn place(h: &Harness, area: &AreaKey) -> Rect {
    place_of(&h.exec, area).unwrap_or_default()
}

/// Имена вкладок левой или правой полосы, как они нарисованы, слева направо по рядам.
fn drawn(h: &Harness, right: bool) -> Vec<String> {
    let mut rows = h.rows(&tab_bar_area(right));
    rows.sort_by(|(a, _), (b, _)| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap());

    rows.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn press_shows_the_tab_and_its_cross_closes_it() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt", "|c.txt"]);
        assert_eq!(h.tabs(), "a.txt *b.txt|!*c.txt");
        let at = h.tab("a.txt");
        h.click_at(at, Button::Left);
        assert_eq!(h.tabs(), "!*a.txt b.txt|*c.txt");
        assert_eq!(h.focus(), h.text_area("a.txt"));
        // Мимо вкладок - фокус у панели полосы.
        let band = place(h, &tab_bar_area(true));
        let free = Point {
            x: band.x + band.width - 3.0,
            y: band.y + 10.0,
        };
        h.click_at(free, Button::Left);
        assert_eq!(h.tabs(), "*a.txt b.txt|!*c.txt");
        // Крестик закрывает и не показанную.
        let at = cross(h, "b.txt");
        h.click_at(at, Button::Left);
        assert_eq!(h.tabs(), "!*a.txt|*c.txt");
        // Правленая спрашивает.
        h.key("x");
        let at = cross(h, "a.txt");
        h.click_at(at, Button::Left);
        assert!(h.title().is_some());
        h.key("Esc");
        assert_eq!(h.tabs(), "!*a.txt|*c.txt");
    });
}

#[test]
fn tab_under_the_pointer_is_hovered_and_tells_its_path() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt"]);
        let icons = |h: &Harness| {
            let lists = h.exec.drawn(&tab_bar_area(false)).next().unwrap();
            let crosses = lists.items().iter().filter(|item| {
                matches!(
                    item,
                    Item::Icon {
                        icon: pepe_ui::draw::Icon::X,
                        ..
                    }
                )
            });

            crosses.count()
        };
        h.exec.move_pointer(Point { x: 5.0, y: 5.0 });
        assert_eq!(icons(h), 1, "крестик - у показанной");
        let at = h.tab("a.txt");
        h.exec.move_pointer(at);
        assert_eq!(icons(h), 2);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert_eq!(
            h.see::<Tooltip>(&()),
            Some(&None),
            "подсказка - после паузы"
        );
        h.advance_and_wake(TOOLTIP_DELAY);
        let tip = h.see::<Tooltip>(&()).cloned().flatten().unwrap();
        assert_eq!(
            tip.text,
            crate::exec::input::TooltipText::Text("a.txt".into())
        );
        // У крестика её нет.
        let at = cross(h, "a.txt");
        h.exec.move_pointer(at);
        h.advance_and_wake(TOOLTIP_DELAY);
        assert_eq!(h.see::<Tooltip>(&()), Some(&None));
        let views = h.exec.views();
        let hovered = views.hovered_spot(&tab_bar_area(false));
        assert!(matches!(
            hovered,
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
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt"]);
        let signs = |h: &Harness| {
            h.exec
                .drawn(&tab_bar_area(false))
                .next()
                .unwrap()
                .items()
                .len()
        };
        h.exec.move_pointer(Point { x: 5.0, y: 5.0 });
        let cross = |h: &Harness| {
            let list = h.exec.drawn(&tab_bar_area(false)).next().unwrap();

            list.items().iter().any(|it| {
                matches!(
                    it,
                    Item::Icon {
                        icon: pepe_ui::draw::Icon::X,
                        ..
                    }
                )
            })
        };
        let before = signs(h);
        assert!(cross(h));
        h.key("x");
        assert!(!cross(h));
        assert_eq!(signs(h), before);
        let at = h.tab("a.txt");
        h.exec.move_pointer(at);
        assert!(cross(h), "под указателем - крестик");
        h.key("Ctrl+Z");
    });
}

const MANY: [&str; 18] = [
    "01.txt", "02.txt", "03.txt", "04.txt", "05.txt", "06.txt", "07.txt", "08.txt", "09.txt",
    "10.txt", "11.txt", "12.txt", "13.txt", "14.txt", "15.txt", "16.txt", "17.txt", "18.txt",
];

fn many() -> Vec<(&'static str, &'static str)> {
    MANY.iter().map(|name| (*name, "x")).collect()
}

fn tops(h: &Harness) -> [usize; 2] {
    h.see::<Tabs>(&()).unwrap().first_visible_rows
}

#[test]
fn rows_of_tabs_are_three_at_most_and_roll_by_whole_rows() {
    in_both_orders(&many(), |h| {
        let height = |h: &Harness| place(h, &tab_bar_area(false)).height;
        h.open(MANY[0], false);
        let one = height(h);
        opened(h, &MANY[1..]);
        let tall = height(h);
        assert_eq!(
            tall - one,
            (TAB_ROWS - 1) as f64 * 30.0,
            "рядов на экране - три"
        );
        assert_eq!(place(h, &h.text_area(MANY[17])).y, 38.0 + tall + 6.0);
        // Показанная - последняя, её ряд виден.
        let last = tops(h)[0];
        assert!(last > 0);
        assert!(drawn(h, false).contains(&MANY[17].to_owned()));
        assert!(!drawn(h, false).contains(&MANY[0].to_owned()));
        // Щелчок колеса - ряд, сразу и без плавной прокрутки.
        let band = place(h, &tab_bar_area(false));
        let at = Point {
            x: band.x + 50.0,
            y: band.y + 20.0,
        };
        h.wheel(at, -1.0);
        assert_eq!(tops(h)[0], last - 1);
        assert!(!h.exec.is_animating());
        h.wheel(at, -9.0);
        h.wheel(at, -1.0);
        h.wheel(at, -1.0);
        assert_eq!(tops(h)[0], 0);
        // Пальцы копят путь до ряда.
        h.touch(at, Some((0.0, -12.0)));
        assert_eq!(tops(h)[0], 0);
        h.touch(at, Some((0.0, -12.0)));
        assert_eq!(tops(h)[0], 1);
        // Переход к вкладке показывает её ряд.
        h.key("Ctrl+Tab");
        assert!(drawn(h, false).contains(&MANY[0].to_owned()));
        assert_eq!(tops(h)[0], 0);
        // Шире окно - меньше рядов, прокрутка в их пределах.
        h.key("Ctrl+Shift+Tab");
        assert_eq!(tops(h)[0], last);
        h.resize(2400.0, 400.0);
        assert_eq!(tops(h)[0], 0);
        assert_eq!(height(h), one);
    });
}

#[test]
fn only_the_panel_with_the_keys_rolls_and_the_other_shows_its_tab() {
    in_both_orders(&many(), |h| {
        opened(h, &MANY[..17]);
        h.open(MANY[17], true);
        assert!(h.tabs().ends_with("|!*18.txt"));
        let before = tops(h);
        let band = place(h, &tab_bar_area(false));
        let at = Point {
            x: band.x + 50.0,
            y: band.y + 20.0,
        };
        h.wheel(at, -1.0);
        assert_eq!(tops(h), before, "полоса без клавиш не листается");
        assert!(drawn(h, false).contains(&MANY[16].to_owned()));
        // Уже - рядов больше, а показанная другой панели видна.
        h.resize(700.0, 400.0);
        assert!(tops(h)[0] > before[0]);
        assert!(drawn(h, false).contains(&MANY[16].to_owned()));
    });
}

#[test]
fn rolled_rows_stay_when_the_tab_goes_to_the_other_panel() {
    in_both_orders(&many(), |h| {
        opened(h, &MANY);
        let last = tops(h)[0];
        h.key("Alt+Shift+Right");
        assert!(h.tabs().ends_with("*17.txt|!*18.txt"));
        assert!(tops(h)[0] >= last, "{:?}", tops(h));
        assert_eq!(tops(h)[1], 0);
        assert!(drawn(h, false).contains(&MANY[16].to_owned()));
    });
}

#[test]
fn neighbours_make_room_and_the_dropped_tab_takes_it() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt", "c.txt"]);
        let (a, b) = (h.tab("a.txt"), h.tab("b.txt"));
        // Ближе порога - не перетаскивание.
        let near = Point {
            x: b.x + DRAG_THRESHOLD - 1.0,
            ..b
        };
        drag_tab(h, "b.txt", near);
        assert!(!h.visible(&DRAG_PREVIEW));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.exec.move_pointer(a);
        assert!(h.visible(&DRAG_PREVIEW));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        assert_eq!(drawn(h, false), ["a.txt", "c.txt"], "b.txt - над окном");
        // "a.txt" плавно движется на место "b.txt" и доходит.
        let on_the_way = h.tab("a.txt").x;
        assert!(a.x < on_the_way && on_the_way < b.x, "{on_the_way}");
        h.wait(1000);
        let there = h.tab("a.txt").x;
        assert!((there - b.x).abs() < 1.0, "{there} {}", b.x);
        // Перетаскиваемое - там же относительно указателя, где его взяли.
        assert!((place(h, &DRAG_PREVIEW).x - (a.x - 2.0 - 34.0)).abs() < 1.0);
        h.exec.release(a, Button::Left);
        assert_eq!(h.tabs(), "!*b.txt a.txt c.txt|");
        assert_eq!(h.focus(), h.text_area("b.txt"));
        // Отпущенная плавно доходит до места, соседи уже на местах.
        assert!(h.visible(&DRAG_PREVIEW) && h.exec.is_animating());
        assert_eq!(drawn(h, false), ["a.txt", "c.txt"]);
        h.wait(1000);
        assert!(!h.visible(&DRAG_PREVIEW) && !h.exec.is_animating());
        assert_eq!(drawn(h, false), ["b.txt", "a.txt", "c.txt"]);
    });
}

/// Место броска - по рядам без перетаскиваемой вкладки; отпущенная плавно движется от точки броска.
#[test]
fn drop_slot_is_counted_without_the_dragged_tab() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt", "c.txt"]);
        let (rect, _) = h
            .rows(&tab_bar_area(false))
            .into_iter()
            .find(|(_, name)| name == "b.txt")
            .unwrap();
        let to = Point {
            x: rect.x + rect.width,
            y: rect.y + rect.height / 2.0,
        };
        drag_tab(h, "a.txt", to);
        h.wait(1000);
        let flying = place(h, &DRAG_PREVIEW);
        h.exec.release(to, Button::Left);
        assert_eq!(h.tabs(), "!b.txt c.txt *a.txt|");
        assert!(
            (place(h, &DRAG_PREVIEW).x - flying.x).abs() < 1.0,
            "доезжает от точки броска"
        );
        assert!(h.exec.is_animating());
        h.wait(1000);
        assert!(!h.visible(&DRAG_PREVIEW));
        assert_eq!(drawn(h, false), ["b.txt", "c.txt", "a.txt"]);
    });
}

/// Колесо над полосой панели без фокуса не листает и полосу с фокусом.
#[test]
fn wheel_over_the_other_strip_leaves_the_own_rows() {
    in_both_orders(&many(), |h| {
        opened(h, &MANY[..17]);
        h.open(MANY[17], true);
        h.click(&h.text_area(MANY[16]), 0, 0);
        assert!(h.tabs().starts_with('!'), "{}", h.tabs());
        let before = tops(h);
        assert!(before[0] > 0, "{before:?}");
        let band = place(h, &tab_bar_area(true));
        let at = Point {
            x: band.x + 30.0,
            y: band.y + 10.0,
        };
        h.wheel(at, -1.0);
        assert_eq!(tops(h), before);
    });
}

/// Ctrl+2 при одной панели фокус не уводит.
#[test]
fn keys_stay_when_there_is_no_right_panel() {
    in_both_orders(ABC, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+2");
        h.key("x");
        assert_eq!(h.text("a.txt"), "xа\nб\n");
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

#[test]
fn cancelled_tab_goes_back_home() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt", "c.txt"]);
        for way in ["Esc", "окно", "мимо"] {
            let (a, home) = (h.tab("a.txt"), h.tab("c.txt"));
            drag_tab(h, "c.txt", a);
            match way {
                "Esc" => h.key("Esc"),
                "окно" => h.exec.pointer_left(),
                _ => {
                    let text = Point { x: 300.0, y: 300.0 };
                    h.exec.move_pointer(text);
                    h.exec.release(text, Button::Left);
                }
            }
            assert_eq!(h.tabs(), "!a.txt b.txt *c.txt|", "{way}");
            assert!(h.exec.is_animating(), "{way}");
            h.wait(1000);
            assert!(!h.visible(&DRAG_PREVIEW), "{way}");
            assert_eq!(h.tab("c.txt"), home, "{way}");
            assert_eq!(h.tab("a.txt"), a, "{way}");
            h.exec.release(a, Button::Left);
        }
    });
}

#[test]
fn tab_dropped_on_the_right_half_opens_a_panel() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt"]);
        let sheet = h.see::<PaneRects>(&()).unwrap().0[0].unwrap().page;
        let left = sheet.left as f64;
        let at = |share: f64| Point {
            x: left + sheet.width as f64 * share,
            y: 250.0,
        };
        let hovered = |h: &Harness| {
            let list = h.exec.drawn(&PANE_CORNERS).next().unwrap();

            list.items()
                .iter()
                .any(|it| matches!(it, Item::FillAlpha { .. }))
        };
        drag_tab(h, "b.txt", at(0.4));
        assert!(!hovered(h), "левая половина - не цель");
        h.exec.move_pointer(at(0.6));
        assert!(hovered(h));
        h.exec.release(at(0.6), Button::Left);
        assert!(!hovered(h));
        assert_eq!(h.tabs(), "*a.txt|!*b.txt");
        h.wait(1000);
        // В другую полосу - перед вкладкой под указателем.
        let to = h.tab("b.txt");
        drag_tab(h, "a.txt", to);
        assert!(!hovered(h));
        h.exec.release(to, Button::Left);
        assert_eq!(h.tabs(), "!*a.txt b.txt|", "левая опустела и закрыта");
        h.wait(1000);
        // Одной вкладке новая панель не нужна.
        h.close("b.txt");
        h.settle();
        drag_tab(h, "a.txt", at(0.6));
        assert!(!hovered(h));
        h.exec.release(at(0.6), Button::Left);
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

#[test]
fn drag_follows_the_renamed_file_and_ends_with_the_closed_one() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt"]);
        let a = h.tab("a.txt");
        drag_tab(h, "b.txt", a);
        h.rename("b.txt", "d.txt");
        h.settle();
        assert!(h.visible(&DRAG_PREVIEW));
        h.exec.release(a, Button::Left);
        assert_eq!(h.tabs(), "!*d.txt a.txt|");
        h.wait(1000);
        let d = h.tab("d.txt");
        drag_tab(h, "a.txt", d);
        h.close("a.txt");
        h.settle();
        assert!(!h.visible(&DRAG_PREVIEW));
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
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt", "c.txt"]);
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
    let acts = [
        (KeyAction::TabsCloseOthers, "!*b.txt|*d.txt"),
        (KeyAction::TabsCloseRight, "!a.txt *b.txt|*d.txt"),
        (KeyAction::TabsClosePane, "!*d.txt|"),
        (KeyAction::TabsClose, "!a.txt *c.txt|*d.txt"),
    ];
    let files = [ABC, &[("d.txt", "г")]].concat();
    for (act, after) in acts {
        in_both_orders(&files, |h| {
            opened(h, &["a.txt", "b.txt", "c.txt", "|d.txt"]);
            let b = h.tab("b.txt");
            h.click_at(b, Button::Left);
            h.bind(act);
            h.key("Ctrl+Alt+K");
            h.settle();
            assert_eq!(h.tabs(), after, "{act:?}");
        });
    }
}

fn menu(h: &Harness) -> Option<&OpenMenuView> {
    h.see::<OpenMenu>(&())
}

#[test]
fn menu_of_a_tab_acts_on_that_tab() {
    let root = |h: &Harness| h.path("a.txt").display().to_string();
    let items = [
        (UiText::CloseItem, "!b.txt *c.txt|"),
        (UiText::CloseOthers, "!*a.txt|"),
        (UiText::CloseRight, "!*a.txt|"),
        (UiText::CloseAll, "!|"),
        (UiText::MoveToOtherPane, "b.txt *c.txt|!*a.txt"),
        (UiText::CopyPath, "!a.txt b.txt *c.txt|"),
        (UiText::CopyPathFromRoot, "!a.txt b.txt *c.txt|"),
        (UiText::CopyName, "!a.txt b.txt *c.txt|"),
    ];
    for (row, (label, after)) in items.into_iter().enumerate() {
        in_both_orders(ABC, |h| {
            opened(h, &["a.txt", "b.txt", "c.txt"]);
            let at = h.tab("a.txt");
            h.click_at(at, Button::Right);
            assert_eq!(
                h.tabs(),
                "!a.txt b.txt *c.txt|",
                "меню вкладку не показывает"
            );
            assert_eq!(menu(h).unwrap().items.len(), 8);
            assert_eq!(menu(h).unwrap().items[row].text, t(label));
            for _ in 0..row {
                h.key("Down");
            }
            h.key("Enter");
            h.settle();
            assert!(menu(h).is_none());
            assert_eq!(h.tabs(), after, "{label:?}");
            let copied = match label {
                UiText::CopyPath => Some(root(h)),
                UiText::CopyPathFromRoot | UiText::CopyName => Some("a.txt".to_owned()),
                _ => None,
            };
            assert_eq!(h.copied(), copied);
            if let Some(text) = copied {
                let said = Phrase::CopiedText(&text).to_string();
                assert_eq!(h.notice(), Some((&*said, Tone::Done)));
            }
        });
    }
}

#[test]
fn second_press_closes_the_menu_and_another_tab_opens_its_own() {
    in_both_orders(ABC, |h| {
        h.resize(1600.0, 400.0);
        opened(h, &["a.txt", "b.txt", "|c.txt"]);
        let (a, b, c) = (h.tab("a.txt"), h.tab("b.txt"), h.tab("c.txt"));
        h.click_at(a, Button::Right);
        assert_eq!(h.tabs(), "!a.txt *b.txt|*c.txt", "клавиши - панели вкладки");
        assert!(menu(h).is_some());
        // Меню встало под указателем: вкладка видна левее.
        h.click_at(Point { x: a.x - 10.0, ..a }, Button::Right);
        assert!(menu(h).is_none());
        h.click_at(a, Button::Right);
        h.click_at(c, Button::Right);
        assert!(menu(h).is_some(), "такая же первая, но правой панели");
        assert_eq!(h.tabs(), "a.txt *b.txt|!*c.txt");
        // Вкладка под меню закрыта: выбирать не о чем.
        h.click_at(b, Button::Right);
        h.close("b.txt");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.tabs(), "!*a.txt|*c.txt");
    });
}

#[test]
fn delete_closes_a_menu_without_forget() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt"]);
        let at = h.tab("a.txt");
        h.click_at(at, Button::Right);
        h.key("Delete");
        assert!(menu(h).is_none());
        assert_eq!(h.tabs(), "!a.txt *b.txt|");
    });
}

#[test]
fn path_of_the_shown_file_is_copied_by_its_keys() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt"]);
        for (act, text) in [
            (KeyAction::PathCopy, h.path("b.txt").display().to_string()),
            (KeyAction::PathCopyFromRoot, "b.txt".into()),
            (KeyAction::PathCopyName, "b.txt".into()),
        ] {
            h.bind(act);
            h.key("Ctrl+Alt+K");
            assert_eq!(h.copied(), Some(text), "{act:?}");
        }
    });
}

fn share(h: &Harness) -> f32 {
    h.see::<Split>(&()).unwrap().left_share
}

#[test]
fn border_between_the_panels_is_dragged_within_its_limits() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "|b.txt"]);
        let gap = |h: &Harness| {
            let gap = h.see::<WindowLayout>(&()).unwrap().dividers[1].unwrap();

            Point {
                x: gap.left as f64 + 3.0,
                y: 200.0,
            }
        };
        let at = gap(h);
        h.exec.move_pointer(at);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::EwResize);
        h.exec.press(at, Button::Left);
        let to = Point {
            x: at.x + 100.0,
            ..at
        };
        h.exec.move_pointer(to);
        assert!((gap(h).x - to.x).abs() <= 1.0);
        let left = h.see::<WindowLayout>(&()).unwrap().columns[0].width;
        let words: Vec<String> = h
            .rows(&PANE_CORNERS)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(words, [format!("{left} px"), t(UiText::SplitEven).into()]);
        assert_eq!(place(h, &h.text_area("a.txt")).width, left as f64);
        for (x, limit) in [(0.0, MIN_LEFT_SHARE), (800.0, 1.0 - MIN_LEFT_SHARE)] {
            h.exec.move_pointer(Point { x, ..at });
            assert_eq!(share(h), limit);
        }
        h.exec.release(to, Button::Left);
        // Второе нажатие подряд делит поровну; доля переживает закрытие панели.
        let at = gap(h);
        h.exec.move_pointer(at);
        h.click_times(at, Button::Left, 2);
        assert_eq!(share(h), 0.5);
    });
}

#[test]
fn hidden_panel_of_files_leaves_a_rail_and_comes_back_as_wide() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt"]);
        let rooms = |h: &Harness| *h.see::<WindowLayout>(&()).unwrap();
        let before = rooms(h);
        assert_eq!(
            (before.panel.width, before.collapsed_panel.width),
            (DEFAULT_PANEL_WIDTH as usize, 0)
        );
        h.exec.send(LayoutMsg::ExpandPanel);
        assert_eq!(rooms(h), before, "показанная показана");
        h.exec.send(LayoutMsg::TogglePanel);
        let hidden = rooms(h);
        assert_eq!((hidden.panel.width, hidden.collapsed_panel.width), (0, 30));
        assert_eq!(hidden.dividers[0], None);
        assert_eq!(place(h, &EDITOR).x, 30.0);
        h.exec.send(LayoutMsg::ExpandPanel);
        assert_eq!(rooms(h), before);
        // Проекта нет - нет ни её, ни свёрнутой панели.
        h.exec.set_project("".into());
        assert_eq!(
            (rooms(h).panel.width, rooms(h).collapsed_panel.width),
            (0, 0)
        );
        let root = h.path("");
        h.exec.set_project(root);
    });
}

#[test]
fn empty_editor_offers_the_searches() {
    in_both_orders(ABC, |h| {
        let words = |h: &Harness| -> Vec<String> {
            h.rows(&EDITOR).into_iter().map(|(_, text)| text).collect()
        };
        assert_eq!(words(h)[0], t(UiText::NoOpenFiles));
        let (rect, _) = h
            .rows(&EDITOR)
            .into_iter()
            .find(|(_, text)| text == t(UiText::FindFile))
            .unwrap();
        let at = Point {
            x: rect.x + 3.0,
            y: rect.y + 5.0,
        };
        h.exec.move_pointer(at);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(at, Button::Left);
        let line = h.see::<crate::search::view::Prompt>(&());
        assert_eq!(
            line.map(|it| it.kind),
            Some(crate::search::view::SearchKind::File)
        );
        h.key("Esc");
        h.open("a.txt", false);
        assert_eq!(words(h), [] as [String; 0], "есть вкладка");
        h.key("Ctrl+W");
        assert_eq!(words(h)[0], t(UiText::NoOpenFiles));
    });
}

/// Имена символами, которых в своих шрифтах нет, ждут шрифтов системы.
#[test]
fn rows_are_laid_anew_when_the_fonts_of_the_system_come() {
    let names: Vec<String> = (0..6).map(|at| format!("漢字漢字漢字漢字{at}")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, "x")).collect();
    in_both_orders(&files, |h| {
        for name in &names {
            h.open(name, false);
        }
        let mut fonts = FontDatabase::new();
        for path in pepe_replay::FONTS {
            fonts.load_font_file(path).expect("шрифт прочитан");
        }
        h.exec.system_fonts(&fonts);
        let views = h.exec.views();
        let pane = h.see::<PaneRects>(&()).unwrap().0[0].unwrap();
        let wide = |name: &String| {
            let name = views.fonts().width(Face::Body, name, views.style().scale);

            tab_width(name, 1.0)
        };
        let widths: Vec<f32> = names.iter().map(wide).collect();
        let (rows, _) = tab_row(1.0, &widths, pane.tabs.width, 0);
        assert_eq!(pane.tabs.height, tab_row_top(rows.min(3), 1.0));
    });
}

#[test]
fn renamed_files_keep_their_places_in_both_panels() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt", "|c.txt"]);
        h.rename("b.txt", "e.txt");
        h.rename("c.txt", "f.txt");
        h.settle();
        assert_eq!(h.tabs(), "a.txt *e.txt|!*f.txt");
        assert_eq!(drawn(h, false), ["a.txt", "e.txt"]);
        assert_eq!(h.focus(), h.text_area("f.txt"));
        assert!(h.visible(&h.text_area("e.txt")));
    });
}

/// Другая вкладка закрыта посреди перетаскивания: перетаскиваемая остаётся в руке.
#[test]
fn dragged_tab_outlives_another_closed() {
    in_both_orders(ABC, |h| {
        opened(h, &["a.txt", "b.txt", "c.txt"]);
        let a = h.tab("a.txt");
        drag_tab(h, "b.txt", a);
        assert!(h.visible(&DRAG_PREVIEW));
        h.exec.send(crate::texts::msg::TextsMsg::Close {
            paths: vec![h.path("c.txt")],
        });
        h.settle();
        assert!(h.visible(&DRAG_PREVIEW), "несомая - в руке");
    });
}
