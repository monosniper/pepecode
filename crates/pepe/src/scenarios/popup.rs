//! Окошки вопросов и меню: клавиши, указатель, очередь вопросов, ответы и то, где они нарисованы.

use pepe_lib::keymap::key_press::press;
use pepe_ui::{
    draw::parts::{ButtonKind, Focus, POPUP_ROWS},
    keys::KeyAction,
    text::{UiText, t},
};

use super::{
    appearance::{self, Mark},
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
    texts::view::Viewport,
};

const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};
const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};
const FILES: &[(&str, &str)] = &[("a.rs", "один\nдва\nтри\n")];

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn ask(h: &mut Harness, request: PopupRequest) {
    h.exec.send(ObserverProbeMsg::AskPopup(Box::new(request)));
}

fn open_menu(h: &Harness) -> &OpenMenuView {
    h.see::<OpenMenu>(&()).expect("меню нет")
}

fn dialog(h: &Harness) -> &DialogView {
    h.see::<Dialog>(&AreaId::Modal).expect("окошка нет")
}

/// Последний ответ, который получил тестовый компонент.
fn last_answer(h: &Harness) -> Option<Reply<PopupAnswer>> {
    let log = h.see::<ObserverLog>(&())?;

    log.popup_answers.last().cloned()
}

fn answer_count(h: &Harness) -> usize {
    h.see::<ObserverLog>(&())
        .map_or(0, |log| log.popup_answers.len())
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

/// Вопрос с двумя отметками и тремя кнопками.
fn sample_question() -> PopupQuestion {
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

fn menu_item(text: &str) -> Item {
    Item {
        text: text.into(),
        ..Item::default()
    }
}

fn menu_request(items: Vec<Item>) -> MenuRequest {
    MenuRequest {
        cause: None,
        anchor: Anchor::Point(point(100.0, 60.0)),
        items,
        two_line_rows: false,
        locations_header: None,
    }
}

/// Два недавних проекта и выбор директории.
fn project_items() -> Vec<Item> {
    let project = |name: &str| Item {
        detail: "~/code".into(),
        icon: Some(ItemIcon::Folder),
        removable: true,
        ..menu_item(name)
    };

    vec![
        project("alpha"),
        project("beta"),
        menu_item("Открыть директорию"),
    ]
}

fn ask_menu(h: &mut Harness, items: Vec<Item>) {
    ask(h, PopupRequest::Menu(menu_request(items)));
}

/// Открывает у текста меню действий; `spot` говорит, чем оно открыто - клавишей или кнопкой.
fn open_action_menu(h: &mut Harness, actions: &[KeyAction], spot: HitSpot) {
    let area = text_area(h.path("a.rs"));
    h.exec.send(PopupMsg::Menu {
        cause: OpenCause {
            action: Action::Menu,
            spot,
        },
        area,
        anchor: Anchor::Point(point(100.0, 60.0)),
        actions: actions.to_vec(),
        enabled: Vec::new(),
        labels: Vec::new(),
    });
}

#[test]
fn keys_walk_the_rows_and_the_buttons_of_a_window() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        ask(h, PopupRequest::Question(sample_question()));
        assert_eq!(dialog(h).focus, Focus::Button(2), "основная");
        assert_eq!(dialog(h).note, "");
        h.key("Enter");
        assert_eq!(last_answer(h), option_answer(2, &[true, false]));
        assert!(!h.popup(AreaId::Modal));

        ask(h, PopupRequest::Question(sample_question()));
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
        assert_eq!(
            last_answer(h),
            option_answer(1, &[true, true]),
            "Esc - отказ"
        );
        // Окошко не пропускает набор в текст.
        ask(h, PopupRequest::Question(sample_question()));
        h.key("x");
        assert_eq!(h.text("a.rs"), FILES[0].1);
    });
}

#[test]
fn window_without_a_refusal_is_dropped_only_by_its_cross() {
    in_both_orders(FILES, |h| {
        let cancel = None;
        ask(
            h,
            PopupRequest::Question(PopupQuestion {
                cancel,
                ..sample_question()
            }),
        );
        h.key("Esc");
        assert!(h.popup(AreaId::Modal));
        let place = crate::exec::place_of(&h.exec, &MODAL).unwrap();
        let close_button = point(place.x + place.width - 32.0, place.y + 32.0);
        h.click_at(close_button, Button::Left);
        assert!(!h.popup(AreaId::Modal));
        assert_eq!(last_answer(h), Some(Reply::Withdrawn));
        // Если у вопроса есть кнопка отказа, крестик отвечает ею.
        ask(h, PopupRequest::Question(sample_question()));
        h.click_at(close_button, Button::Left);
        assert_eq!(last_answer(h), option_answer(1, &[true, false]));
    });
}

#[test]
fn window_is_pressed_where_it_is_drawn() {
    in_both_orders(FILES, |h| {
        ask(h, PopupRequest::Question(sample_question()));
        h.exec.move_pointer(h.label(&MODAL, "вторая"));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_label(&MODAL, "вторая");
        assert!(dialog(h).checks[1].2);
        h.click_label(&MODAL, "первая");
        // Нажатия вне кнопок и вне окошка ничего не делают и до текста под ним не доходят.
        h.click_at(h.label(&MODAL, "пояснение"), Button::Left);
        h.click_at(point(WIDTH - 5.0, HEIGHT - 5.0), Button::Left);
        assert!(h.popup(AreaId::Modal));
        h.click_label(&MODAL, "Нет");
        assert_eq!(last_answer(h), option_answer(0, &[false, true]));
    });
}

#[test]
fn button_under_the_pointer_is_hovered() {
    in_both_orders(FILES, |h| {
        ask(h, PopupRequest::Question(sample_question()));
        let initial_pixels = h.pixels();
        h.exec.move_pointer(h.label(&MODAL, "Отмена"));
        h.settle();
        assert!(h.pixels() != initial_pixels);
        h.exec.move_pointer(h.label(&MODAL, "пояснение"));
        h.settle();
        assert!(h.pixels() == initial_pixels);
    });
}

#[test]
fn head_drag_moves_the_window_within_the_edges_until_it_closes() {
    in_both_orders(FILES, |h| {
        let place = |h: &Harness| crate::exec::place_of(&h.exec, &MODAL).unwrap();
        ask(h, PopupRequest::Question(sample_question()));
        let centered_place = place(h);
        let head_point = point(centered_place.x + 150.0, centered_place.y + 8.0);
        let shifted_point = |distance: f64| point(head_point.x + distance, head_point.y + distance);
        // Щелчок по строке и нажатие на шапку не складываются в двойной щелчок.
        h.click_label(&MODAL, "вторая");
        h.exec.press(head_point, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        h.exec.move_pointer(shifted_point(20.0));
        assert_eq!(place(h).x, centered_place.x + 20.0);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        h.exec.move_pointer(shifted_point(30.0));
        assert_eq!(
            (place(h).x, place(h).y),
            (centered_place.x + 30.0, centered_place.y + 30.0)
        );
        // У края окна окошко останавливается и начинает возвращаться сразу, как только указатель
        // пошёл назад.
        h.exec.move_pointer(shifted_point(5000.0));
        assert_eq!(place(h).x, WIDTH - centered_place.width);
        h.exec.move_pointer(shifted_point(4990.0));
        assert_eq!(place(h).x, WIDTH - centered_place.width - 10.0);
        h.exec.release(shifted_point(4990.0), Button::Left);
        let released_place = place(h);
        h.exec.move_pointer(shifted_point(0.0));
        assert_eq!(place(h), released_place, "отпущено");
        h.exec
            .move_pointer(point(released_place.x + 100.0, released_place.y + 20.0));
        assert_eq!(place(h), released_place, "отпущено и указатель над окошком");
        assert_ne!(h.exec.cursor_icon(), CursorIcon::Grabbing);
        // Двойное нажатие на шапку возвращает окошко на середину окна.
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        let head_point = point(released_place.x + 150.0, released_place.y + 8.0);
        h.exec.press(head_point, Button::Left);
        h.exec.release(head_point, Button::Left);
        h.exec.press(head_point, Button::Left);
        assert_eq!(place(h), centered_place);
        h.exec.release(head_point, Button::Left);
        // Окошко закрыли посреди перетаскивания: следующее открывается на середине и за указателем
        // не движется.
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        let head_point = point(centered_place.x + 150.0, centered_place.y + 8.0);
        h.exec.press(head_point, Button::Left);
        h.exec
            .move_pointer(point(head_point.x + 40.0, head_point.y));
        h.key("Esc");
        ask(h, PopupRequest::Question(sample_question()));
        h.exec
            .move_pointer(point(head_point.x + 80.0, head_point.y));
        assert_eq!(place(h), centered_place);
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
        let save_label = |h: &Harness| dialog(h).buttons[2].0.clone();
        let save_both_label = save_label(h);
        h.click_label(&MODAL, "b.rs");
        assert_ne!(save_label(h), save_both_label, "надпись - по отмеченным");
        h.key("Enter");
        h.work();
        assert_eq!(h.on_disk("a.rs"), "xa\n");
        assert_eq!(h.on_disk("src/b.rs"), "b\n");
        assert!(h.exec.should_close());
    });
}

/// В низком окне меню не выходит за край, а страница не уводит выбор за видимое.
#[test]
fn page_of_a_menu_is_what_fits_the_window() {
    in_both_orders(FILES, |h| {
        let height = 200.0;
        h.resize(WIDTH, height);
        let items = (0..40).map(|row| menu_item(&format!("пункт {row:02}")));
        ask_menu(h, items.collect());
        let place = crate::exec::place_of(&h.exec, &MENU).unwrap();
        assert!(
            place.y >= 0.0 && place.y + place.height <= height,
            "{place:?}"
        );
        for key in ["PageDown", "PageDown", "PageUp", "End", "Home"] {
            h.key(key);
            h.settle();
            let selected_item = format!("пункт {:02}", open_menu(h).selected);
            let rows = h.rows(&MENU);
            assert!(
                rows.iter().any(|(_, text)| *text == selected_item),
                "{key}: {selected_item}"
            );
        }
    });
}

/// Окошко не помещается в окно: тело прокручивается целиком - за выбором и колесом, - а шапка и кнопки
/// остаются на месте.
#[test]
fn body_of_a_tall_dialog_scrolls_and_keeps_the_buttons_in_sight() {
    in_both_orders(FILES, |h| {
        let count = 36;
        let checks = (0..count).map(|row| (format!("строка {row:02}"), false));
        ask(
            h,
            PopupRequest::Question(PopupQuestion {
                checks: checks.collect(),
                ..sample_question()
            }),
        );
        let place = crate::exec::place_of(&h.exec, &MODAL).unwrap();
        assert!(
            place.y > 0.0 && place.y + place.height < HEIGHT,
            "{place:?}"
        );
        let shows = |h: &Harness, label: &str| h.rows(&MODAL).iter().any(|(_, text)| text == label);
        let text = sample_question().text;
        assert!(shows(h, "строка 00") && !shows(h, "строка 35"));
        h.key("Tab");
        h.key("End");
        assert_eq!(dialog(h).focus, Focus::Row(count - 1));
        assert!(
            shows(h, "строка 35") && !shows(h, "строка 00"),
            "тело идёт за выбором"
        );
        assert!(!shows(h, &text), "пояснение уехало вместе со списком");
        assert!(shows(h, "Нет") && shows(h, &sample_question().title));
        h.key("Space");
        assert!(dialog(h).checks[count - 1].2);
        h.key("Home");
        assert!(shows(h, "строка 00") && !shows(h, "строка 35"));
        let top_before = dialog(h).scroll_top;
        h.wheel(h.label(&MODAL, "строка 03"), 1.0);
        let step = dialog(h).scroll_top - top_before;
        assert!(step > 0.0);
        h.wheel(h.label(&MODAL, "строка 05"), 100.0);
        let end = dialog(h).scroll_top;
        h.wheel(h.label(&MODAL, "строка 35"), 100.0);
        assert_eq!(dialog(h).scroll_top, end, "дальше прокручивать нечего");
        h.click_label(&MODAL, "строка 34");
        assert!(dialog(h).checks[34].2, "щелчок - по видимой строке");
        h.click_label(&MODAL, "Нет");
        assert!(!h.popup(AreaId::Modal));
    });
}

#[test]
fn typing_narrows_the_menu_and_esc_closes_it() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        ask_menu(h, project_items());
        h.key("e");
        h.key("t");
        assert_eq!(open_menu(h).texts(), ["beta"]);
        assert_eq!(open_menu(h).visible_items[0].marks.0, [1, 2]);
        h.key("Backspace");
        assert_eq!(open_menu(h).texts().len(), 2);
        // Ничего не нашлось: меню остаётся открытым и ждёт, пока набранное исправят.
        for key in ["z", "Enter", "Down", "F5", "Delete"] {
            h.key(key);
            assert!(open_menu(h).texts().is_empty(), "{key}");
        }
        h.key("Backspace");
        h.key("Backspace");
        assert_eq!(open_menu(h).texts().len(), 3);
        h.key("Down");
        h.key("Enter");
        assert_eq!(last_answer(h), item_answer(1, false));
        // В ответе - номер среди всех строк, а не среди видимых.
        ask_menu(h, project_items());
        h.key("e");
        h.key("t");
        h.key("Shift+Enter");
        assert_eq!(last_answer(h), item_answer(1, true), "в соседнюю панель");
        ask_menu(h, project_items());
        h.key("e");
        h.key("t");
        h.click_label(&MENU, "beta");
        assert_eq!(last_answer(h), item_answer(1, false), "щелчком - то же");
        ask_menu(h, project_items());
        h.key("a");
        h.key("Esc");
        assert_eq!(last_answer(h), Some(Reply::Withdrawn));
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(h.text("a.rs"), FILES[0].1);
    });
}

#[test]
fn menu_opens_at_the_checked_row_and_steps_stop_at_the_edges() {
    in_both_orders(FILES, |h| {
        let mut items: Vec<Item> = (0..40)
            .map(|index| menu_item(&format!("строка {index}")))
            .collect();
        items[20].icon = Some(ItemIcon::Check);
        let page_rows = POPUP_ROWS as f64;
        ask_menu(h, items);
        assert_eq!(
            (open_menu(h).selected, open_menu(h).top),
            (20, 21.0 - page_rows),
            "видна"
        );
        h.key("End");
        h.key("Down");
        assert_eq!(
            (open_menu(h).selected, open_menu(h).top),
            (39, 40.0 - page_rows)
        );
        h.key("Home");
        h.key("Up");
        h.key("PageDown");
        assert_eq!((open_menu(h).selected, open_menu(h).top), (POPUP_ROWS, 1.0));
        // Колесо прокручивает меню, не меняя выбранной строки, а нажатие выбирает ту строку,
        // которая нарисована под указателем.
        let point = h.label(&MENU, "строка 5");
        h.wheel(point, 2.0);
        h.wait(40);
        let distance = point.y - h.label(&MENU, "строка 9").y + 4.0 * 24.0;
        assert!(
            distance > 10.0 && distance < 6.0 * 24.0 - 10.0,
            "едет: {distance}"
        );
        assert!(h.exec.is_animating());
        h.wait(2000);
        assert!(!h.exec.is_animating());
        assert_eq!((open_menu(h).selected, open_menu(h).top), (POPUP_ROWS, 7.0));
        h.click_label(&MENU, "строка 8");
        assert_eq!(last_answer(h), item_answer(8, false));
    });
}

#[test]
fn any_other_key_closes_the_menu_but_not_a_lone_modifier() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        for key in ["F5", "Ctrl+Z", "Left", "Tab", "Backspace"] {
            ask_menu(h, project_items());
            h.key(key);
            assert!(!h.popup(AreaId::Menu), "{key}");
        }
        ask_menu(h, project_items());
        h.exec.key(&press::shift());
        h.hold("Shift");
        assert!(h.popup(AreaId::Menu));
        h.click_label(&MENU, "alpha");
        assert_eq!(last_answer(h), item_answer(0, true), "щелчок с Shift");
        h.hold("");
    });
}

/// Delete закрывает меню, из которого нельзя убирать строки.
#[test]
fn delete_closes_a_menu_without_forget() {
    in_both_orders(FILES, |h| {
        ask_menu(h, vec![menu_item("Закрыть"), menu_item("Закрыть все")]);
        h.key("Delete");
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(last_answer(h), Some(Reply::Withdrawn));
    });
}

#[test]
fn forgotten_row_leaves_the_menu_open_for_the_rest() {
    in_both_orders(FILES, |h| {
        ask_menu(h, project_items());
        h.key("Down");
        h.key("Delete");
        let remove_answer = |item| Some(Reply::Answered(PopupAnswer::RemoveItem(item)));
        assert_eq!(
            (last_answer(h), open_menu(h).texts().len()),
            (remove_answer(1), 3)
        );
        let mut remaining_items = project_items();
        remaining_items.remove(1);
        h.exec
            .send(ObserverProbeMsg::ReplaceMenuItems(remaining_items));
        assert_eq!(open_menu(h).texts(), ["alpha", "Открыть директорию"]);
        assert_eq!(open_menu(h).selected, 1);
        // Строку без крестика убрать нельзя, и меню остаётся открытым.
        h.key("Delete");
        assert_eq!((answer_count(h), h.popup(AreaId::Menu)), (1, true));
        // Крестик виден у строки под указателем.
        let row_point = h.label(&MENU, "alpha");
        let place = crate::exec::place_of(&h.exec, &MENU).unwrap();
        let close_button = point(place.x + place.width - 20.0, row_point.y);
        h.exec.move_pointer(close_button);
        h.settle();
        let tooltip = h
            .see::<Tooltip>(&())
            .cloned()
            .flatten()
            .map(|tooltip| tooltip.text);
        let (name, action) = (t(UiText::ForgetRecent), Some(KeyAction::RecentForget));
        assert_eq!(tooltip, Some(TooltipText::Button { name, action }));
        h.click_at(close_button, Button::Left);
        assert_eq!(
            (last_answer(h), h.popup(AreaId::Menu)),
            (remove_answer(0), true)
        );
        // Меню, которое открыл другой компонент, новых строк не получает.
        h.key("Esc");
        h.exec
            .send(ObserverProbeMsg::ReplaceMenuItems(project_items()));
        assert!(!h.popup(AreaId::Menu));
        open_action_menu(h, &[KeyAction::EditUndo], HitSpot::Text);
        h.exec
            .send(ObserverProbeMsg::ReplaceMenuItems(project_items()));
        assert_eq!(open_menu(h).texts().len(), 1);
    });
}

#[test]
fn places_are_filtered_by_kind_with_digits_and_buttons() {
    let location_item = |line: usize, usage_kinds| Item {
        detail: format!("a.rs:{line}"),
        usage_kinds,
        location: Some(("a.rs".into(), line)),
        ..menu_item("место")
    };
    in_both_orders(FILES, |h| {
        let (first_kind, sixth_kind) = (1, 1 << 5);
        let header = LocationsHeader {
            title: UiText::Usages,
            name: "имя".into(),
            hidden_kinds: Some(0),
        };
        let items = vec![
            location_item(1, first_kind | sixth_kind),
            location_item(2, sixth_kind),
            location_item(3, 0),
        ];
        ask(
            h,
            PopupRequest::Menu(MenuRequest {
                locations_header: Some(header),
                ..menu_request(items.clone())
            }),
        );
        // Значки кнопок нарисованы в шапке, выше всех прочих; у нажатой значок ярче.
        let pressed_filters = |h: &Harness| {
            let pieces = appearance::drawn_pieces(h, &MENU);
            let icons = pieces
                .iter()
                .filter(|piece| matches!(piece.mark, Mark::Icon(_)));
            let header_top = icons.clone().map(|icon| icon.top).reduce(f64::min);
            let theme = h.exec.views().style().theme;

            icons
                .filter(|icon| Some(icon.top) == header_top)
                .map(|icon| icon.color == theme.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(pressed_filters(h), [false; 7]);
        let counter = |h: &Harness| open_menu(h).places.as_ref().unwrap().counter.clone();
        assert_eq!(counter(h), "3");
        h.key("Down");
        h.key("Down");
        h.key("1");
        let filter_answer = |bit| Some(Reply::Answered(PopupAnswer::Filter(bit)));
        assert_eq!(
            (last_answer(h), open_menu(h).texts().len()),
            (filter_answer(0), 2)
        );
        let filtered_counter = pepe_ui::text::Phrase::OfTotalHidden {
            at: 2,
            total: 3,
            hidden_count: 1,
        };
        assert_eq!(counter(h), filtered_counter.to_string());
        h.key("6");
        assert_eq!(open_menu(h).texts().len(), 1);
        let hidden_kinds = [true, false, false, false, false, true, false];
        assert_eq!(pressed_filters(h), hidden_kinds);
        h.key("6");
        // После замены строк выбрано то же место файла.
        h.key("Down");
        let mut new_items = items;
        new_items.insert(0, location_item(9, 0));
        h.exec.send(ObserverProbeMsg::ReplaceMenuItems(new_items));
        let selected_item = open_menu(h).visible_items[open_menu(h).selected].item;
        assert_eq!(
            open_menu(h).items[selected_item]
                .location
                .as_ref()
                .unwrap()
                .1,
            3
        );
        // Восьмого вида мест нет, поэтому цифра идёт в набранное.
        h.key("8");
        assert_eq!(open_menu(h).typed_text, "8");
    });
}

#[test]
fn menu_gives_way_to_a_window_and_to_another_menu() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        ask_menu(h, project_items());
        h.key("x");
        open_action_menu(h, &[KeyAction::EditUndo], HitSpot::Text);
        assert_eq!(
            (last_answer(h), answer_count(h)),
            (Some(Reply::Withdrawn), 1)
        );
        ask_menu(h, project_items());
        h.exec.send(ObserverProbeMsg::CancelQuestion);
        assert!(!h.popup(AreaId::Menu), "снял спросивший");
        assert_eq!(answer_count(h), 1);
        open_action_menu(h, &[KeyAction::EditUndo], HitSpot::Text);
        ask(h, PopupRequest::Question(sample_question()));
        assert!(!h.popup(AreaId::Menu));
        h.key("Esc");
        assert!(!h.popup(AreaId::Modal));
    });
}

/// Клавиши и нажатия в меню и окошке не убирают сообщение из строки статуса, а клавиши и нажатия в
/// тексте убирают.
#[test]
fn message_outlives_what_goes_to_a_menu_or_a_window() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let is_message_shown = |h: &Harness| h.notice().is_some();
        // Перед нажатием окно сообщает о движении указателя.
        let click = |h: &mut Harness, point: Point| {
            h.exec.move_pointer(point);
            h.click_at(point, Button::Left);
        };
        ask_menu(h, project_items());
        h.exec.send(StatusMsg::Show("сказано".into()));
        h.key("Down");
        h.key("b");
        assert!(is_message_shown(h));
        let point = h.label(&MENU, "beta");
        click(h, point);
        assert!(!h.popup(AreaId::Menu) && is_message_shown(h));
        ask(h, PopupRequest::Question(sample_question()));
        h.key("Tab");
        let point = h.label(&MODAL, "Отмена");
        click(h, point);
        assert!(!h.popup(AreaId::Modal) && is_message_shown(h));
        h.key("Down");
        assert!(!is_message_shown(h));
        ask_menu(h, project_items());
        h.exec.send(StatusMsg::Show("сказано".into()));
        let point = h.at(&h.text_area("a.rs"), 2, 0);
        click(h, point);
        assert!(
            !h.popup(AreaId::Menu) && !is_message_shown(h),
            "мимо меню - текст"
        );
    });
}

/// Меню открыто клавишами: правое нажатие не закрывает его, а открывает своё.
#[test]
fn menu_opened_by_keys_is_not_the_buttons() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let area = text_area(h.path("a.rs"));
        // Меню правой кнопки помещается над точкой целиком.
        h.resize(WIDTH, 700.0);
        let text_point = point(WIDTH - 100.0, 640.0);
        open_action_menu(h, &[KeyAction::EditUndo], HitSpot::Keyboard);
        h.click_at(text_point, Button::Right);
        assert!(h.popup(AreaId::Menu));
        assert_ne!(open_menu(h).texts().len(), 1, "меню правой кнопки");
        h.click_at(text_point, Button::Right);
        assert!(!h.popup(AreaId::Menu), "своё - закрывает");
        assert_eq!(h.focus(), area);
    });
}

#[test]
fn menu_at_the_edge_stands_above_and_stays_in_the_window() {
    in_both_orders(FILES, |h| {
        let place = |h: &Harness| crate::exec::place_of(&h.exec, &MENU).unwrap();
        let mut request = menu_request(project_items());
        request.anchor = Anchor::Point(point(WIDTH - 5.0, HEIGHT - 5.0));
        ask(h, PopupRequest::Menu(request));
        let Rect {
            x,
            y,
            width,
            height,
        } = place(h);
        assert_eq!(x + width, WIDTH);
        assert_eq!(y + height, HEIGHT - 5.0 - 20.0, "над строкой с точкой");
        h.click_at(point(5.0, HEIGHT - 5.0), Button::Left);
        assert!(!h.popup(AreaId::Menu), "мимо - закрыто");
    });
}

/// У вопроса о файле нет крестика, Esc его не закрывает, Right выбирает соседнюю кнопку, а вопросы
/// `Popup` он не задерживает.
#[test]
fn question_about_a_file_stands_aside_from_the_queue() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "чужое\n");
        let area = h.question("a.rs");
        let dialog = h.see::<Dialog>(&area.area).unwrap().clone();
        assert_eq!(
            (dialog.width, dialog.warning, dialog.close),
            (540.0, true, false)
        );
        assert_eq!(
            (dialog.name.as_str(), dialog.focus),
            ("a.rs", Focus::Button(1))
        );
        assert!(!dialog.text.is_empty());
        h.key("Esc");
        assert!(h.is_visible(&area));
        ask(h, PopupRequest::Question(sample_question()));
        assert!(h.popup(AreaId::Modal), "не ждёт ответа о файле");
        h.key("Esc");
        h.key("Right");
        h.key("Enter");
        h.work();
        assert_eq!(h.on_disk("a.rs"), "xодин\nдва\nтри\n");
        assert!(!h.is_visible(&area));
    });
}

/// Затемнение под окошком накрывает и заголовок окна.
#[test]
fn window_shades_the_head() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let title_pixel = |h: &Harness| h.pixels()[10 * WIDTH as usize + WIDTH as usize / 2];
        let initial_pixel = title_pixel(h);
        ask(h, PopupRequest::Question(sample_question()));
        assert_ne!(title_pixel(h), initial_pixel);
    });
}

/// Нажатие кнопки в вопросе о файле возвращает выбор основной кнопке. Вопрос остаётся, пока файл
/// читается, и Enter в это время не записывает текст поверх файла.
#[test]
fn press_in_a_question_about_a_file_returns_the_choice() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "чужое\n");
        let area = h.question("a.rs");
        let focus = |h: &Harness| h.see::<Dialog>(&area.area).unwrap().focus;
        h.key("Right");
        assert_eq!(focus(h), Focus::Button(0));
        h.click_label(&area, t(UiText::TakeFromDisk));
        assert!(h.is_visible(&area), "файл ещё читается");
        assert_eq!(focus(h), Focus::Button(1));
        h.key("Enter");
        h.settle();
        assert_eq!(
            (h.on_disk("a.rs"), h.text("a.rs")),
            ("чужое\n".into(), "чужое\n".into())
        );
    });
}

/// Меню у курсора не выходит за свой текст: у правого края левой панели оно не заходит в правую.
#[test]
fn menu_at_the_caret_stays_in_its_text() {
    let long_line = format!("{}\n", "x".repeat(300));
    in_both_orders(&[("a.rs", long_line.as_str()), ("b.rs", "b\n")], |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("End");
        h.menu_at_caret("a.rs");
        assert!(h.popup(AreaId::Menu));
        let menu_place = crate::exec::place_of(&h.exec, &MENU).unwrap();
        let text_place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        assert!(
            menu_place.x + menu_place.width <= text_place.x + text_place.width,
            "{menu_place:?} {text_place:?}"
        );
    });
}

/// Нажатие вне вопроса о файле не доходит до текста и вкладок под ним.
#[test]
fn press_past_a_question_does_not_reach_the_text() {
    in_both_orders(&[FILES[0], ("b.rs", "b\n")], |h| {
        h.open("b.rs", false);
        h.open("a.rs", false);
        h.key("x");
        h.change_on_disk("a.rs", "чужое\n");
        let area = h.question("a.rs");
        assert!(h.is_visible(&area));
        let caret_position = |h: &Harness| {
            h.see::<crate::texts::view::Caret>(&h.path("a.rs"))
                .unwrap()
                .position
        };
        let initial_position = caret_position(h);
        let text_point = h.at(&h.text_area("a.rs"), 2, 2);
        h.click_at(text_point, Button::Left);
        assert_eq!(caret_position(h), initial_position);
        assert!(h.is_visible(&area));
        let tab = h.tab("b.rs");
        h.click_at(tab, Button::Left);
        assert!(
            h.is_visible(&area),
            "вкладка под вопросом не нажимается: {}",
            h.tabs()
        );
    });
}

/// Граница окна лежит поверх меню, которое открыто у самого края.
#[test]
fn window_edge_lies_over_a_menu_at_the_edge() {
    use crate::exec::input::ResizeDirection;
    in_both_orders(FILES, |h| {
        let mut request = menu_request(project_items());
        request.anchor = Anchor::Point(point(WIDTH - 5.0, HEIGHT - 5.0));
        ask(h, PopupRequest::Menu(request));
        let place = crate::exec::place_of(&h.exec, &MENU).unwrap();
        let edge = point(WIDTH - 1.0, place.y + place.height / 2.0);
        h.exec.move_pointer(edge);
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::from(ResizeDirection::East)
        );
    });
}

/// Набранное сузило длинное меню до нескольких строк: листать в нём нечего, и колесо достаётся
/// тексту под ним.
#[test]
fn wheel_over_a_narrowed_menu_rolls_the_text() {
    let text = "строка\n".repeat(100);
    in_both_orders(&[("a.txt", &text)], |h| {
        h.open("a.txt", false);
        let mut items: Vec<Item> = (0..30)
            .map(|number| menu_item(&format!("p{number}")))
            .collect();
        items.push(menu_item("особый"));
        ask(h, PopupRequest::Menu(menu_request(items)));
        let top = |h: &Harness| h.see::<Viewport>(&h.path("a.txt")).unwrap().top;
        let at = h.label(&MENU, "p1");
        h.wheel(at, 1.0);
        h.wait(1000);
        assert_eq!(top(h), 0.0, "листается меню");
        h.type_in("ос");
        let at = h.label(&MENU, "особый");
        h.wheel(at, 1.0);
        h.wait(1000);
        assert!(top(h) > 0.0, "листается текст");
    });
}

/// Без отмеченных файлов кнопка ничего не сохраняет, и основной она не выглядит.
#[test]
fn button_that_saves_nothing_is_not_primary() {
    in_both_orders(&[("a.txt", "а")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.quit();
        let save_button = |h: &Harness| dialog(h).buttons.last().cloned().unwrap();
        let (saving, kind) = save_button(h);
        assert_eq!(kind, ButtonKind::Primary);
        h.key("Tab");
        h.key("Space");
        assert!(!dialog(h).checks[0].2, "отметка снята");
        let (discarding, kind) = save_button(h);
        assert_ne!(discarding, saving);
        assert_eq!(kind, ButtonKind::Secondary);
    });
}

/// Незавершённый текст метода ввода виден за набранным, а строки отбирает только подтверждённый.
#[test]
fn composed_text_is_shown_in_the_filter() {
    in_both_orders(&[], |h| {
        let items = ["раз", "два", "три"].map(menu_item);
        ask(h, PopupRequest::Menu(menu_request(items.into())));
        let menu = |h: &Harness| {
            let menu = h.see::<OpenMenu>(&()).unwrap();

            (menu.typed_text.clone(), menu.visible_items.len())
        };
        h.type_in("т");
        assert_eq!(menu(h), ("т".into(), 1));
        h.compose("ри", 2);
        assert_eq!(menu(h), ("три".into(), 1));
        h.compose("", 0);
        assert_eq!(menu(h), ("т".into(), 1));
        h.compose("ю", 1);
        h.commit("р");
        assert_eq!(menu(h), ("тр".into(), 1));
    });
}
