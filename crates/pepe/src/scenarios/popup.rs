//! Окошки вопросов и меню: клавиши, указатель, очередь, ответы, рисование.

use pepe_lib::keymap::key_press::press;
use pepe_ui::{
    draw::parts::{Focus, POPUP_ROWS},
    keys::KeyAction,
    text::{UiText, t},
};

use super::{
    harness::{HEIGHT, Harness, WIDTH, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    exec::{
        ComponentId, Reply,
        input::{Action, Button, CursorIcon, DOUBLE_CLICK_TIME, HitSpot, TooltipText},
        view::{AreaId, AreaKey, OpenCause, Point, Rect, Tooltip},
    },
    panes::view::text_area,
    popup::{
        msg::{
            Anchor, Item, ItemIcon, LocationsHeader, MenuRequest, PopupAnswer, PopupMsg,
            PopupQuestion, PopupRequest, QuestionOption,
        },
        view::{Dialog, DialogView, OpenMenu, OpenMenuView},
    },
    status::msg::StatusMsg,
};

const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};
const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};
const ONE: &[(&str, &str)] = &[("a.rs", "один\nдва\nтри\n")];

fn at(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn ask(h: &mut Harness, ask: PopupRequest) {
    h.exec.send(ObserverProbeMsg::AskPopup(Box::new(ask)));
}

fn menu(h: &Harness) -> &OpenMenuView {
    h.see::<OpenMenu>(&()).expect("меню нет")
}

fn dialog(h: &Harness) -> &DialogView {
    h.see::<Dialog>(&AreaId::Modal).expect("окошка нет")
}

/// Последний ответ тестовому компоненту.
fn last(h: &Harness) -> Option<Reply<PopupAnswer>> {
    let note = h.see::<ObserverLog>(&())?;

    note.chosen.last().cloned()
}

fn count(h: &Harness) -> usize {
    h.see::<ObserverLog>(&())
        .map_or(0, |note| note.chosen.len())
}

fn option_answer(option: usize, checks: &[bool]) -> Option<Reply<PopupAnswer>> {
    let checks = checks.to_vec();

    Some(Reply::Answered(PopupAnswer::Button { option, checks }))
}

fn item_answer(item: usize, in_other_pane: bool) -> Option<Reply<PopupAnswer>> {
    Some(Reply::Answered(PopupAnswer::Item {
        item,
        in_other_pane,
    }))
}

/// Окошко с двумя строками и тремя кнопками.
fn question() -> PopupQuestion {
    PopupQuestion {
        title: "Вопрос".into(),
        text: "пояснение".into(),
        checks: vec![("первая".into(), true), ("вторая".into(), false)],
        options: vec![
            QuestionOption::danger("Нет"),
            QuestionOption::new("Отмена"),
            QuestionOption::new("Да"),
        ],
        primary: 2,
        cancel: Some(1),
        ..PopupQuestion::default()
    }
}

fn item(text: &str) -> Item {
    Item {
        text: text.into(),
        ..Item::default()
    }
}

fn listing(items: Vec<Item>) -> MenuRequest {
    MenuRequest {
        cause: None,
        anchor: Anchor::Point(at(100.0, 60.0)),
        items,
        two_line_rows: false,
        locations_header: None,
    }
}

/// Недавние проекты и выбор папки.
fn projects() -> Vec<Item> {
    let root = |name: &str| Item {
        detail: "~/code".into(),
        icon: Some(ItemIcon::Folder),
        removable: true,
        ..item(name)
    };

    vec![root("alpha"), root("beta"), item("Открыть папку")]
}

fn ask_menu(h: &mut Harness, items: Vec<Item>) {
    ask(h, PopupRequest::Menu(listing(items)));
}

/// Меню действий у текста, открытое клавишей или кнопкой `spot`.
fn acts(h: &mut Harness, acts: &[KeyAction], spot: HitSpot) {
    let (act, area) = (Action::Menu, text_area(h.path("a.rs")));
    h.exec.send(PopupMsg::Menu {
        cause: OpenCause { action: act, spot },
        area,
        anchor: Anchor::Point(at(100.0, 60.0)),
        acts: acts.to_vec(),
        enabled: Vec::new(),
    });
}

#[test]
fn keys_walk_the_rows_and_the_buttons_of_a_window() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        ask(h, PopupRequest::Question(question()));
        assert_eq!(dialog(h).focus, Focus::Button(2), "основная");
        assert_eq!(dialog(h).note, "");
        h.key("Enter");
        assert_eq!(last(h), option_answer(2, &[true, false]));
        assert!(!h.popup(AreaId::Modal));

        ask(h, PopupRequest::Question(question()));
        h.key("Tab");
        assert_eq!(dialog(h).focus, Focus::Row(0));
        assert_ne!(dialog(h).note, "", "подсказка: Enter не нажимает");
        h.key("Enter");
        assert!(h.popup(AreaId::Modal));
        h.key("Down");
        h.key("Space");
        assert!(dialog(h).checks[1].2);
        h.key("Tab");
        h.key("Right");
        assert_eq!(dialog(h).focus, Focus::Button(1));
        h.key("Esc");
        assert_eq!(last(h), option_answer(1, &[true, true]), "Esc - отказ");
        // Набор окошко не пропускает.
        ask(h, PopupRequest::Question(question()));
        h.key("x");
        assert_eq!(h.text("a.rs"), ONE[0].1);
    });
}

#[test]
fn window_without_a_refusal_is_dropped_only_by_its_cross() {
    in_both_orders(ONE, |h| {
        let cancel = None;
        ask(
            h,
            PopupRequest::Question(PopupQuestion {
                cancel,
                ..question()
            }),
        );
        h.key("Esc");
        assert!(h.popup(AreaId::Modal));
        let place = crate::exec::place_of(&h.exec, &MODAL).unwrap();
        let cross = at(place.x + place.width - 32.0, place.y + 32.0);
        h.click_at(cross, Button::Left);
        assert!(!h.popup(AreaId::Modal));
        assert_eq!(last(h), Some(Reply::Withdrawn));
        // С отказом крестик - он.
        ask(h, PopupRequest::Question(question()));
        h.click_at(cross, Button::Left);
        assert_eq!(last(h), option_answer(1, &[true, false]));
    });
}

#[test]
fn window_is_pressed_where_it_is_drawn() {
    in_both_orders(ONE, |h| {
        ask(h, PopupRequest::Question(question()));
        h.exec.move_pointer(h.label(&MODAL, "вторая"));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_label(&MODAL, "вторая");
        assert!(dialog(h).checks[1].2);
        h.click_label(&MODAL, "первая");
        // Мимо кнопок и мимо окошка - ничего, и под ним ничего не нажато.
        h.click_at(h.label(&MODAL, "пояснение"), Button::Left);
        h.click_at(at(WIDTH - 5.0, HEIGHT - 5.0), Button::Left);
        assert!(h.popup(AreaId::Modal));
        h.click_label(&MODAL, "Нет");
        assert_eq!(last(h), option_answer(0, &[false, true]));
    });
}

#[test]
fn button_under_the_pointer_is_hovered() {
    in_both_orders(ONE, |h| {
        ask(h, PopupRequest::Question(question()));
        let quiet = h.pixels();
        h.exec.move_pointer(h.label(&MODAL, "Отмена"));
        h.settle();
        assert!(h.pixels() != quiet);
        h.exec.move_pointer(h.label(&MODAL, "пояснение"));
        h.settle();
        assert!(h.pixels() == quiet);
    });
}

#[test]
fn head_drag_moves_the_window_within_the_edges_until_it_closes() {
    in_both_orders(ONE, |h| {
        let place = |h: &Harness| crate::exec::place_of(&h.exec, &MODAL).unwrap();
        ask(h, PopupRequest::Question(question()));
        let middle = place(h);
        let head = at(middle.x + 150.0, middle.y + 8.0);
        let moved = |by: f64| at(head.x + by, head.y + by);
        // Щелчок по строке перед нажатием на шапку - не первый из двух.
        h.click_label(&MODAL, "вторая");
        h.exec.press(head, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        h.exec.move_pointer(moved(20.0));
        assert_eq!(place(h).x, middle.x + 20.0);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        h.exec.move_pointer(moved(30.0));
        assert_eq!((place(h).x, place(h).y), (middle.x + 30.0, middle.y + 30.0));
        // За краем упирается и возвращается сразу, а не на тот же путь.
        h.exec.move_pointer(moved(5000.0));
        assert_eq!(place(h).x, WIDTH - middle.width);
        h.exec.move_pointer(moved(4990.0));
        assert_eq!(place(h).x, WIDTH - middle.width - 10.0);
        h.exec.release(moved(4990.0), Button::Left);
        let left = place(h);
        h.exec.move_pointer(moved(0.0));
        assert_eq!(place(h), left, "отпущено");
        assert_ne!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        // Двойное нажатие возвращает посреди окна.
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        let head = at(left.x + 150.0, left.y + 8.0);
        h.exec.press(head, Button::Left);
        h.exec.release(head, Button::Left);
        h.exec.press(head, Button::Left);
        assert_eq!(place(h), middle);
        h.exec.release(head, Button::Left);
        // Закрыто посреди перетаскивания: следующее - на своём месте и за указателем не тянется.
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        let head = at(middle.x + 150.0, middle.y + 8.0);
        h.exec.press(head, Button::Left);
        h.exec.move_pointer(at(head.x + 40.0, head.y));
        h.key("Esc");
        ask(h, PopupRequest::Question(question()));
        h.exec.move_pointer(at(head.x + 80.0, head.y));
        assert_eq!(place(h), middle);
    });
}

/// Вторая просьба того же спрашивающего заменяет первую, чужая ждёт.
#[test]
fn window_of_another_asker_waits_and_of_the_same_replaces() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        h.key("x");
        ask(h, PopupRequest::Question(question()));
        h.key("Right");
        h.quit();
        assert_eq!(dialog(h).title, "Вопрос", "чужое ждёт");
        assert_eq!(dialog(h).focus, Focus::Button(0), "выбранное цело");
        let title = "Другой".to_owned();
        ask(
            h,
            PopupRequest::Question(PopupQuestion {
                title,
                ..question()
            }),
        );
        assert_eq!(dialog(h).title, "Другой", "заменило, а не встало в очередь");
        h.key("Esc");
        assert_eq!(dialog(h).title, t(UiText::SaveBeforeQuit));
        // Ждущее того же спрашивающего тоже заменяется.
        ask(h, PopupRequest::Question(question()));
        let title = "Третий".to_owned();
        ask(
            h,
            PopupRequest::Question(PopupQuestion {
                title,
                ..question()
            }),
        );
        h.key("Esc");
        assert_eq!(dialog(h).title, "Третий");
        h.key("Esc");
        assert!(!h.popup(AreaId::Modal));
        assert_eq!(count(h), 2);
    });
}

#[test]
fn unsaved_window_names_files_and_saves_the_checked_ones() {
    let files = &[("a.rs", "a\n"), ("src/b.rs", "b\n")];
    in_both_orders(files, |h| {
        for name in ["a.rs", "src/b.rs"] {
            h.open(name, false);
            h.key("x");
        }
        h.quit();
        let rows = dialog(h).checks.clone();
        let row = |name: &str, dir: &str| (name.to_owned(), dir.to_owned(), true);
        assert_eq!(rows, [row("a.rs", ""), row("b.rs", "src")]);
        let save = |h: &Harness| dialog(h).buttons[2].0.clone();
        let both = save(h);
        h.click_label(&MODAL, "b.rs");
        assert_ne!(save(h), both, "надпись - по отмеченным");
        h.key("Enter");
        h.work();
        assert_eq!(h.on_disk("a.rs"), "xa\n");
        assert_eq!(h.on_disk("src/b.rs"), "b\n");
        assert!(h.exec.should_close());
    });
}

#[test]
fn typing_narrows_the_menu_and_esc_closes_it() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        ask_menu(h, projects());
        h.key("e");
        h.key("t");
        assert_eq!(menu(h).texts(), ["beta"]);
        assert_eq!(menu(h).visible_items[0].marks.0, [1, 2]);
        h.key("Backspace");
        assert_eq!(menu(h).texts().len(), 2);
        // Ничего не нашлось: меню ждёт правки набранного.
        for key in ["z", "Enter", "Down", "F5", "Delete"] {
            h.key(key);
            assert!(menu(h).texts().is_empty(), "{key}");
        }
        h.key("Backspace");
        h.key("Backspace");
        assert_eq!(menu(h).texts().len(), 3);
        h.key("Down");
        h.key("Enter");
        assert_eq!(last(h), item_answer(1, false));
        // Выбранное - по номеру среди всех, а не видимых.
        ask_menu(h, projects());
        h.key("e");
        h.key("t");
        h.key("Shift+Enter");
        assert_eq!(last(h), item_answer(1, true), "в соседнюю панель");
        ask_menu(h, projects());
        h.key("e");
        h.key("t");
        h.click_label(&MENU, "beta");
        assert_eq!(last(h), item_answer(1, false), "щелчком - то же");
        ask_menu(h, projects());
        h.key("a");
        h.key("Esc");
        assert_eq!(last(h), Some(Reply::Withdrawn));
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(h.text("a.rs"), ONE[0].1);
    });
}

#[test]
fn menu_opens_at_the_checked_row_and_steps_stop_at_the_edges() {
    in_both_orders(ONE, |h| {
        let mut items: Vec<Item> = (0..40).map(|at| item(&format!("строка {at}"))).collect();
        items[20].icon = Some(ItemIcon::Check);
        let page = POPUP_ROWS as f64;
        ask_menu(h, items);
        assert_eq!((menu(h).selected, menu(h).top), (20, 21.0 - page), "видна");
        h.key("End");
        h.key("Down");
        assert_eq!((menu(h).selected, menu(h).top), (39, 40.0 - page));
        h.key("Home");
        h.key("Up");
        h.key("PageDown");
        assert_eq!((menu(h).selected, menu(h).top), (POPUP_ROWS, 1.0));
        // Колесо листает, выбора не двигая, и нажимается то, что нарисовано.
        let over = h.label(&MENU, "строка 5");
        h.wheel(over, 2.0);
        h.wait(40);
        let way = over.y - h.label(&MENU, "строка 9").y + 4.0 * 24.0;
        assert!(way > 10.0 && way < 6.0 * 24.0 - 10.0, "едет: {way}");
        assert!(h.exec.is_animating());
        h.wait(2000);
        assert!(!h.exec.is_animating());
        assert_eq!((menu(h).selected, menu(h).top), (POPUP_ROWS, 7.0));
        h.click_label(&MENU, "строка 8");
        assert_eq!(last(h), item_answer(8, false));
    });
}

#[test]
fn any_other_key_closes_the_menu_but_not_a_lone_modifier() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        for key in ["F5", "Ctrl+Z", "Left", "Tab", "Backspace"] {
            ask_menu(h, projects());
            h.key(key);
            assert!(!h.popup(AreaId::Menu), "{key}");
        }
        ask_menu(h, projects());
        h.exec.key(&press::shift());
        h.hold("Shift");
        assert!(h.popup(AreaId::Menu));
        h.click_label(&MENU, "alpha");
        assert_eq!(last(h), item_answer(0, true), "щелчок с Shift");
        h.hold("");
    });
}

/// Меню, строки которого не убирают, Delete закрывает.
#[test]
fn delete_closes_a_menu_without_forget() {
    in_both_orders(ONE, |h| {
        ask_menu(h, vec![item("Закрыть"), item("Закрыть все")]);
        h.key("Delete");
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(last(h), Some(Reply::Withdrawn));
    });
}

#[test]
fn forgotten_row_leaves_the_menu_open_for_the_rest() {
    in_both_orders(ONE, |h| {
        ask_menu(h, projects());
        h.key("Down");
        h.key("Delete");
        let forget = |item| Some(Reply::Answered(PopupAnswer::RemoveItem(item)));
        assert_eq!((last(h), menu(h).texts().len()), (forget(1), 3));
        let mut rest = projects();
        rest.remove(1);
        h.exec.send(ObserverProbeMsg::ReplaceMenuItems(rest));
        assert_eq!(menu(h).texts(), ["alpha", "Открыть папку"]);
        assert_eq!(menu(h).selected, 1);
        // Строку без крестика не убрать, и меню открыто.
        h.key("Delete");
        assert_eq!((count(h), h.popup(AreaId::Menu)), (1, true));
        // Крестик - у строки под указателем.
        let row = h.label(&MENU, "alpha");
        let place = crate::exec::place_of(&h.exec, &MENU).unwrap();
        let cross = at(place.x + place.width - 20.0, row.y);
        h.exec.move_pointer(cross);
        h.settle();
        let tip = h.see::<Tooltip>(&()).cloned().flatten().map(|tip| tip.text);
        let (name, act) = (t(UiText::ForgetRecent), Some(KeyAction::RecentForget));
        assert_eq!(tip, Some(TooltipText::Button { name, action: act }));
        h.click_at(cross, Button::Left);
        assert_eq!((last(h), h.popup(AreaId::Menu)), (forget(0), true));
        // Чужие строки - не его.
        h.key("Esc");
        h.exec.send(ObserverProbeMsg::ReplaceMenuItems(projects()));
        assert!(!h.popup(AreaId::Menu));
        acts(h, &[KeyAction::EditUndo], HitSpot::Text);
        h.exec.send(ObserverProbeMsg::ReplaceMenuItems(projects()));
        assert_eq!(menu(h).texts().len(), 1);
    });
}

#[test]
fn places_are_filtered_by_kind_with_digits_and_buttons() {
    let place = |line: usize, kinds| Item {
        detail: format!("a.rs:{line}"),
        usage_kinds: kinds,
        location: Some(("a.rs".into(), line)),
        ..item("место")
    };
    in_both_orders(ONE, |h| {
        let (this, read) = (1, 1 << 5);
        let places = LocationsHeader {
            title: UiText::Usages,
            name: "имя".into(),
            hidden: Some(0),
        };
        let items = vec![place(1, this | read), place(2, read), place(3, 0)];
        ask(
            h,
            PopupRequest::Menu(MenuRequest {
                locations_header: Some(places),
                ..listing(items.clone())
            }),
        );
        let counter = |h: &Harness| menu(h).places.as_ref().unwrap().counter.clone();
        assert_eq!(counter(h), "3");
        h.key("Down");
        h.key("Down");
        h.key("1");
        let filter = |bit| Some(Reply::Answered(PopupAnswer::Filter(bit)));
        assert_eq!((last(h), menu(h).texts().len()), (filter(0), 2));
        assert_ne!(counter(h), "2");
        h.key("6");
        assert_eq!(menu(h).texts().len(), 1);
        h.key("6");
        // Выбор после замены строк - на том же месте файла.
        h.key("Down");
        let mut other = items;
        other.insert(0, place(9, 0));
        h.exec.send(ObserverProbeMsg::ReplaceMenuItems(other));
        let row = menu(h).visible_items[menu(h).selected].item;
        assert_eq!(menu(h).items[row].location.as_ref().unwrap().1, 3);
        // Восьмого вида нет: цифра набирается.
        h.key("8");
        assert_eq!(menu(h).typed, "8");
    });
}

#[test]
fn menu_gives_way_to_a_window_and_to_another_menu() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        ask_menu(h, projects());
        h.key("x");
        acts(h, &[KeyAction::EditUndo], HitSpot::Text);
        assert_eq!((last(h), count(h)), (Some(Reply::Withdrawn), 1));
        ask_menu(h, projects());
        h.exec.send(ObserverProbeMsg::CancelQuestion);
        assert!(!h.popup(AreaId::Menu), "снял спросивший");
        assert_eq!(count(h), 1);
        acts(h, &[KeyAction::EditUndo], HitSpot::Text);
        ask(h, PopupRequest::Question(question()));
        assert!(!h.popup(AreaId::Menu));
        h.key("Esc");
        assert!(!h.popup(AreaId::Modal));
    });
}

/// Клавиши и нажатия открытого меню и окошка сообщения строки статуса не снимают, текста - снимают.
#[test]
fn message_outlives_what_goes_to_a_menu_or_a_window() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        let said = |h: &Harness| h.notice().is_some();
        // Окно сообщает о движении раньше нажатия.
        let click = |h: &mut Harness, at: Point| {
            h.exec.move_pointer(at);
            h.click_at(at, Button::Left);
        };
        ask_menu(h, projects());
        h.exec.send(StatusMsg::Show("сказано".into()));
        h.key("Down");
        h.key("b");
        assert!(said(h));
        let at = h.label(&MENU, "beta");
        click(h, at);
        assert!(!h.popup(AreaId::Menu) && said(h));
        ask(h, PopupRequest::Question(question()));
        h.key("Tab");
        let at = h.label(&MODAL, "Отмена");
        click(h, at);
        assert!(!h.popup(AreaId::Modal) && said(h));
        h.key("Down");
        assert!(!said(h));
        ask_menu(h, projects());
        h.exec.send(StatusMsg::Show("сказано".into()));
        let at = h.at(&h.text_area("a.rs"), 2, 0);
        click(h, at);
        assert!(!h.popup(AreaId::Menu) && !said(h), "мимо меню - текст");
    });
}

/// Меню, открытое клавишами, - не меню кнопки: нажатие кнопки открывает своё.
#[test]
fn menu_opened_by_keys_is_not_the_buttons() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        let area = text_area(h.path("a.rs"));
        let over = at(WIDTH - 100.0, HEIGHT - 60.0);
        acts(h, &[KeyAction::EditUndo], HitSpot::Keyboard);
        h.click_at(over, Button::Right);
        assert!(h.popup(AreaId::Menu));
        assert_ne!(menu(h).texts().len(), 1, "меню правой кнопки");
        h.click_at(over, Button::Right);
        assert!(!h.popup(AreaId::Menu), "своё - закрывает");
        assert_eq!(h.focus(), area);
    });
}

#[test]
fn menu_at_the_edge_stands_above_and_stays_in_the_window() {
    in_both_orders(ONE, |h| {
        let place = |h: &Harness| crate::exec::place_of(&h.exec, &MENU).unwrap();
        let mut listing = listing(projects());
        listing.anchor = Anchor::Point(at(WIDTH - 5.0, HEIGHT - 5.0));
        ask(h, PopupRequest::Menu(listing));
        let Rect {
            x,
            y,
            width,
            height,
        } = place(h);
        assert_eq!(x + width, WIDTH);
        assert_eq!(y + height, HEIGHT - 5.0 - 20.0, "над строкой с точкой");
        h.click_at(at(5.0, HEIGHT - 5.0), Button::Left);
        assert!(!h.popup(AreaId::Menu), "мимо - закрыто");
    });
}

/// Вопрос о файле: без крестика, Esc молчит, Right - к соседней кнопке, вопросам `Popup` не помеха.
#[test]
fn question_about_a_file_stands_aside_from_the_queue() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "чужое\n");
        let area = h.question("a.rs");
        let view = h.see::<Dialog>(&area.area).unwrap().clone();
        assert_eq!((view.width, view.warning, view.close), (540.0, true, false));
        assert_eq!((view.name.as_str(), view.focus), ("a.rs", Focus::Button(1)));
        assert!(!view.text.is_empty());
        h.key("Esc");
        assert!(h.visible(&area));
        ask(h, PopupRequest::Question(question()));
        assert!(h.popup(AreaId::Modal), "не ждёт ответа о файле");
        h.key("Esc");
        h.key("Right");
        h.key("Enter");
        h.work();
        assert_eq!(h.on_disk("a.rs"), "xодин\nдва\nтри\n");
        assert!(!h.visible(&area));
    });
}

/// Затемнение окошка накрывает и заголовок окна.
#[test]
fn window_shades_the_head() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        let head = |h: &Harness| h.pixels()[10 * WIDTH as usize + WIDTH as usize / 2];
        let before = head(h);
        ask(h, PopupRequest::Question(question()));
        assert_ne!(head(h), before);
    });
}

/// Нажатие в вопросе о файле возвращает выбор основной кнопке: вопрос висит, пока файл читается, и
/// Enter не пишет поверх.
#[test]
fn press_in_a_question_about_a_file_returns_the_choice() {
    in_both_orders(ONE, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "чужое\n");
        let area = h.question("a.rs");
        let focus = |h: &Harness| h.see::<Dialog>(&area.area).unwrap().focus;
        h.key("Right");
        assert_eq!(focus(h), Focus::Button(0));
        h.click_label(&area, t(UiText::TakeFromDisk));
        assert!(h.visible(&area), "файл ещё читается");
        assert_eq!(focus(h), Focus::Button(1));
        h.key("Enter");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.text("a.rs")),
            ("чужое\n".into(), "чужое\n".into())
        );
    });
}

/// Меню у курсора стоит в своём тексте: у правого края левой панели в правую не заходит.
#[test]
fn menu_at_the_caret_stays_in_its_text() {
    let long = format!("{}\n", "x".repeat(300));
    in_both_orders(&[("a.rs", long.as_str()), ("b.rs", "b\n")], |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("End");
        h.menu_at_caret("a.rs");
        assert!(h.popup(AreaId::Menu));
        let menu = crate::exec::place_of(&h.exec, &MENU).unwrap();
        let text = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        assert!(
            menu.x + menu.width <= text.x + text.width,
            "{menu:?} {text:?}"
        );
    });
}

/// Нажатие мимо вопроса о файле до текста и вкладок под ним не доходит.
#[test]
fn press_past_a_question_does_not_reach_the_text() {
    in_both_orders(&[ONE[0], ("b.rs", "b\n")], |h| {
        h.open("b.rs", false);
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "чужое\n");
        let area = h.question("a.rs");
        assert!(h.visible(&area));
        let caret = |h: &Harness| {
            h.see::<crate::texts::view::Caret>(&h.path("a.rs"))
                .unwrap()
                .position
        };
        let before = caret(h);
        let at = h.at(&h.text_area("a.rs"), 2, 2);
        h.click_at(at, Button::Left);
        assert_eq!(caret(h), before);
        assert!(h.visible(&area));
        let tab = h.tab("b.rs");
        h.click_at(tab, Button::Left);
        assert!(
            h.visible(&area),
            "вкладка под вопросом не нажимается: {}",
            h.tabs()
        );
    });
}

/// Граница окна - поверх меню у края: указатель у края окна - на границе.
#[test]
fn window_edge_lies_over_a_menu_at_the_edge() {
    use crate::exec::input::ResizeDirection;
    in_both_orders(ONE, |h| {
        let mut listing = listing(projects());
        listing.anchor = Anchor::Point(at(WIDTH - 5.0, HEIGHT - 5.0));
        ask(h, PopupRequest::Menu(listing));
        let place = crate::exec::place_of(&h.exec, &MENU).unwrap();
        let edge = at(WIDTH - 1.0, place.y + place.height / 2.0);
        h.exec.move_pointer(edge);
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::from(ResizeDirection::East)
        );
    });
}
