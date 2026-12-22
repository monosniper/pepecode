//! Сеанс хранит: места закрытых и открытых файлов, перенос строк, недавние проекты, ширину
//! панели.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use pepe_core::CaretRange;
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
    layout::view::Split,
    popup::view::OpenMenu,
    session::view::{MAX_REMEMBERED_FILES, RecentProjects, SAVE_INTERVAL, WELCOME},
    texts::view::{Caret, Text, Viewport},
};

const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};

/// Файл сеанса открытого проекта.
fn session(h: &Harness) -> Option<String> {
    let root = h.see::<Project>(&()).unwrap().clone();
    let name = Path::new("sessions").join(session_name(&root));

    fs::read_to_string(h.state_file(name.to_str().unwrap())).ok()
}

/// Срок записи после действия прошёл.
fn due(h: &mut Harness) {
    h.advance_and_wake(SAVE_INTERVAL);
    h.settle();
}

/// Файл сеанса `text` проекта окна, ещё не открытого (`<проект>` - корень).
fn write_session(h: &Harness, text: &str) {
    let root = h.see::<Project>(&()).unwrap().clone();
    let text = text.replace("<проект>", root.to_str().unwrap());
    let file = h.state_file("sessions").join(session_name(&root));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn caret(h: &Harness, name: &str) -> (usize, usize) {
    let position = h.see::<Caret>(&h.path(name)).unwrap().position;

    (position.line, position.column)
}

/// Строки `count` с номером.
fn numbered(count: usize, line: impl Fn(usize) -> String) -> String {
    (0..count).map(|at| format!("{}\n", line(at))).collect()
}

/// Места закрытых файлов - не больше `MAX_REMEMBERED_FILES`: самые давние, прочитанные из сеанса,
/// забыты первыми; строка места с мусором не читается и не мешает остальным.
#[test]
fn places_of_closed_files_are_limited_and_those_of_the_session_go_first() {
    let text = "строка 1\nстрока 2\n";
    for reversed in [false, true] {
        let mut h = Harness::not_started(&[("a.txt", text)], reversed);
        let mut kept = numbered(MAX_REMEMBERED_FILES, |at| {
            format!("place 0.0-1.2;0.0;0;0; <проект>/f{at}")
        });
        kept.push_str("place мусор <проект>/x\n");
        write_session(&h, &kept);
        h.exec.start();
        let read = h.run_works();
        h.configure(|_| {});
        h.open("a.txt", false);
        h.key("End");
        h.close("a.txt");
        h.settle();
        h.finish(read);
        h.settle();
        h.resize(700.0, 400.0);
        due(&mut h);
        let written = session(&h).expect("сеанс записан");
        let kept = file_view_states(written.as_bytes());
        let has = |name: &str| kept.iter().any(|(path, _)| *path == h.path(name));
        assert_eq!(kept.len(), MAX_REMEMBERED_FILES);
        assert!(has("a.txt"), "место закрытого");
        assert!(!has("f0"), "самое давнее из сеанса");
        assert!(has("f1") && has(&format!("f{}", MAX_REMEMBERED_FILES - 1)));
        assert!(!has("x"));
    }
}

/// Место закрытого файла, укороченного с тех пор, прижато к его концу; курсор в начале не
/// помнится.
#[test]
fn reopened_file_comes_back_to_its_place_clamped_to_a_shortened_file() {
    let long = numbered(40, |at| format!("строка {at}"));
    in_both_orders(&[("a.txt", &long), ("b.txt", "b\n")], |h| {
        h.open("a.txt", false);
        for _ in 0..30 {
            h.key("Down");
        }
        for _ in 0..4 {
            h.key("Right");
        }
        assert_eq!(caret(h, "a.txt"), (30, 4));
        h.close("a.txt");
        h.settle();
        h.open("a.txt", false);
        assert_eq!(caret(h, "a.txt"), (30, 4));
        h.close("a.txt");
        h.settle();
        h.rewrite("a.txt", "один\nдва");
        h.open("a.txt", false);
        assert_eq!(caret(h, "a.txt"), (1, 3));
        h.key("Ctrl+Home");
        h.settle();
        h.close("a.txt");
        h.settle();
        h.open("b.txt", false);
        h.key("Right");
        due(h);
        let written = session(h).expect("сеанс записан");
        let a = h.path("a.txt");
        assert!(
            file_view_states(written.as_bytes())
                .iter()
                .all(|(path, _)| *path != a),
            "{written}"
        );
    });
}

/// Значок свёртки строки `row` текста `name`.
fn fold_sign(h: &Harness, name: &str, row: f64) -> Point {
    let place = place_of(&h.exec, &h.text_area(name)).unwrap();
    let grid = h.see::<Viewport>(&h.path(name)).unwrap().grid;

    Point {
        x: place.x + f64::from(grid.gutter) - 14.0,
        y: place.y + (row + 0.5) * grid.line as f64,
    }
}

/// Курсоры (начало выделения и место), верх, левый край, рядов всего.
type Placed = (Vec<(usize, usize, usize, usize)>, f64, f64, usize);

/// Место вкладки словами.
fn placed(h: &Harness, name: &str) -> Placed {
    let path = h.path(name);
    let carets = h.see::<Caret>(&path).unwrap().carets.iter();
    let carets = carets.map(|CaretRange { anchor, position }| {
        (anchor.line, anchor.column, position.line, position.column)
    });
    let view = h.see::<Viewport>(&path).unwrap();

    (carets.collect(), view.top, view.left, view.total)
}

/// В сеансе - все курсоры с выделениями, свёртка и прокрутка вниз и вбок; новый запуск ставит
/// вкладку на это место.
#[test]
fn session_keeps_carets_scroll_and_folds_and_the_tab_gets_them_back() {
    let wide = "x".repeat(150);
    let mut code = String::from("fn a() {\n    b();\n    c();\n    d();\n}\n");
    code.push_str(&numbered(35, |at| format!("// {at} {wide}")));
    let files = [("a.rs", code.as_str())];
    for reversed in [false, true] {
        let mut h = Harness::new(&files, reversed);
        h.open("a.rs", false);
        let total = placed(&h, "a.rs").3;
        h.click_times(fold_sign(&h, "a.rs", 0.0), Button::Left, 1);
        assert!(placed(&h, "a.rs").3 < total, "свёрнуто");
        let area = h.text_area("a.rs");
        h.click(&area, 3, 2);
        h.key("Ctrl+Alt+Down");
        h.key("Shift+Right");
        h.key("Shift+Right");
        let at = h.at(&area, 2, 2);
        h.wheel(at, 1.0);
        h.sideways(at, 1.0);
        h.advance_and_wake(Duration::from_secs(2));
        h.settle();
        let before = placed(&h, "a.rs");
        assert_eq!(before.0.len(), 2, "{before:?}");
        assert!(
            before.0.iter().all(|(_, from, _, to)| from != to),
            "выделено"
        );
        assert!(before.1 > 0.0 && before.2 > 0.0, "{before:?}");
        h.close_button();
        h.settle();
        assert!(h.exec.should_close());
        let text = session(&h).unwrap();
        let mut again = Harness::with_project(
            h.path("").components().collect(),
            harness::window(harness::WIDTH, harness::HEIGHT),
            reversed,
        );
        again.begin();
        again.settle();
        assert_eq!(placed(&again, "a.rs"), before, "{text}");
        let selection = again.see::<Caret>(&again.path("a.rs")).unwrap().selection;
        assert_eq!(
            selection,
            h.see::<Caret>(&h.path("a.rs")).unwrap().selection
        );
    }
}

/// `wrap off` в сеансе сильнее настройки `wrap = true`; второй Alt+Z пишет `wrap off`.
#[test]
fn wrap_off_of_the_session_beats_the_setting_and_is_written_back() {
    for reversed in [false, true] {
        let mut h = Harness::not_started(&[("a.rs", "alpha\n")], reversed);
        write_session(
            &h,
            "tab <проект>/a.rs\nshown <проект>/a.rs\nwrap off <проект>/a.rs\n",
        );
        h.begin();
        h.configure(|settings| settings.wrap = true);
        h.settle();
        let a = h.path("a.rs");
        assert_eq!(h.see::<Text>(&a).unwrap().wraps, Some(false));
        assert!(!h.wrapped());
        let line = |on| format!("\nwrap {on} {}\n", a.display());
        h.key("Alt+Z");
        due(&mut h);
        assert!(h.wrapped());
        let written = session(&h).unwrap();
        assert!(written.contains(&line("on")), "{written}");
        h.key("Alt+Z");
        due(&mut h);
        assert!(!h.wrapped());
        let written = session(&h).unwrap();
        assert!(written.contains(&line("off")), "{written}");
    }
}

/// Окно без проекта с недавними `names` по порядку.
fn welcomed(names: &[&str], reversed: bool) -> Harness {
    let files: Vec<(String, &str)> = names
        .iter()
        .map(|name| (format!("{name}/a.rs"), "a\n"))
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect();
    let dir = Harness::folder(&files);
    let listed: Vec<String> = names
        .iter()
        .map(|name| format!("{}\n", dir.join(name).display()))
        .collect();
    let state = dir.with_extension("state");
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("recent"), listed.concat()).unwrap();
    let window = harness::window(harness::WIDTH, 700.0);
    let mut h = Harness::with_root(dir, PathBuf::new(), window, reversed);
    h.begin();

    h
}

fn recent(h: &Harness) -> (Vec<String>, usize) {
    let view = h.see::<RecentProjects>(&()).unwrap();
    let names = view
        .projects
        .iter()
        .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned());

    (names.collect(), view.selected)
}

/// Файл недавних.
fn listed(h: &Harness) -> Vec<PathBuf> {
    parse(&fs::read(h.state_file("recent")).unwrap_or_default())
}

fn items(h: &Harness) -> Vec<String> {
    let menu = h.see::<OpenMenu>(&()).unwrap();

    menu.items.iter().map(|item| item.text.clone()).collect()
}

/// Убрана последняя строка с выбором - выбор на строке выше; убраны все - на первой. Открытый
/// проект из недавних не убирается.
#[test]
fn last_row_passes_the_pick_up_and_the_open_project_stays() {
    for reversed in [false, true] {
        let mut h = welcomed(&["p1", "p2", "p3"], reversed);
        for key in ["Down", "Down", "Down"] {
            h.key(key);
        }
        assert_eq!(recent(&h).1, 3);
        h.key("Delete");
        h.settle();
        assert_eq!(recent(&h), (vec!["p1".into(), "p2".into()], 2));
        h.key("Delete");
        h.key("Delete");
        h.settle();
        assert_eq!(recent(&h), (vec![], 0));
        assert_eq!(listed(&h), Vec::<PathBuf>::new());
    }
    for reversed in [false, true] {
        let mut h = welcomed(&["p1", "p2"], reversed);
        h.choose_folder(Some(h.path("p1")));
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p1")));
        h.menu_button();
        h.settle();
        assert_eq!(items(&h)[0], "p2", "открытого в меню нет");
        h.key("Delete");
        h.settle();
        h.key("Delete");
        h.settle();
        assert_eq!(listed(&h), [h.path("p1")]);
    }
}

/// Точка крестика строки `text` области `area`: справа от подписи, с подсказкой "убрать".
fn cross(h: &mut Harness, area: &AreaKey, text: &str) -> Point {
    let row = h.label(area, text);
    let place = place_of(&h.exec, area).unwrap();
    let mut at = Point {
        x: place.x + place.width - 2.0,
        y: row.y,
    };
    while at.x > row.x {
        h.exec.move_pointer(at);
        h.settle();
        let tip = h.see::<Tooltip>(&()).cloned().flatten().map(|tip| tip.text);
        if matches!(tip, Some(TooltipText::Button { name, .. }) if name == t(UiText::ForgetRecent))
        {
            return at;
        }
        at.x -= 4.0;
    }

    panic!("крестика у {text} нет")
}

/// Недавний убирается крестиком строки стартового экрана: выбор - на соседней; в меню проекта
/// Delete и крестик оставляют меню открытым, строку "Открыть папку…" не убрать.
#[test]
fn recent_project_is_forgotten_by_the_cross_of_its_row() {
    for reversed in [false, true] {
        let mut h = welcomed(&["p1", "p2", "p3"], reversed);
        h.key("Down");
        h.key("Down");
        let at = cross(&mut h, &WELCOME, "p2");
        h.click_at(at, Button::Left);
        h.settle();
        assert_eq!(recent(&h), (vec!["p1".into(), "p3".into()], 2));
        assert_eq!(
            h.see::<Project>(&()),
            Some(&PathBuf::new()),
            "проект не открыт"
        );
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(listed(&h), [h.path("p1"), h.path("p3")]);
    }
    for reversed in [false, true] {
        let mut h = welcomed(&["p1", "p2", "p3", "p4"], reversed);
        h.choose_folder(Some(h.path("p4")));
        h.key("Enter");
        h.settle();
        h.menu_button();
        h.settle();
        assert_eq!(items(&h)[..3], ["p1", "p2", "p3"]);
        h.key("Down");
        h.key("Delete");
        h.settle();
        assert!(h.popup(AreaId::Menu));
        assert_eq!(items(&h)[..2], ["p1", "p3"]);
        assert_eq!(h.see::<OpenMenu>(&()).unwrap().selected, 1);
        let at = cross(&mut h, &MENU, "p1");
        h.click_at(at, Button::Left);
        h.settle();
        assert!(h.popup(AreaId::Menu));
        assert_eq!(items(&h).len(), 2);
        assert_eq!(listed(&h), [h.path("p4"), h.path("p3")]);
        h.key("Down");
        h.key("Delete");
        h.settle();
        assert_eq!(listed(&h).len(), 2);
    }
}

/// Delete в меню строки стартового экрана убирает проект, как пункт меню: выбор - на соседней,
/// меню закрыто.
#[test]
fn delete_in_the_row_menu_of_the_welcome_forgets_the_project() {
    for reversed in [false, true] {
        let mut h = welcomed(&["p1", "p2", "p3"], reversed);
        let p2 = h.label(&WELCOME, "p2");
        h.click_at(p2, Button::Right);
        h.settle();
        assert!(h.popup(AreaId::Menu));
        h.key("Delete");
        h.settle();
        assert_eq!(recent(&h), (vec!["p1".into(), "p3".into()], 2));
        assert!(!h.popup(AreaId::Menu));
    }
}

/// Смена проекта не меняет ширину панели файлов, и спрятанная показывается той же ширины.
#[test]
fn project_switch_keeps_the_width_of_the_files_panel() {
    in_both_orders(
        &[("a.txt", "а"), ("src/c.txt", "в"), ("lib/d.txt", "г")],
        |h| {
            h.open("a.txt", false);
            let editor = place_of(&h.exec, &EDITOR).unwrap().x;
            let divider = Point {
                x: editor - 3.0,
                y: 200.0,
            };
            h.exec.move_pointer(divider);
            h.exec.press(divider, Button::Left);
            let to = Point { x: 209.0, y: 200.0 };
            h.exec.move_pointer(to);
            h.exec.release(to, Button::Left);
            let panel = |h: &Harness| h.see::<Split>(&()).unwrap().panel;
            assert_eq!(panel(h), 200.0);
            h.exec.set_project(h.path("src"));
            h.settle();
            assert_eq!(panel(h), 200.0);
            h.choose("src/c.txt");
            h.key("Alt+1");
            h.settle();
            assert_eq!(panel(h), 0.0);
            h.exec.set_project(h.path("lib"));
            h.settle();
            assert_eq!(h.see::<Project>(&()), Some(&h.path("lib")));
            assert_eq!(panel(h), 200.0);
        },
    );
}
