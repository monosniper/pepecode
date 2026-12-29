//! Сценарии закрытия и объединения панелей: действия над панелями, вопрос о правках, состав меню
//! вкладки и отказы в строке статуса.

use pepe_ui::{
    draw::parts::Tone,
    keys::KeyAction,
    text::{UiText, t},
};

use super::harness::{BOUND_SHORTCUT, Harness, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::Button,
        place_of,
        view::{AreaId, AreaKey, Point},
    },
    popup::view::{Dialog, OpenMenu},
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "а\n"),
    ("b.txt", "б\n"),
    ("c.txt", "в\n"),
    ("d.txt", "г\n"),
];

const CLOSE_PANE: &str = "Ctrl+Alt+W";
const CLOSE_ALL_PANES: &str = "Ctrl+Alt+Shift+W";
const MERGE: &str = "Ctrl+Alt+Backslash";

const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

/// Три панели: "a *b", справа от неё "c", под ней "d". Активна панель с `c.txt`.
fn three_panes(h: &mut Harness) {
    h.open("a.txt", false);
    h.open("b.txt", false);
    h.open("c.txt", true);
    h.open("d.txt", false);
    h.key("Ctrl+Shift+Backslash");
    h.key("Ctrl+Alt+Shift+Up");
    assert_eq!(h.tabs(), "a.txt *b.txt|!*c.txt|*d.txt");
}

/// Набирает букву в тексте файла `name`, показанного в своей панели.
fn edit(h: &mut Harness, name: &str) {
    h.click(&h.text_area(name), 0, 0);
    h.key("x");
    assert!(h.is_dirty(name));
}

fn is_asking(h: &Harness) -> bool {
    h.popup(AreaId::Modal)
}

/// О скольких файлах спрашивает окошко.
fn asked_files(h: &Harness) -> usize {
    h.see::<Dialog>(&AreaId::Modal)
        .expect("вопрос")
        .checks
        .len()
}

fn menu_items(h: &Harness) -> Vec<String> {
    let menu = h.see::<OpenMenu>(&()).expect("меню");

    menu.items.iter().map(|item| item.text.clone()).collect()
}

/// Пункты меню вкладки `name` до копирования путей.
fn tab_menu(h: &mut Harness, name: &str) -> Vec<String> {
    let tab_point = h.tab(name);
    h.click_at(tab_point, Button::Right);
    let mut items = menu_items(h);
    h.key("Esc");
    let paths = [UiText::CopyPath, UiText::CopyPathFromRoot, UiText::CopyName].map(t);
    assert_eq!(items.split_off(items.len() - paths.len()), paths);

    items
}

/// Выбирает в открытом меню пункт `text`.
fn choose(h: &mut Harness, text: &str) {
    let items = menu_items(h);
    let row = items.iter().position(|item| item == text);
    for _ in 0..row.unwrap_or_else(|| panic!("{text}: {items:?}")) {
        h.key("Down");
    }
    h.key("Enter");
    h.settle();
}

/// Точка полосы панели с номером `index` справа от вкладок.
fn empty_bar_point(h: &Harness, index: usize) -> Point {
    let tab_bar = place_of(&h.exec, &h.tab_bar(index)).expect("полоса");

    Point {
        x: tab_bar.x + tab_bar.width - 3.0,
        y: tab_bar.y + 10.0,
    }
}

#[test]
fn all_tabs_of_all_panes_are_closed() {
    in_both_orders(FILES, |h| {
        three_panes(h);
        h.key(CLOSE_ALL_PANES);
        h.settle();
        assert!(!is_asking(h));
        assert_eq!((&*h.tabs(), &*h.splits()), ("!|", "*"));
        // В единственной панели закрываются все её вкладки.
        h.open("a.txt", false);
        h.open("b.txt", false);
        h.key(CLOSE_ALL_PANES);
        h.settle();
        assert_eq!(h.tabs(), "!|");
    });
}

/// О правках во всех панелях - один вопрос. Отмена оставляет правленые, "Сохранить" пишет их и
/// закрывает.
#[test]
fn unsaved_tabs_of_all_panes_are_asked_about_once() {
    in_both_orders(FILES, |h| {
        three_panes(h);
        edit(h, "b.txt");
        edit(h, "d.txt");
        h.key(CLOSE_ALL_PANES);
        h.settle();
        assert_eq!(h.title().as_deref(), Some(t(UiText::SaveBeforeClose)));
        assert_eq!(asked_files(h), 2);
        h.key("Esc");
        h.settle();
        assert!(!is_asking(h));
        assert_eq!(h.tabs(), "*b.txt|!*d.txt");
        h.key(CLOSE_ALL_PANES);
        h.key("Enter");
        h.settle();
        assert!(!is_asking(h), "второго вопроса нет");
        assert_eq!(h.tabs(), "!|");
        assert_eq!(h.on_disk("b.txt"), "xб\n");
        assert_eq!(h.on_disk("d.txt"), "xг\n");
    });
}

/// Место закрытой панели занимает соседняя, и фокус переходит к ней.
#[test]
fn closed_pane_gives_its_place_to_the_neighbour() {
    in_both_orders(FILES, |h| {
        three_panes(h);
        h.key(CLOSE_PANE);
        h.settle();
        assert_eq!(h.tabs(), "a.txt *b.txt|!*d.txt");
        assert_eq!(h.splits(), "(right 0.5 * 0.5 *)");
        assert_eq!(h.focus(), h.text_area("d.txt"));
        h.key("Ctrl+1");
        h.key(CLOSE_PANE);
        h.settle();
        assert_eq!((&*h.tabs(), &*h.splits()), ("!*d.txt|", "*"));
        assert_eq!(h.focus(), h.text_area("d.txt"));
        h.key(CLOSE_PANE);
        h.settle();
        assert_eq!(h.tabs(), "!*d.txt|", "единственная панель остаётся");
        assert_eq!(h.notice(), Some((t(UiText::NoPaneToClose), Tone::Error)));
    });
}

#[test]
fn pane_with_unsaved_tabs_closes_after_the_answer() {
    in_both_orders(FILES, |h| {
        three_panes(h);
        edit(h, "d.txt");
        edit(h, "b.txt");
        h.key(CLOSE_PANE);
        h.settle();
        assert_eq!(asked_files(h), 1);
        h.key("Esc");
        h.settle();
        assert_eq!(h.tabs(), "!*b.txt|*c.txt|*d.txt");
        h.key(CLOSE_PANE);
        h.click_label(&MODAL, t(UiText::DontSave));
        h.settle();
        assert_eq!(h.tabs(), "!*c.txt|*d.txt");
        assert_eq!(h.on_disk("b.txt"), "б\n");
        assert!(h.is_dirty("d.txt"), "другая панель не тронута");
    });
}

/// Вкладки собираются в панели с фокусом в том порядке, в каком стояли панели; правки остаются, и
/// ничего не спрошено.
#[test]
fn merged_panes_keep_every_tab_and_their_order() {
    in_both_orders(FILES, |h| {
        three_panes(h);
        edit(h, "c.txt");
        h.key(MERGE);
        h.settle();
        assert!(!is_asking(h));
        assert_eq!(h.tabs(), "!a.txt b.txt *c.txt d.txt|");
        assert_eq!(h.splits(), "*");
        assert_eq!(h.focus(), h.text_area("c.txt"));
        assert!(h.is_dirty("c.txt"));
        h.key(MERGE);
        assert_eq!(h.tabs(), "!a.txt b.txt *c.txt d.txt|");
        assert_eq!(h.notice(), Some((t(UiText::NothingToMerge), Tone::Error)));
    });
}

/// Пункты меню вкладки делают то же, что сочетания, с панелью этой вкладки.
#[test]
fn tab_menu_closes_and_merges_panes() {
    let expected_tabs = [
        (KeyAction::PaneClose, "!*c.txt|*d.txt"),
        (KeyAction::TabsCloseAllPanes, "!|"),
        (KeyAction::PaneMerge, "!a.txt *b.txt c.txt d.txt|"),
    ];
    for (action, expected) in expected_tabs {
        in_both_orders(FILES, |h| {
            three_panes(h);
            let tab_point = h.tab("a.txt");
            h.click_at(tab_point, Button::Right);
            choose(h, action.name());
            assert_eq!(h.tabs(), expected, "{action:?}");
        });
    }
}

/// Правая кнопка в полосе мимо вкладок открывает меню вкладки, показанной в этой панели.
#[test]
fn empty_part_of_the_tab_bar_opens_the_menu_of_the_shown_tab() {
    in_both_orders(FILES, |h| {
        three_panes(h);
        let shown_items = tab_menu(h, "b.txt");
        h.key("Ctrl+2");
        let point = empty_bar_point(h, 0);
        h.click_at(point, Button::Right);
        assert_eq!(h.tabs(), "!a.txt *b.txt|*c.txt|*d.txt");
        assert_eq!(menu_items(h)[..shown_items.len()], shown_items);
        choose(h, t(UiText::CloseItem));
        assert_eq!(h.tabs(), "!*a.txt|*c.txt|*d.txt");
        // Второе нажатие закрывает меню. Оно открылось под указателем, поэтому нажатие - выше.
        h.click_at(point, Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_some());
        let above_menu = Point {
            y: point.y - 6.0,
            ..point
        };
        h.click_at(above_menu, Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_none());
        h.key(CLOSE_ALL_PANES);
        h.settle();
        let point = empty_bar_point(h, 0);
        h.click_at(point, Button::Right);
        assert!(h.see::<OpenMenu>(&()).is_none(), "вкладок нет");
    });
}

/// В меню нет пунктов, которые ничего не сделают или закроют ту же вкладку, что "Закрыть".
#[test]
fn tab_menu_has_only_items_that_do_something() {
    let close = t(UiText::CloseItem);
    let [others, right, all] = [UiText::CloseOthers, UiText::CloseRight, UiText::CloseAll].map(t);
    let [
        pane,
        all_panes,
        merge,
        split_right,
        split_down,
        to_left,
        to_right,
    ] = [
        KeyAction::PaneClose,
        KeyAction::TabsCloseAllPanes,
        KeyAction::PaneMerge,
        KeyAction::TabsSplitRight,
        KeyAction::TabsSplitDown,
        KeyAction::TabsToLeftPane,
        KeyAction::TabsToRightPane,
    ]
    .map(KeyAction::name);
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        assert_eq!(tab_menu(h, "a.txt"), [close], "вкладка одна во всём окне");
        h.open("b.txt", false);
        assert_eq!(
            tab_menu(h, "a.txt"),
            [close, others, right, all, split_right, split_down]
        );
        assert_eq!(
            tab_menu(h, "b.txt"),
            [close, others, all, split_right, split_down],
            "последняя вкладка"
        );
        h.open("c.txt", true);
        assert_eq!(
            tab_menu(h, "a.txt"),
            [
                close,
                others,
                right,
                all,
                pane,
                all_panes,
                split_right,
                split_down,
                to_right,
                merge
            ]
        );
        assert_eq!(
            tab_menu(h, "c.txt"),
            [close, all_panes, to_left, merge],
            "вкладка одна в своей панели"
        );
    });
}

/// Сочетание, которому нечего закрыть или объединить, ничего не меняет и говорит почему.
#[test]
fn shortcuts_without_effect_say_why() {
    let refusals = [
        (KeyAction::TabsCloseOthers, UiText::NoOtherTabs),
        (KeyAction::TabsCloseRight, UiText::NoTabsToTheRight),
        (KeyAction::PaneClose, UiText::NoPaneToClose),
        (KeyAction::PaneMerge, UiText::NothingToMerge),
    ];
    for (action, reason) in refusals {
        in_both_orders(FILES, |h| {
            h.open("a.txt", false);
            h.bind(action);
            h.key(BOUND_SHORTCUT);
            h.settle();
            assert_eq!(h.tabs(), "!*a.txt|", "{action:?}");
            assert_eq!(h.notice(), Some((t(reason), Tone::Error)), "{action:?}");
        });
    }
}

/// Без вкладок об этом говорят все сочетания закрытия, кроме "Закрыть вкладку".
#[test]
fn shortcuts_without_tabs_say_that_there_are_none() {
    let refusals = [
        (KeyAction::TabsClose, None),
        (KeyAction::TabsCloseOthers, Some(UiText::NoTabsToClose)),
        (KeyAction::TabsCloseRight, Some(UiText::NoTabsToClose)),
        (KeyAction::TabsClosePane, Some(UiText::NoTabsToClose)),
        (KeyAction::PaneClose, Some(UiText::NoTabsToClose)),
        (KeyAction::TabsCloseAllPanes, Some(UiText::NoTabsToClose)),
        (KeyAction::PaneMerge, Some(UiText::NothingToMerge)),
    ];
    for (action, reason) in refusals {
        in_both_orders(FILES, |h| {
            h.bind(action);
            h.key(BOUND_SHORTCUT);
            h.settle();
            let expected = reason.map(|reason| (t(reason), Tone::Error));
            assert_eq!(h.notice(), expected, "{action:?}");
        });
    }
}

/// Один из файлов не записался: его вкладка остаётся, а вкладка записанного закрывается, в каком бы
/// порядке ни кончились записи.
#[test]
fn unwritten_file_does_not_keep_the_tabs_of_the_others() {
    for unwritten in ["b.txt", "d.txt"] {
        in_both_orders(FILES, |h| {
            let in_cp1251 = b"\xcf\xf0\xe8\xe2\xe5\xf2, \xec\xe8\xf0: \xfd\xf2\xee \xef\xf0\xee\xe2\xe5\xf0\xea\xe0\n";
            std::fs::write(h.path(unwritten), in_cp1251).unwrap();
            for name in ["b.txt", "d.txt"] {
                h.open(name, false);
                h.key(if name == unwritten { "✓" } else { "x" });
            }
            h.key(CLOSE_ALL_PANES);
            h.key("Enter");
            h.settle();
            assert_eq!(h.tabs(), format!("!*{unwritten}|"));
            assert!(h.is_dirty(unwritten));
        });
    }
}
