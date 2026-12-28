//! Кому достаётся ввод: область, которая удерживает указатель, нажатие вне строки ввода, список
//! дополнения и область под окошком.

use pepe_lib::keymap::key_press::press;
use pepe_ui::text::{UiText, t};

use super::{
    harness::{BOUND_SHORTCUT, Harness, TITLE_BUTTON_Y, WIDTH, in_both_orders, pressed},
    probes::{LIST, ObserverLog, ObserverLogView, ObserverProbeMsg},
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Action, Button, CursorIcon, Input, KeyAction, Shortcut, TextInput},
        place_of,
        view::{Area, AreaId, AreaKey, Point, PointerTarget},
    },
    highlighting::msg::FileColorsRequest,
    status::msg::StatusMsg,
    texts::{
        msg::{CommandKind, TextsMsg},
        view::Viewport,
    },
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

/// Тянет вкладку `name` на середину окна и возвращает точку указателя.
fn drag_tab(h: &mut Harness, name: &str) -> Point {
    let from = h.tab(name);
    let to = Point {
        x: from.x + 40.0,
        y: from.y + 60.0,
    };
    h.exec.move_pointer(from);
    h.exec.press(from, Button::Left);
    h.exec.move_pointer(to);
    assert!(h.is_visible(&DRAG_PREVIEW));

    to
}

/// Вкладку правой панели тянут мышью, а клавиши уносят её в левую. Правая панель закрывается, и
/// полосы вкладок, которая удерживала указатель, больше нет. После отпускания над окном ничего не
/// остаётся.
#[test]
fn dragged_tab_does_not_hang_when_its_strip_is_closed() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("c.txt", true);
        let release_point = drag_tab(h, "c.txt");
        h.key("Alt+Shift+Left");
        h.exec.release(release_point, Button::Left);
        h.wait(3000);
        assert!(
            !h.is_visible(&DRAG_PREVIEW),
            "вкладка висит над окном: {}",
            h.tabs()
        );
    });
}

/// Когда область, которая удерживала указатель, закрылась, её владелец узнаёт об этом событием
/// ввода.
#[test]
fn owner_is_notified_when_the_grab_is_closed_with_its_area() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("c.txt", true);
        drag_tab(h, "c.txt");
        h.key("Alt+Shift+Left");
        let ends_drag = |(area, input): &(AreaKey, Input)| {
            area.component == ComponentId::Panes
                && matches!(input, Input::Cancel(_) | Input::Release { .. })
        };
        assert!(h.exec.counts.inputs.iter().any(ends_drag));
    });
}

fn observer_log(h: &Harness) -> ObserverLogView {
    h.see::<ObserverLog>(&()).cloned().unwrap_or_default()
}

/// Нажимает один модификатор без другой клавиши.
fn press_modifier(h: &mut Harness) {
    h.exec.key(&press::modifier());
}

/// Список дополнения пропускает набор в текст (`passes_through`).
#[test]
fn letter_passes_the_list_of_completion_to_the_text() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec
            .send(ObserverProbeMsg::ShowCompletionList { shortcuts: false });
        assert!(h.is_visible(&LIST));
        h.key("x");
        assert_eq!(h.text("a.txt"), "xalpha beta\nвторая\n");
    });
}

/// Сообщение убирает только команда тексту, а не любая клавиша.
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

/// Меню у места, которое прокрутили за верх экрана, стоит у верха текста и берёт фокус.
#[test]
fn menu_of_a_place_off_the_screen_is_seen() {
    let long_text: String = (0..200).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.txt", &long_text)], |h| {
        h.open("a.txt", false);
        let point = h.at(&h.text_area("a.txt"), 5, 5);
        h.wheel(point, 10.0);
        h.wait(3000);
        h.menu_at_caret("a.txt");
        let menu = AreaKey {
            component: ComponentId::Popup,
            area: AreaId::Menu,
        };
        let is_menu_visible = h.is_visible(&menu);
        h.key("PageDown");
        h.wheel(point, -1000.0);
        h.wait(3000);
        assert!(
            is_menu_visible,
            "меню не видно, клавиша ушла в текст, а сверху меню всплыло: {}",
            h.is_visible(&menu)
        );
    });
}

/// Текст под окошком не отвечает указателю.
#[test]
fn text_under_a_window_does_not_answer_the_pointer() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+W");
        assert!(h.title().is_some());
        h.exec.counts.inputs.clear();
        // Точка ниже окошка, над текстом.
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let point = Point {
            x: place.x + 150.0,
            y: place.y + place.height - 5.0,
        };
        h.exec.move_pointer(point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let is_text_input = |(area, _): &(AreaKey, Input)| area.component == ComponentId::Texts;
        assert!(!h.exec.counts.inputs.iter().any(is_text_input));
    });
}

/// Список дополнения сам решает, что делать по нажатию: набор буквы и Backspace его не закрывают,
/// остальное закрывает.
#[test]
fn list_is_notified_what_the_passing_press_does() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.exec
            .send(ObserverProbeMsg::ShowCompletionList { shortcuts: false });
        let mut inputs_of_key = |name: &str| {
            h.exec.counts.inputs.clear();
            h.key(name);

            std::mem::take(&mut h.exec.counts.inputs)
        };
        let unhandled_key = |action, text: Option<&str>| {
            let text = text.map(str::to_owned);

            (LIST, Input::UnhandledKey { action, text })
        };
        let letter_inputs = inputs_of_key("x");
        assert_eq!(letter_inputs[0], unhandled_key(None, Some("x")));
        assert!(matches!(&letter_inputs[1].1, Input::Text(TextInput::Typed(text)) if text == "x"));
        assert_eq!(
            inputs_of_key("Backspace")[0],
            unhandled_key(Some(KeyAction::EditBackspace), None)
        );
        assert_eq!(inputs_of_key("Home")[0].0, LIST);
        assert!(matches!(
            &inputs_of_key("Down")[..],
            [(_, Input::Action(KeyAction::ListDown, _))]
        ));
        h.exec.counts.inputs.clear();
        press_modifier(h);
        assert_eq!(h.exec.counts.inputs, []);
    });
}

/// Пока записывается сочетание, нажатия идут в запись, а не выполняют команды; окошко вопроса
/// получает их раньше записи.
#[test]
fn recording_takes_strokes_instead_of_acts() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.exec
            .send(ObserverProbeMsg::ShowCompletionList { shortcuts: true });
        h.exec.counts.inputs.clear();
        press_modifier(h);
        h.key("Ctrl+Z");
        h.key("Esc");
        let shortcut_input = |name: &str| {
            let shortcut: Option<Shortcut> = pressed(name).shortcut();
            assert!(shortcut.is_some());

            (LIST, Input::Shortcut(shortcut))
        };
        assert_eq!(
            h.exec.counts.inputs,
            [shortcut_input("Ctrl+Z"), shortcut_input("Esc")]
        );
        assert_eq!(h.text("a.txt"), "xalpha beta\nвторая\n");
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.exec.counts.inputs.clear();
        h.key("Esc");
        let is_shortcut_input = |(_, input): &(AreaKey, Input)| matches!(input, Input::Shortcut(_));
        assert!(!h.exec.counts.inputs.iter().any(is_shortcut_input));
    });
}

/// Строку поиска файлов закрывает только левая кнопка вне строки, а строку поиска в тексте нажатия
/// не закрывают (`OUTSIDE`).
#[test]
fn line_is_closed_only_by_a_left_press_outside() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let prompt = crate::search::view::INPUT_LINE;
        let text = h.text_area("a.txt");
        h.key("Ctrl+Shift+N");
        h.click_at(h.at(&text, 12, 2), Button::Right);
        h.key("Esc");
        assert!(h.is_visible(&prompt), "правая кнопка");
        h.click_at(h.at(&text, 12, 2), Button::Right);
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        let menu_place = place_of(&h.exec, &menu).unwrap();
        let menu_row = Point {
            x: menu_place.x + 20.0,
            y: menu_place.y + 20.0,
        };
        h.click_at(menu_row, Button::Left);
        assert!(h.is_visible(&prompt), "строка меню");
        let prompt_place = place_of(&h.exec, &prompt).unwrap();
        let prompt_point = Point {
            x: prompt_place.x + 30.0,
            y: prompt_place.y + 25.0,
        };
        h.click_at(prompt_point, Button::Left);
        assert!(h.is_visible(&prompt), "она сама");
        h.click(&text, 12, 2);
        assert!(!h.is_visible(&prompt), "текст вне строки");
        h.key("Ctrl+F");
        h.click(&text, 12, 2);
        assert!(h.is_visible(&prompt), "поиск в файле");
    });
}

/// Масштаб меняется вокруг точки, поэтому колесо и жест масштаба сообщают, где указатель.
#[test]
fn wheel_and_pinch_tell_where_the_pointer_is() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let point = h.at(&h.text_area("a.txt"), 1, 2);
        h.exec.move_pointer(point);
        h.exec.counts.inputs.clear();
        h.wheel(point, 1.0);
        h.exec.pinch(0.1, winit::event::TouchPhase::Moved);
        let input_points = h
            .exec
            .counts
            .inputs
            .iter()
            .filter_map(|(_, input)| match input {
                Input::Wheel { at, .. } | Input::Pinch { at, .. } => Some(*at),
                _ => None,
            });
        assert_eq!(input_points.collect::<Vec<_>>(), [point, point]);
    });
}

/// Сообщение остаётся, пока нажатия не дают команды тексту.
#[test]
fn message_outlives_keys_that_do_not_reach_the_text() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Shift+Right");
        h.exec.send(StatusMsg::Show("сказано".into()));
        press_modifier(h);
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

/// Сообщение о панике, которую вызвала правка, видно и после этой правки.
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

/// Дополнение и подсказку параметров вызывает только набор, а не вставка, отмена или правка другого
/// компонента.
#[test]
fn text_tells_typing_from_other_commands() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let mut commands_of = |action: &dyn Fn(&mut Harness)| {
            let command_count = observer_log(h).commands.len();
            action(h);

            observer_log(h).commands[command_count..].to_vec()
        };
        assert_eq!(
            commands_of(&|h| h.key("x")),
            [CommandKind::Typed("x".into())]
        );
        assert_eq!(commands_of(&|h| h.key("Backspace")), [CommandKind::Erased]);
        assert_eq!(commands_of(&|h| h.key("Ctrl+Z")), [CommandKind::Other]);
        assert_eq!(commands_of(&|h| h.key("F5")), []);
    });
}

/// Правка другого компонента относится к ревизии текста: если текст уже изменился, она не
/// применяется.
#[test]
fn edit_of_another_owner_is_about_a_revision() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let path = h.path("a.txt");
        let insert_message = |revision| TextsMsg::Edit {
            path: path.clone(),
            revision,
            command: pepe_core::Command::Insert("z".into()),
            reveal: false,
        };
        let revision = h.see::<crate::texts::view::Text>(&path).unwrap().revision();
        h.exec.send(insert_message(revision));
        assert_eq!(h.text("a.txt"), "zalpha beta\nвторая\n");
        assert_eq!(observer_log(h).commands.last(), Some(&CommandKind::Other));
        h.exec.send(insert_message(revision));
        assert_eq!(h.text("a.txt"), "zalpha beta\nвторая\n");
    });
}

/// Меню у места, которое прокрутили за низ экрана, стоит у нижнего края текста, а потом
/// возвращается к своей строке.
#[test]
fn menu_of_a_place_below_the_screen_is_at_the_bottom() {
    let long_text: String = (0..200).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.txt", &long_text)], |h| {
        h.open("a.txt", false);
        let point = h.at(&h.text_area("a.txt"), 5, 5);
        h.wheel(point, 30.0);
        h.wait(3000);
        h.click(&h.text_area("a.txt"), 5, 1);
        h.wheel(point, -1000.0);
        h.wait(3000);
        h.menu_at_caret("a.txt");
        let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
        let (text_place, menu_place) = (
            place_of(&h.exec, &h.text_area("a.txt")).unwrap(),
            place_of(&h.exec, &menu).unwrap(),
        );
        assert!((text_place.y + text_place.height - menu_place.y - menu_place.height).abs() < 1.0);
        h.wheel(point, 30.0);
        h.wait(3000);
        assert!(
            place_of(&h.exec, &menu).unwrap().y < menu_place.y,
            "встало у строки"
        );
    });
}

/// Начатую работу с `must_finish` не вытесняет другая с тем же назначением.
#[test]
fn retained_work_is_not_taken_off_by_another_in_its_slot() {
    in_both_orders(FILES, |h| {
        h.exec.send(ObserverProbeMsg::RunMustFinishWork);
        h.exec.send(ObserverProbeMsg::RunMustFinishWork);
        assert_eq!(h.run_works().len(), 2);
    });
}

/// Владелец может объявить сохранённые ответы очереди устаревшими и без запуска процесса, например
/// после команды git или изменения снаружи.
#[test]
fn memory_of_a_queue_is_outdated_without_a_process() {
    in_both_orders(&[("a.rs", "fn a() {}\n")], |h| {
        let path = h.path("a.rs");
        let known_color_count = |h: &mut Harness| {
            let (path, from_tabs) = (path.clone(), false);
            h.exec
                .send(ObserverProbeMsg::AskFileColors(FileColorsRequest {
                    path,
                    from_tabs,
                    text: None,
                }));
            let count = observer_log(h).tints.len();
            h.settle();

            count
        };
        assert_eq!(
            [known_color_count(h), known_color_count(h)],
            [0, 2],
            "второй ответ - из памяти"
        );
        h.exec.send(ObserverProbeMsg::Outdate(path.clone()));
        assert_eq!(known_color_count(h), 2, "память устарела");
        assert_eq!(observer_log(h).tints.len(), 3);
    });
}

/// Правое нажатие приходит владельцу области, и у всех владельцев оно открывает меню одним и тем же
/// действием.
#[test]
fn menu_under_the_pointer_is_asked_of_the_owner() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let targets = [(h.tab("a.txt"), ComponentId::Panes), {
            let text = h.text_area("a.txt");

            (h.at(&text, 1, 2), ComponentId::Texts)
        }];
        for (point, component) in targets {
            h.exec.counts.inputs.clear();
            h.click_at(point, Button::Right);
            let is_right_press = |(area, input): &(AreaKey, Input)| {
                area.component == component
                    && matches!(input, Input::Pointer { button, .. } if *button == Button::Right)
            };
            assert!(h.exec.counts.inputs.iter().any(is_right_press));
            let menu = AreaKey::new(ComponentId::Popup, AreaId::Menu);
            let cause = h.see::<Area>(&menu).and_then(|it| it.cause.clone());
            assert_eq!(cause.map(|it| it.action), Some(Action::Menu));
            h.key("Esc");
        }
    });
}

/// Заголовок окна под окошком не отвечает указателю.
#[test]
fn title_does_not_answer_the_pointer_under_a_window() {
    in_both_orders(FILES, |h| {
        let (x, y) = (WIDTH - 88.0, TITLE_BUTTON_Y);
        let hovered = |h: &mut Harness| {
            h.exec.move_pointer(Point { x, y });

            h.see::<PointerTarget>(&()).unwrap().hovered.clone()
        };
        h.open("a.txt", false);
        assert!(hovered(h).is_some(), "без окошка здесь кнопка");
        h.key("x");
        h.key("Ctrl+W");
        assert_eq!(hovered(h), None);
        h.click_at(Point { x, y }, Button::Left);
        assert!(h.title().is_some(), "окошко на месте");
    });
}

/// Вкладку сменили, пока тянули ползунок: он отпускается, и взятый заново не прыгает.
#[test]
fn thumb_is_let_go_when_its_text_is_hidden() {
    let long_text = "строка\n".repeat(300);
    in_both_orders(&[("a.txt", &long_text), ("b.txt", "b")], |h| {
        h.open("b.txt", false);
        h.open("a.txt", false);
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let thumb_point = |offset: f64| Point {
            x: place.x + place.width - 7.0,
            y: place.y + offset,
        };
        h.exec.move_pointer(thumb_point(5.0));
        h.exec.press(thumb_point(5.0), Button::Left);
        h.exec.move_pointer(thumb_point(105.0));
        h.key("Ctrl+Tab");
        h.settle();
        assert!(!h.is_visible(&h.text_area("a.txt")));
        let captured = &h.see::<PointerTarget>(&()).unwrap().captured;
        assert_eq!(*captured, None, "ползунок отпущен вместе с текстом");
        h.exec.release(thumb_point(105.0), Button::Left);
        h.key("Ctrl+Tab");
        h.settle();
        let top = |h: &Harness| h.see::<Viewport>(&h.path("a.txt")).unwrap().top;
        let top_before = top(h);
        assert!(top_before > 0.0, "текст прокручен");
        h.exec.move_pointer(thumb_point(112.0));
        h.exec.press(thumb_point(112.0), Button::Left);
        assert_eq!(top(h), top_before);
    });
}

/// Отпущенная правая кнопка не прерывает выделение левой.
#[test]
fn release_of_the_right_button_does_not_end_the_left_drag() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let area = h.text_area("a.txt");
        let (start, middle, target) = (h.at(&area, 0, 0), h.at(&area, 0, 3), h.at(&area, 0, 8));
        h.exec.move_pointer(start);
        h.exec.press(start, Button::Left);
        h.exec.move_pointer(middle);
        h.exec.release(middle, Button::Right);
        h.exec.move_pointer(target);
        h.exec.release(target, Button::Left);
        let caret = h
            .see::<crate::texts::view::Caret>(&h.path("a.txt"))
            .unwrap();
        let end_column = caret.selection.map(|(_, end)| end.column);
        assert_eq!(end_column, Some(8));
    });
}

/// Точное сочетание области важнее сочетания окна с лишним Alt, но только там, где у области есть
/// это действие.
#[test]
fn exact_shortcut_of_an_area_beats_a_loose_one_of_the_window() {
    in_both_orders(FILES, |h| {
        let opens_changes =
            |h: &Harness| h.notice().map(|(text, _)| text) == Some(t(UiText::NoRepository));
        h.open("a.txt", false);
        h.key("Ctrl+F");
        h.bind(KeyAction::FindCase);
        h.key(BOUND_SHORTCUT);
        h.settle();
        assert_eq!(h.prompt().unwrap().switches, [true, false, false]);
        assert!(!opens_changes(h));
        h.key("Esc");
        h.key("Ctrl+Shift+N");
        h.key(BOUND_SHORTCUT);
        h.settle();
        assert!(opens_changes(h), "{:?}", h.notice());
    });
}
