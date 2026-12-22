//! Куда идёт ввод: захваченный указатель, нажатие мимо строки ввода, список дополнения, область
//! под окошком.

use pepe_lib::keymap::key_press::press;

use super::{
    harness::{Harness, TITLE_BUTTON_Y, WIDTH, in_both_orders, pressed},
    probes::{LIST, ObserverLog, ObserverLogView, ObserverProbeMsg},
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Action, Button, CursorIcon, Input, KeyAction, Shortcut},
        place_of,
        view::{Area, AreaId, AreaKey, Point, PointerTarget},
    },
    highlighting::msg::FileColorsRequest,
    status::msg::StatusMsg,
    texts::msg::{CommandKind, TextsMsg},
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "alpha beta\nвторая\n"),
    ("b.txt", "b"),
    ("c.txt", "c"),
];

const DRAG_PREVIEW: AreaKey = AreaKey {
    component: ComponentId::Panes,
    area: AreaId::DragPreview,
};

fn drag_tab(h: &mut Harness, name: &str) -> Point {
    let from = h.tab(name);
    let to = Point {
        x: from.x + 40.0,
        y: from.y + 60.0,
    };
    h.exec.move_pointer(from);
    h.exec.press(from, Button::Left);
    h.exec.move_pointer(to);
    assert!(h.visible(&DRAG_PREVIEW));

    to
}

/// Вкладку перетаскивают из правой панели, а она единственная и ушла в левую клавишей: полосы
/// вкладок, которая держала указатель, нет. Отпускание вкладку кладёт, над окном ничего не
/// остаётся.
#[test]
fn dragged_tab_does_not_hang_when_its_strip_is_closed() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("c.txt", true);
        let at = drag_tab(h, "c.txt");
        h.key("Alt+Shift+Left");
        h.exec.release(at, Button::Left);
        h.wait(3000);
        assert!(
            !h.visible(&DRAG_PREVIEW),
            "вкладка висит над окном: {}",
            h.tabs()
        );
    });
}

/// Владелец узнаёт, что захвата нет, вводом, а не догадкой.
#[test]
fn owner_is_notified_when_the_grab_is_closed_with_its_area() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("c.txt", true);
        drag_tab(h, "c.txt");
        h.key("Alt+Shift+Left");
        let told = |(area, input): &(AreaKey, Input)| {
            area.component == ComponentId::Panes
                && matches!(input, Input::Cancel(_) | Input::Release { .. })
        };
        assert!(h.exec.counts.inputs.iter().any(told));
    });
}

/// Нажатие мимо строки файла её закрывает и срабатывает (`OUTSIDE`).
#[test]
fn press_outside_closes_the_line_of_files() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+N");
        assert!(h.visible(&crate::search::view::INPUT_LINE));
        h.click(&h.text_area("a.txt"), 12, 2);
        assert!(!h.visible(&crate::search::view::INPUT_LINE));
    });
}

fn note(h: &Harness) -> ObserverLogView {
    h.see::<ObserverLog>(&()).cloned().unwrap_or_default()
}

/// Нажат один модификатор.
fn lone(h: &mut Harness) {
    h.exec.key(&press::modifier());
}

/// Список дополнения - окошко поверх с `passes_through`, набор идёт в текст.
#[test]
fn letter_passes_the_list_of_completion_to_the_text() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec
            .send(ObserverProbeMsg::ShowCompletionList { shortcuts: false });
        assert!(h.visible(&LIST));
        h.key("x");
        assert_eq!(h.text("a.txt"), "xalpha beta\nвторая\n");
    });
}

/// Сообщение убирает команда тексту, а не любая клавиша; одиночный Ctrl
/// идёт тем же `Exec::key`.
#[test]
fn key_without_an_act_leaves_the_message() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(StatusMsg::Show("сказано".into()));
        h.key("F5");
        assert!(h.notice().is_some());
    });
}

/// Работу с `must_finish` отменить нельзя.
#[test]
fn retained_work_is_not_taken_off_by_its_slot() {
    in_both_orders(FILES, |h| {
        h.exec.send(ObserverProbeMsg::RunMustFinishWork);
        h.exec.send(ObserverProbeMsg::CancelWork("хранит"));
        assert_eq!(h.run_works().len(), 1);
    });
}

/// Меню у места текста, которое ушло с экрана, стоит у верха текста и берёт фокус.
#[test]
fn menu_of_a_place_off_the_screen_is_seen() {
    let long: String = (0..200).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.txt", &long)], |h| {
        h.open("a.txt", false);
        let over = h.at(&h.text_area("a.txt"), 5, 5);
        h.wheel(over, 10.0);
        h.wait(3000);
        h.menu_at_caret("a.txt");
        let menu = AreaKey {
            component: ComponentId::Popup,
            area: AreaId::Menu,
        };
        let seen = h.visible(&menu);
        h.key("PageDown");
        h.wheel(over, -1000.0);
        h.wait(3000);
        assert!(
            seen,
            "меню не видно, клавиша ушла в текст, а сверху меню всплыло: {}",
            h.visible(&menu)
        );
    });
}

/// Под окошком текст указателю не отвечает.
#[test]
fn text_under_a_window_does_not_answer_the_pointer() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+W");
        assert!(h.title().is_some());
        h.exec.counts.inputs.clear();
        // Ниже окошка, над текстом.
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let at = Point {
            x: place.x + 150.0,
            y: place.y + place.height - 5.0,
        };
        h.exec.move_pointer(at);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let text = |(area, _): &(AreaKey, Input)| area.component == ComponentId::Texts;
        assert!(!h.exec.counts.inputs.iter().any(text));
    });
}

/// Список дополнения решает по нажатию: слово и Backspace его не трогают, прочее снимает.
#[test]
fn list_is_notified_what_the_passing_press_does() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec
            .send(ObserverProbeMsg::ShowCompletionList { shortcuts: false });
        let mut told = |name: &str| {
            h.exec.counts.inputs.clear();
            h.key(name);

            std::mem::take(&mut h.exec.counts.inputs)
        };
        let passed = |act, text: Option<&str>| {
            let text = text.map(str::to_owned);

            (LIST, Input::UnhandledKey { action: act, text })
        };
        let typed = told("x");
        assert_eq!(typed[0], passed(None, Some("x")));
        assert!(matches!(&typed[1].1, Input::Text(text) if text == "x"));
        assert_eq!(
            told("Backspace")[0],
            passed(Some(KeyAction::EditBackspace), None)
        );
        assert_eq!(told("Home")[0].0, LIST);
        assert!(matches!(
            &told("Down")[..],
            [(_, Input::Action(KeyAction::ListDown, _))]
        ));
        h.exec.counts.inputs.clear();
        lone(h);
        assert_eq!(h.exec.counts.inputs, []);
    });
}

/// Запись сочетания берёт нажатие раньше раскладки, окошко вопроса - раньше неё.
#[test]
fn recording_takes_strokes_instead_of_acts() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.exec
            .send(ObserverProbeMsg::ShowCompletionList { shortcuts: true });
        h.exec.counts.inputs.clear();
        lone(h);
        h.key("Ctrl+Z");
        h.key("Esc");
        let heard = |name: &str| {
            let shortcut: Option<Shortcut> = pressed(name).shortcut();
            assert!(shortcut.is_some());

            (LIST, Input::Shortcut(shortcut))
        };
        assert_eq!(h.exec.counts.inputs, [heard("Ctrl+Z"), heard("Esc")]);
        assert_eq!(h.text("a.txt"), "xalpha beta\nвторая\n");
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.exec.counts.inputs.clear();
        h.key("Esc");
        let shortcuts = |(_, input): &(AreaKey, Input)| matches!(input, Input::Shortcut(_));
        assert!(!h.exec.counts.inputs.iter().any(shortcuts));
    });
}

/// `OUTSIDE`: строку закрывает левая кнопка мимо неё, а поиск в файле - ничто.
#[test]
fn line_is_closed_only_by_a_left_press_outside() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let prompt = crate::search::view::INPUT_LINE;
        let text = h.text_area("a.txt");
        h.key("Ctrl+Shift+N");
        h.click_at(h.at(&text, 12, 2), Button::Right);
        h.key("Esc");
        assert!(h.visible(&prompt), "правая кнопка");
        h.click_at(h.at(&text, 12, 2), Button::Right);
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        let place = place_of(&h.exec, &menu).unwrap();
        let row = Point {
            x: place.x + 20.0,
            y: place.y + 20.0,
        };
        h.click_at(row, Button::Left);
        assert!(h.visible(&prompt), "строка меню");
        let place = place_of(&h.exec, &prompt).unwrap();
        let own = Point {
            x: place.x + 30.0,
            y: place.y + 25.0,
        };
        h.click_at(own, Button::Left);
        assert!(h.visible(&prompt), "она сама");
        h.key("Esc");
        h.key("Ctrl+F");
        h.click(&text, 12, 2);
        assert!(h.visible(&prompt), "поиск в файле");
    });
}

/// Масштаб вокруг точки: колесо и жест масштаба говорят, где указатель.
#[test]
fn wheel_and_pinch_tell_where_the_pointer_is() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let over = h.at(&h.text_area("a.txt"), 1, 2);
        h.exec.move_pointer(over);
        h.exec.counts.inputs.clear();
        h.wheel(over, 1.0);
        h.exec.pinch(0.1, winit::event::TouchPhase::Moved);
        let at = h
            .exec
            .counts
            .inputs
            .iter()
            .filter_map(|(_, input)| match input {
                Input::Wheel { at, .. } | Input::Pinch { at, .. } => Some(*at),
                _ => None,
            });
        assert_eq!(at.collect::<Vec<_>>(), [over, over]);
    });
}

/// Отказ под вопросом о файле остаётся, что бы под ним ни нажимали.
#[test]
fn message_outlives_keys_that_do_not_reach_the_text() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Shift+Right");
        h.exec.send(StatusMsg::Show("сказано".into()));
        lone(h);
        h.click_at(h.at(&h.text_area("a.txt"), 1, 2), Button::Right);
        assert!(h.notice().is_some(), "меню открыто, команды тексту нет");
        h.click_at(h.at(&h.text_area("a.txt"), 0, 1), Button::Left);
        assert!(h.notice().is_none(), "курсор поставлен");
        h.exec.send(StatusMsg::Show("сказано".into()));
        h.click_at(h.at(&h.text_area("a.txt"), 1, 3), Button::Right);
        assert!(h.notice().is_none(), "одинокий курсор встал под меню");
        h.key("Esc");
        h.exec.send(StatusMsg::Show("сказано".into()));
        h.key("Ctrl+S");
        assert!(
            h.notice().is_none(),
            "просьба записать чистый тоже гасит сообщение"
        );
    });
}

/// Компонент, запаниковавший на правке, - от неё же и сказан.
#[test]
fn failure_by_an_edit_is_seen_after_it() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.panic_at(ComponentId::Highlighting, ComponentCall::Changed, 0);
        h.key("x");
        h.assert_panicked();
        assert!(h.notice().is_some());
        h.key("y");
        assert!(h.notice().is_none());
    });
}

/// Дополнение и подсказка параметров спрашиваются о наборе, а не о вставке, отмене и чужой правке.
#[test]
fn text_tells_typing_from_other_commands() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let mut did = |act: &dyn Fn(&mut Harness)| {
            let before = note(h).commands.len();
            act(h);

            note(h).commands[before..].to_vec()
        };
        assert_eq!(did(&|h| h.key("x")), [CommandKind::Typed("x".into())]);
        assert_eq!(did(&|h| h.key("Backspace")), [CommandKind::Erased]);
        assert_eq!(did(&|h| h.key("Ctrl+Z")), [CommandKind::Other]);
        assert_eq!(did(&|h| h.key("F5")), []);
    });
}

/// Правка чужого владельца - о ревизии: текст сменился - её нет.
#[test]
fn edit_of_another_owner_is_about_a_revision() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let edit = |revision| TextsMsg::Edit {
            path: path.clone(),
            revision,
            command: pepe_core::Command::Insert("z".into()),
            reveal: false,
        };
        let revision = h.see::<crate::texts::view::Text>(&path).unwrap().revision();
        h.exec.send(edit(revision));
        assert_eq!(h.text("a.txt"), "zalpha beta\nвторая\n");
        assert_eq!(note(h).commands.last(), Some(&CommandKind::Other));
        h.exec.send(edit(revision));
        assert_eq!(h.text("a.txt"), "zalpha beta\nвторая\n");
    });
}

/// Место ниже экрана: меню у нижнего края, целиком в тексте, и возвращается к своей строке.
#[test]
fn menu_of_a_place_below_the_screen_is_at_the_bottom() {
    let long: String = (0..200).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.txt", &long)], |h| {
        h.open("a.txt", false);
        let over = h.at(&h.text_area("a.txt"), 5, 5);
        h.wheel(over, 30.0);
        h.wait(3000);
        h.click(&h.text_area("a.txt"), 5, 1);
        h.wheel(over, -1000.0);
        h.wait(3000);
        h.menu_at_caret("a.txt");
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        let (text, place) = (
            place_of(&h.exec, &h.text_area("a.txt")).unwrap(),
            place_of(&h.exec, &menu).unwrap(),
        );
        assert!((text.y + text.height - place.y - place.height).abs() < 1.0);
        h.wheel(over, 30.0);
        h.wait(3000);
        assert!(
            place_of(&h.exec, &menu).unwrap().y < place.y,
            "встало у строки"
        );
    });
}

/// Повторная работа на том же месте начатое изменение системы не выбрасывает.
#[test]
fn retained_work_is_not_taken_off_by_another_in_its_slot() {
    in_both_orders(FILES, |h| {
        h.exec.send(ObserverProbeMsg::RunMustFinishWork);
        h.exec.send(ObserverProbeMsg::RunMustFinishWork);
        assert_eq!(h.run_works().len(), 2);
    });
}

/// Память очереди работ старит её владелец и без процесса: команда git, изменение снаружи.
#[test]
fn memory_of_a_queue_is_outdated_without_a_process() {
    in_both_orders(&[("a.rs", "fn a() {}\n")], |h| {
        let path = h.path("a.rs");
        let ask = |h: &mut Harness| {
            let (path, from_tabs) = (path.clone(), false);
            h.exec
                .send(ObserverProbeMsg::AskFileColors(FileColorsRequest {
                    path,
                    from_tabs,
                }));
            let told = note(h).tints.len();
            h.settle();

            told
        };
        assert_eq!([ask(h), ask(h)], [0, 2], "второй ответ - из памяти");
        h.exec.send(ObserverProbeMsg::Outdate(path.clone()));
        assert_eq!(ask(h), 2, "память устарела");
        assert_eq!(note(h).tints.len(), 3);
    });
}

/// Меню под точкой - одно действие у всех: нажатие приходит владельцу области, а не обработчику
/// по умолчанию.
#[test]
fn menu_under_the_pointer_is_asked_of_the_owner() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let places = [(h.tab("a.txt"), ComponentId::Panes), {
            let text = h.text_area("a.txt");

            (h.at(&text, 1, 2), ComponentId::Texts)
        }];
        for (at, part) in places {
            h.exec.counts.inputs.clear();
            h.click_at(at, Button::Right);
            let right = |(area, input): &(AreaKey, Input)| {
                let button = Button::Right;

                area.component == part
                    && matches!(input, Input::Pointer { button: it, .. } if *it == button)
            };
            assert!(h.exec.counts.inputs.iter().any(right));
            let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
            let cause = h.see::<Area>(&menu).and_then(|it| it.cause.clone());
            assert_eq!(cause.map(|it| it.action), Some(Action::Menu));
            h.key("Esc");
        }
    });
}

/// Рамка окна под окошком не отвечает: окошко закрывает и её.
#[test]
fn title_does_not_answer_the_pointer_under_a_window() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+W");
        let (x, y) = (WIDTH - 88.0, TITLE_BUTTON_Y);
        h.exec.move_pointer(Point { x, y });
        let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
        assert_eq!(hovered, None);
        h.click_at(Point { x, y }, Button::Left);
        assert!(h.title().is_some(), "окошко на месте");
    });
}

/// Вкладку сменили, пока тянули ползунок: он отпущен, и взятый снова стоит под указателем.
#[test]
fn thumb_is_let_go_when_its_text_is_hidden() {
    let long = "строка\n".repeat(300);
    in_both_orders(&[("a.txt", &long), ("b.txt", "b")], |h| {
        h.open("b.txt", false);
        h.open("a.txt", false);
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let on = |y: f64| Point {
            x: place.x + place.width - 7.0,
            y: place.y + y,
        };
        h.exec.move_pointer(on(5.0));
        h.exec.press(on(5.0), Button::Left);
        h.exec.move_pointer(on(105.0));
        h.key("Ctrl+Tab");
        h.settle();
        assert!(!h.visible(&h.text_area("a.txt")));
        h.exec.release(on(105.0), Button::Left);
        h.key("Ctrl+Tab");
        h.settle();
        let top = h.top("a.txt");
        assert!(top > 0.0);
        h.exec.move_pointer(on(112.0));
        h.exec.press(on(112.0), Button::Left);
        assert_eq!(h.top("a.txt"), top);
    });
}

/// Отпускание правой кнопки посреди перетаскивания левой его не кончает.
#[test]
fn release_of_the_right_button_does_not_end_the_left_drag() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let area = h.text_area("a.txt");
        let (from, mid, to) = (h.at(&area, 0, 0), h.at(&area, 0, 3), h.at(&area, 0, 8));
        h.exec.move_pointer(from);
        h.exec.press(from, Button::Left);
        h.exec.move_pointer(mid);
        h.exec.release(mid, Button::Right);
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        let caret = h
            .see::<crate::texts::view::Caret>(&h.path("a.txt"))
            .unwrap();
        let end = caret.selection.map(|(_, end)| end.column);
        assert_eq!(end, Some(8));
    });
}
