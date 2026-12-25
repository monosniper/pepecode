//! Сценарии о том, что хранит сеанс: места в открытых и закрытых файлах, перенос строк, недавние
//! проекты, ширину панели файлов.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use pepe_core::CaretRange;
use pepe_lib::files::disk::encodings::tests::{SAMPLE, encoded};
use pepe_lib::session::{
    file_view_states::file_view_states,
    projects::{parse, session_name},
};
use pepe_ui::text::{UiText, t};

use super::harness::{self, Harness, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::{Button, TooltipText},
        place_of,
        view::{AreaId, AreaKey, EDITOR, Point, Project, Tooltip},
    },
    layout::view::FilesPanelWidth,
    popup::view::OpenMenu,
    session::view::{MAX_REMEMBERED_FILES, RecentProjects, SAVE_INTERVAL, WELCOME},
    texts::view::{Caret, Text, Viewport},
};

const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};

/// Текст файла сеанса открытого проекта.
fn read_session(h: &Harness) -> Option<String> {
    let root = h.see::<Project>(&()).unwrap().clone();
    let name = Path::new("sessions").join(session_name(&root));

    fs::read_to_string(h.state_file(name.to_str().unwrap())).ok()
}

/// Ждёт, пока после действия пройдёт срок записи сеанса, и доводит запись до конца.
fn pass_save_deadline(h: &mut Harness) {
    h.advance_and_wake(SAVE_INTERVAL);
    h.settle();
}

/// Записывает сеанс `text` для проекта ещё не открытого окна. На месте `<проект>` в тексте -
/// корень.
fn write_session(h: &Harness, text: &str) {
    let root = h.see::<Project>(&()).unwrap().clone();
    let text = text.replace("<проект>", root.to_str().unwrap());
    let session_file = h.state_file("sessions").join(session_name(&root));
    fs::create_dir_all(session_file.parent().unwrap()).unwrap();
    fs::write(session_file, text).unwrap();
}

fn caret_position(h: &Harness, name: &str) -> (usize, usize) {
    let position = h.see::<Caret>(&h.path(name)).unwrap().position;

    (position.line, position.column)
}

/// `count` строк, каждую из которых по её номеру даёт `line`.
fn numbered_lines(count: usize, line: impl Fn(usize) -> String) -> String {
    (0..count)
        .map(|number| format!("{}\n", line(number)))
        .collect()
}

/// Сеанс помнит места не больше чем `MAX_REMEMBERED_FILES` закрытых файлов и первыми забывает самые
/// давние из прочитанных. Испорченная строка места пропускается и не мешает остальным.
#[test]
fn places_of_closed_files_are_limited_and_those_of_the_session_go_first() {
    let text = "строка 1\nстрока 2\n";
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(&[("a.txt", text)], is_order_reversed);
        let mut session_text = numbered_lines(MAX_REMEMBERED_FILES, |number| {
            format!("place 0.0-1.2;0.0;0;0; <проект>/f{number}")
        });
        session_text.push_str("place мусор <проект>/x\n");
        write_session(&h, &session_text);
        h.exec.start();
        let finished_reads = h.run_works();
        h.configure(|_| {});
        h.open("a.txt", false);
        h.key("End");
        h.close("a.txt");
        h.settle();
        h.finish(finished_reads);
        h.settle();
        h.resize(700.0, 400.0);
        pass_save_deadline(&mut h);
        let saved_session = read_session(&h).expect("сеанс записан");
        let view_states = file_view_states(saved_session.as_bytes());
        let is_remembered = |name: &str| view_states.iter().any(|(path, _)| *path == h.path(name));
        assert_eq!(view_states.len(), MAX_REMEMBERED_FILES);
        assert!(is_remembered("a.txt"), "место закрытого");
        assert!(!is_remembered("f0"), "самое давнее из сеанса");
        assert!(is_remembered("f1") && is_remembered(&format!("f{}", MAX_REMEMBERED_FILES - 1)));
        assert!(!is_remembered("x"));
    }
}

/// Файл, укороченный после закрытия, открывается с курсором у нового конца. Место в самом начале
/// файла не запоминается.
#[test]
fn reopened_file_comes_back_to_its_place_clamped_to_a_shortened_file() {
    let long_text = numbered_lines(40, |number| format!("строка {number}"));
    in_both_orders(&[("a.txt", &long_text), ("b.txt", "b\n")], |h| {
        h.open("a.txt", false);
        for _ in 0..30 {
            h.key("Down");
        }
        for _ in 0..4 {
            h.key("Right");
        }
        assert_eq!(caret_position(h, "a.txt"), (30, 4));
        h.close("a.txt");
        h.settle();
        h.open("a.txt", false);
        assert_eq!(caret_position(h, "a.txt"), (30, 4));
        h.close("a.txt");
        h.settle();
        h.rewrite("a.txt", "один\nдва");
        h.open("a.txt", false);
        assert_eq!(caret_position(h, "a.txt"), (1, 3));
        h.key("Ctrl+Home");
        h.settle();
        h.close("a.txt");
        h.settle();
        h.open("b.txt", false);
        h.key("Right");
        pass_save_deadline(h);
        let saved_session = read_session(h).expect("сеанс записан");
        let file_path = h.path("a.txt");
        assert!(
            file_view_states(saved_session.as_bytes())
                .iter()
                .all(|(path, _)| *path != file_path),
            "{saved_session}"
        );
    });
}

/// Точка на значке свёртки у ряда `row` текста `name`.
fn fold_marker_point(h: &Harness, name: &str, row: f64) -> Point {
    let area_place = place_of(&h.exec, &h.text_area(name)).unwrap();
    let grid = h.see::<Viewport>(&h.path(name)).unwrap().grid;

    Point {
        x: area_place.x + f64::from(grid.gutter) - 14.0,
        y: area_place.y + (row + 0.5) * grid.line as f64,
    }
}

/// Состояние вкладки: курсоры (начало выделения и место), верх, левый край и число рядов.
type TabState = (Vec<(usize, usize, usize, usize)>, f64, f64, usize);

fn tab_state(h: &Harness, name: &str) -> TabState {
    let path = h.path(name);
    let carets = h.see::<Caret>(&path).unwrap().carets.iter();
    let carets = carets.map(|CaretRange { anchor, position }| {
        (anchor.line, anchor.column, position.line, position.column)
    });
    let viewport = h.see::<Viewport>(&path).unwrap();

    (
        carets.collect(),
        viewport.top,
        viewport.left,
        viewport.total,
    )
}

/// Сеанс хранит все курсоры с выделениями, свёрнутые строки и прокрутку вниз и вбок, а новый запуск
/// их возвращает.
#[test]
fn session_keeps_carets_scroll_and_folds_and_the_tab_gets_them_back() {
    let long_line = "x".repeat(150);
    let mut code = String::from("fn a() {\n    b();\n    c();\n    d();\n}\n");
    code.push_str(&numbered_lines(35, |number| {
        format!("// {number} {long_line}")
    }));
    let files = [("a.rs", code.as_str())];
    for is_order_reversed in [false, true] {
        let mut h = Harness::new(&files, is_order_reversed);
        h.open("a.rs", false);
        let unfolded_rows = tab_state(&h, "a.rs").3;
        h.click_times(fold_marker_point(&h, "a.rs", 0.0), Button::Left, 1);
        assert!(tab_state(&h, "a.rs").3 < unfolded_rows, "свёрнуто");
        let text_area = h.text_area("a.rs");
        h.click(&text_area, 3, 2);
        h.key("Ctrl+Alt+Down");
        h.key("Shift+Right");
        h.key("Shift+Right");
        let point = h.at(&text_area, 2, 2);
        h.wheel(point, 1.0);
        h.wheel_sideways(point, 1.0);
        h.advance_and_wake(Duration::from_secs(2));
        h.settle();
        let initial_state = tab_state(&h, "a.rs");
        assert_eq!(initial_state.0.len(), 2, "{initial_state:?}");
        assert!(
            initial_state
                .0
                .iter()
                .all(|(_, start, _, end)| start != end),
            "выделено"
        );
        assert!(
            initial_state.1 > 0.0 && initial_state.2 > 0.0,
            "{initial_state:?}"
        );
        h.close_button();
        h.settle();
        assert!(h.exec.should_close());
        let session_text = read_session(&h).unwrap();
        let mut reopened = Harness::with_project(
            h.path("").components().collect(),
            harness::window(harness::WIDTH, harness::HEIGHT),
            is_order_reversed,
        );
        reopened.begin();
        reopened.settle();
        assert_eq!(
            tab_state(&reopened, "a.rs"),
            initial_state,
            "{session_text}"
        );
        let selection = reopened
            .see::<Caret>(&reopened.path("a.rs"))
            .unwrap()
            .selection;
        assert_eq!(
            selection,
            h.see::<Caret>(&h.path("a.rs")).unwrap().selection
        );
    }
}

/// `wrap off` в сеансе сильнее настройки `wrap = true`. Alt+Z меняет и перенос, и запись о нём в
/// сеансе.
#[test]
fn wrap_off_of_the_session_beats_the_setting_and_is_written_back() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(&[("a.rs", "alpha\n")], is_order_reversed);
        write_session(
            &h,
            "tab <проект>/a.rs\nshown <проект>/a.rs\nwrap off <проект>/a.rs\n",
        );
        h.begin();
        h.configure(|settings| settings.wrap = true);
        h.settle();
        let file_path = h.path("a.rs");
        assert_eq!(h.see::<Text>(&file_path).unwrap().wraps, Some(false));
        assert!(!h.is_wrapped());
        let wrap_line = |state| format!("\nwrap {state} {}\n", file_path.display());
        h.key("Alt+Z");
        pass_save_deadline(&mut h);
        assert!(h.is_wrapped());
        let saved_session = read_session(&h).unwrap();
        assert!(saved_session.contains(&wrap_line("on")), "{saved_session}");
        h.key("Alt+Z");
        pass_save_deadline(&mut h);
        assert!(!h.is_wrapped());
        let saved_session = read_session(&h).unwrap();
        assert!(saved_session.contains(&wrap_line("off")), "{saved_session}");
    }
}

/// Окно без проекта, в списке недавних которого стоят `names`.
fn window_without_project(names: &[&str], is_order_reversed: bool) -> Harness {
    let files: Vec<(String, &str)> = names
        .iter()
        .map(|name| (format!("{name}/a.rs"), "a\n"))
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect();
    let dir = Harness::folder(&files);
    let recent_lines: Vec<String> = names
        .iter()
        .map(|name| format!("{}\n", dir.join(name).display()))
        .collect();
    let state_dir = dir.with_extension("state");
    fs::create_dir_all(&state_dir).unwrap();
    fs::write(state_dir.join("recent"), recent_lines.concat()).unwrap();
    let window = harness::window(harness::WIDTH, 700.0);
    let mut h = Harness::with_root(dir, PathBuf::new(), window, is_order_reversed);
    h.begin();

    h
}

fn recent_projects(h: &Harness) -> (Vec<String>, usize) {
    let recent = h.see::<RecentProjects>(&()).unwrap();
    let names = recent
        .projects
        .iter()
        .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned());

    (names.collect(), recent.selected)
}

/// Недавние проекты, записанные в файле.
fn saved_projects(h: &Harness) -> Vec<PathBuf> {
    parse(&fs::read(h.state_file("recent")).unwrap_or_default())
}

fn menu_texts(h: &Harness) -> Vec<String> {
    let menu = h.see::<OpenMenu>(&()).unwrap();

    menu.items.iter().map(|item| item.text.clone()).collect()
}

/// Когда убирают последнюю строку, выбор переходит на строку выше, а когда убраны все - на первую.
/// Открытый проект из недавних не убирается.
#[test]
fn last_row_passes_the_pick_up_and_the_open_project_stays() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(&["p1", "p2", "p3"], is_order_reversed);
        for key in ["Down", "Down", "Down"] {
            h.key(key);
        }
        assert_eq!(recent_projects(&h).1, 3);
        h.key("Delete");
        h.settle();
        assert_eq!(recent_projects(&h), (vec!["p1".into(), "p2".into()], 2));
        h.key("Delete");
        h.key("Delete");
        h.settle();
        assert_eq!(recent_projects(&h), (vec![], 0));
        assert_eq!(saved_projects(&h), Vec::<PathBuf>::new());
    }
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(&["p1", "p2"], is_order_reversed);
        h.choose_folder(Some(h.path("p1")));
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p1")));
        h.menu_button();
        h.settle();
        assert_eq!(menu_texts(&h)[0], "p2", "открытого в меню нет");
        h.key("Delete");
        h.settle();
        h.key("Delete");
        h.settle();
        assert_eq!(saved_projects(&h), [h.path("p1")]);
    }
}

/// Точка крестика в строке `text` области `area`: правее подписи, с подсказкой "убрать".
fn remove_button_point(h: &mut Harness, area: &AreaKey, text: &str) -> Point {
    let label_point = h.label(area, text);
    let area_place = place_of(&h.exec, area).unwrap();
    let mut point = Point {
        x: area_place.x + area_place.width - 2.0,
        y: label_point.y,
    };
    while point.x > label_point.x {
        h.exec.move_pointer(point);
        h.settle();
        let tooltip = h
            .see::<Tooltip>(&())
            .cloned()
            .flatten()
            .map(|tooltip| tooltip.text);
        if matches!(tooltip, Some(TooltipText::Button { name, .. }) if name == t(UiText::ForgetRecent))
        {
            return point;
        }
        point.x -= 4.0;
    }

    panic!("крестика у {text} нет")
}

/// Крестик в строке стартового экрана убирает недавний проект, и выбор переходит на соседний. В
/// меню проекта Delete и крестик оставляют меню открытым, а строку "Открыть директорию…" убрать нельзя.
#[test]
fn recent_project_is_forgotten_by_the_cross_of_its_row() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(&["p1", "p2", "p3"], is_order_reversed);
        h.key("Down");
        h.key("Down");
        let button_point = remove_button_point(&mut h, &WELCOME, "p2");
        h.click_at(button_point, Button::Left);
        h.settle();
        assert_eq!(recent_projects(&h), (vec!["p1".into(), "p3".into()], 2));
        assert_eq!(
            h.see::<Project>(&()),
            Some(&PathBuf::new()),
            "проект не открыт"
        );
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(saved_projects(&h), [h.path("p1"), h.path("p3")]);
    }
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(&["p1", "p2", "p3", "p4"], is_order_reversed);
        h.choose_folder(Some(h.path("p4")));
        h.key("Enter");
        h.settle();
        h.menu_button();
        h.settle();
        assert_eq!(menu_texts(&h)[..3], ["p1", "p2", "p3"]);
        h.key("Down");
        h.key("Delete");
        h.settle();
        assert!(h.popup(AreaId::Menu));
        assert_eq!(menu_texts(&h)[..2], ["p1", "p3"]);
        assert_eq!(h.see::<OpenMenu>(&()).unwrap().selected, 1);
        let button_point = remove_button_point(&mut h, &MENU, "p1");
        h.click_at(button_point, Button::Left);
        h.settle();
        assert!(h.popup(AreaId::Menu));
        assert_eq!(menu_texts(&h).len(), 2);
        assert_eq!(saved_projects(&h), [h.path("p4"), h.path("p3")]);
        h.key("Down");
        h.key("Delete");
        h.settle();
        assert_eq!(saved_projects(&h).len(), 2);
    }
}

/// Delete в меню строки на стартовом экране убирает проект, как и пункт этого меню: выбор переходит
/// на соседний, меню закрывается.
#[test]
fn delete_in_the_row_menu_of_the_welcome_forgets_the_project() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(&["p1", "p2", "p3"], is_order_reversed);
        let row_point = h.label(&WELCOME, "p2");
        h.click_at(row_point, Button::Right);
        h.settle();
        assert!(h.popup(AreaId::Menu));
        h.key("Delete");
        h.settle();
        assert_eq!(recent_projects(&h), (vec!["p1".into(), "p3".into()], 2));
        assert!(!h.popup(AreaId::Menu));
    }
}

/// Смена проекта не меняет ширину панели файлов, а спрятанная панель появляется снова с той же
/// шириной.
#[test]
fn project_switch_keeps_the_width_of_the_files_panel() {
    in_both_orders(
        &[("a.txt", "а"), ("src/c.txt", "в"), ("lib/d.txt", "г")],
        |h| {
            h.open("a.txt", false);
            let editor_left = place_of(&h.exec, &EDITOR).unwrap().x;
            let divider_point = Point {
                x: editor_left - 3.0,
                y: 200.0,
            };
            h.exec.move_pointer(divider_point);
            h.exec.press(divider_point, Button::Left);
            let drag_end = Point { x: 209.0, y: 200.0 };
            h.exec.move_pointer(drag_end);
            h.exec.release(drag_end, Button::Left);
            let panel_width = |h: &Harness| *h.see::<FilesPanelWidth>(&()).unwrap();
            assert_eq!(panel_width(h), 200.0);
            h.exec.set_project(h.path("src"));
            h.settle();
            assert_eq!(panel_width(h), 200.0);
            h.choose("src/c.txt");
            h.key("Alt+1");
            h.settle();
            assert_eq!(panel_width(h), 0.0);
            h.exec.set_project(h.path("lib"));
            h.settle();
            assert_eq!(h.see::<Project>(&()), Some(&h.path("lib")));
            assert_eq!(panel_width(h), 200.0);
        },
    );
}

/// Кодировка из сеанса действует на первое открытие. Файл, закрытый и открытый снова, читается по
/// своим байтам: его могли перевести в другую.
#[test]
fn encoding_of_the_session_is_used_once() {
    for is_order_reversed in [false, true] {
        let koi8 = pepe_core::FileEncoding::named("KOI8-R").unwrap();
        let mut h = Harness::not_started(&[], is_order_reversed);
        let cp1251 = pepe_core::FileEncoding::named("windows-1251").unwrap();
        std::fs::write(h.path("a.txt"), encoded(SAMPLE, cp1251)).unwrap();
        write_session(&h, "tab <проект>/a.txt\nencoding KOI8-R <проект>/a.txt\n");
        h.begin();
        let encoding = |h: &Harness| h.see::<Text>(&h.path("a.txt")).unwrap().snapshot.encoding();
        assert_eq!(encoding(&h), koi8);
        h.close("a.txt");
        h.open("a.txt", false);
        assert_eq!(encoding(&h), cp1251);
    }
}
