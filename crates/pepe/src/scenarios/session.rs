//! Сеанс: запись по сроку и на выходе, окно, недавние, смена проекта с вопросом, аварийная копия.

use std::{fs, path::Path, time::Duration};

use pepe_lib::session::{
    file_view_states::file_view_states,
    projects::{parse, session_name},
    rescue_files,
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{ComponentId, view::Project},
    session::{msg::SessionMsg, view::SAVE_INTERVAL},
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n")];

/// Текст файла каталога состояния; нет его - `None`.
fn state(h: &Harness, name: &str) -> Option<String> {
    fs::read_to_string(h.state_file(name)).ok()
}

/// Файл сеанса проекта `root`.
fn session_of(h: &Harness, root: &Path) -> Option<String> {
    let name = Path::new("sessions").join(session_name(root));

    state(h, name.to_str().unwrap())
}

/// Файл сеанса открытого проекта.
fn session(h: &Harness) -> Option<String> {
    let root = h.see::<Project>(&()).unwrap().clone();

    session_of(h, &root)
}

/// Срок записи после действия прошёл.
fn due(h: &mut Harness) {
    h.advance_and_wake(SAVE_INTERVAL);
    h.settle();
}

/// Другой проект рядом.
fn other(h: &Harness) -> std::path::PathBuf {
    let root = h.path("другой");
    fs::create_dir_all(&root).unwrap();

    root
}

#[test]
fn session_is_written_on_its_deadline_after_an_action() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("Right");
        h.settle();
        h.advance_and_wake(SAVE_INTERVAL - Duration::from_millis(1));
        h.settle();
        assert_eq!(session(h), None, "срок ещё не пришёл");
        h.advance_and_wake(Duration::from_millis(1));
        h.settle();
        let text = session(h).expect("сеанс записан");
        let a = h.path("a.rs").display().to_string();
        assert!(text.contains(&format!("tab {a}\n")), "{text}");
        assert!(text.contains(&format!("shown {a}\n")), "{text}");
        assert_eq!(state(h, "window").as_deref(), Some("800 400"));
    });
}

#[test]
fn idle_window_writes_nothing() {
    in_both_orders(FILES, |h| {
        h.wait(5000);
        h.settle();
        assert_eq!(state(h, "window"), None);
        assert!(h.exec.sleep_until().is_none());
    });
}

#[test]
fn window_that_changed_only_its_size_is_remembered_and_survives_a_crash() {
    in_both_orders(FILES, |h| {
        h.resize(600.0, 300.0);
        due(h);
        assert_eq!(state(h, "window").as_deref(), Some("600 300"));
        for _ in 0..3 {
            h.exec.handle_internal_panic();
        }
        assert!(h.exec.has_crashed());
        assert_eq!(state(h, "window").as_deref(), Some("600 300"));
    });
}

#[test]
fn exit_waits_for_the_write_of_the_session() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.settle();
        h.close_button();
        assert!(!h.exec.should_close(), "запись сеанса ещё идёт");
        assert_eq!(session(h), None);
        h.settle();
        assert!(h.exec.should_close());
        let a = h.path("a.rs").display().to_string();
        assert!(session(h).unwrap().contains(&format!("tab {a}\n")));
    });
}

#[test]
fn project_change_keeps_the_session_of_the_previous_project_under_its_own_name() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.settle();
        let other = other(h);
        h.exec.send(SessionMsg::Open(other.clone()));
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&other));
        assert_eq!(h.tabs(), "!|", "тексты прежнего закрыты");
        let a = h.path("a.rs").display().to_string();
        let kept = session_of(h, &root).expect("сеанс прежнего");
        assert!(kept.contains(&format!("tab {a}\n")), "{kept}");
        due(h);
        let new = session_of(h, &other).unwrap_or_default();
        assert!(!new.contains("a.rs"), "{new}");
        let recent = parse(state(h, "recent").unwrap().as_bytes());
        assert_eq!(recent, [other, root]);
    });
}

#[test]
fn project_does_not_change_without_the_answer_about_the_edits() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.key("x");
        h.exec.send(SessionMsg::Open(other(h)));
        h.settle();
        assert!(h.title().is_some(), "вопрос о правках");
        h.key("Esc");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.text("a.rs"), "xalpha\n");
        // "Не сохранять" - проект другой, правки брошены.
        h.exec.send(SessionMsg::Open(other(h)));
        h.settle();
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&other(h)));
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
    });
}

#[test]
fn panic_of_unsaved_changes_keeps_the_project() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.key("x");
        h.exec.send(SessionMsg::Open(other(h)));
        h.settle();
        h.exec.panic_component(ComponentId::UnsavedChanges);
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Аварийная копия файла `name` проекта сценария.
fn rescue(h: &Harness, name: &str, text: &str) {
    let root = h.see::<Project>(&()).unwrap();
    let dir = h.state_file("recovery").join(session_name(root));
    rescue_files::write(&dir, &h.path(name), text).unwrap();
}

/// Окно с найденной аварийной копией `правка` для `a.rs`.
fn rescued(reversed: bool) -> Harness {
    let mut h = Harness::not_started(FILES, reversed);
    let root = h.see::<Project>(&()).unwrap().clone();
    let dir = h.state_file("recovery").join(session_name(&root));
    rescue_files::write(&dir, &h.path("a.rs"), "правка\n").unwrap();
    h.begin();

    h
}

#[test]
fn rescued_text_is_asked_about_and_restored() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        assert!(h.title().is_some(), "вопрос о спасённом");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "правка\n");
        assert!(h.dirty("a.rs"));
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
        assert_eq!(h.rescued("a.rs").as_deref(), Some("правка\n"), "до записи");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued("a.rs"), None, "записан - забыт");
        h.check();
    }
}

#[test]
fn rescued_text_restored_into_an_open_text_replaces_it() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        rescue(h, "a.rs", "правка\n");
        let root = h.see::<Project>(&()).unwrap().clone();
        let answer = crate::exec::work::Answer::Fresh(rescue_files::read(
            &h.state_file("recovery").join(session_name(&root)),
        ));
        h.exec.send(SessionMsg::Rescued { root, answer });
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "правка\n");
        assert!(h.dirty("a.rs"));
    });
}

#[test]
fn discarded_rescue_is_forgotten() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(h.rescued("a.rs"), None);
        assert_eq!(h.text("a.rs"), "<закрыт>");
    }
}

#[test]
fn rescued_is_retained_while_the_question_is_not_answered() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        h.exec.panic_component(ComponentId::Popup);
        h.settle();
        assert_eq!(h.rescued("a.rs").as_deref(), Some("правка\n"));
    }
}

#[test]
fn places_of_closed_files_are_remembered_in_the_session() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("End");
        h.close("a.rs");
        h.settle();
        due(h);
        let text = session(h).unwrap();
        let kept = file_view_states(text.as_bytes());
        assert_eq!(kept.len(), 1, "{text}");
        assert_eq!(kept[0].0, h.path("a.rs"));
        assert_eq!(kept[0].1.carets[0].position.column, 5);
    });
}

#[test]
fn closed_places_of_the_previous_project_are_not_its_successors() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("End");
        h.settle();
        let other = other(h);
        h.exec.send(SessionMsg::Open(other.clone()));
        h.settle();
        h.key("F9");
        due(h);
        let new = session_of(h, &other).unwrap_or_default();
        assert!(!new.contains("place"), "{new}");
    });
}

#[test]
fn session_of_the_previous_root_read_late_is_dropped() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        let name = Path::new("sessions").join(session_name(&root));
        let file = h.state_file(name.to_str().unwrap());
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let a = h.path("a.rs").display().to_string();
        fs::write(&file, format!("place 0.0-0.3;0.0;0;0; {a}\n")).unwrap();
        let other = other(h);
        let file_view_states = file_view_states(&fs::read(&file).unwrap());
        let answer =
            crate::exec::work::Answer::Fresh(Box::new(crate::session::msg::SavedSession {
                file_view_states,
                ..Default::default()
            }));
        // Сеанс нового корня ещё не прочитан, а прежний дочитан.
        h.exec.send(SessionMsg::Open(other));
        h.exec.send(SessionMsg::Read { root, answer });
        h.settle();
        h.key("F9");
        due(h);
        let kept = session(h).expect("сеанс нового корня прочитан и записан");
        assert!(!kept.contains("place"), "{kept}");
    });
}

#[test]
fn write_of_the_session_survives_a_panic_of_its_owner() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.settle();
        h.key("F9");
        h.advance_clock(Duration::from_secs(2));
        h.exec.wake();
        h.exec.panic_component(ComponentId::Session);
        h.settle();
        assert!(session(h).is_some());
    });
}

#[test]
fn panicked_write_of_the_state_leaves_the_editor_whole() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.make_state_panic(false, true);
        h.key("Right");
        due(h);
        assert_eq!(session(h), None);
        h.make_state_panic(false, false);
        h.key("Right");
        due(h);
        assert!(session(h).is_some());
        h.check();
    });
}

#[test]
fn panicked_read_of_the_session_reads_an_empty_one() {
    for reversed in [false, true] {
        let mut h = Harness::not_started(FILES, reversed);
        h.make_state_panic(true, false);
        h.begin();
        h.make_state_panic(false, false);
        h.exec.send(crate::texts::msg::TextsMsg::Open {
            path: h.path("a.rs"),
            at: None,
            how: crate::texts::msg::OpenParams {
                show: true,
                ..Default::default()
            },
        });
        h.key("Right");
        due(&mut h);
        assert!(session(&h).is_some(), "сеанс пишется поверх");
    }
}

/// Окно проекта `files`, у которого есть файл сеанса `text` (`<проект>` - корень).
fn resumed(files: &[(&str, &str)], text: &str, reversed: bool) -> Harness {
    let mut h = Harness::not_started(files, reversed);
    let root = h.see::<Project>(&()).unwrap().clone();
    let text = text.replace("<проект>", root.to_str().unwrap());
    let file = h.state_file("sessions").join(session_name(&root));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
    h.begin();

    h
}

const PROJECT: &[(&str, &str)] = &[
    ("a.rs", "alpha\n"),
    ("b.rs", "beta\n"),
    ("c.rs", "строка 1\nстрока 2\nстрока 3\n"),
    ("sub/d.rs", "delta\n"),
    ("w.txt", "\u{0}"),
];

/// Записанный сеанс: каталог, две панели, доля, спрятанная панель файлов, кодировка,
/// перенос, место и файл, которого уже нет.
const MAIN: &str = "dir <проект>/sub
tab <проект>/a.rs
tab <проект>/c.rs
tab <проект>/нет.rs
side <проект>/b.rs
shown <проект>/c.rs
other <проект>/b.rs
share 0.3
hidden
place 2.3-2.3;1.0;0;0; <проект>/c.rs
encoding windows-1251 <проект>/a.rs
wrap on <проект>/c.rs
";

/// Окно просмотра ветки сеанс проекта не читает и не пишет; размер окна пишется.
#[test]
fn review_window_neither_reads_nor_writes_the_session() {
    for reversed in [false, true] {
        let mut h = Harness::not_started(PROJECT, reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let text = MAIN.replace("<проект>", root.to_str().unwrap());
        let file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &text).unwrap();
        h.begin_review();
        h.settle();
        assert_eq!(h.tabs(), "!|", "сеанс не прочитан");
        h.open("a.rs", false);
        h.key("Right");
        due(&mut h);
        assert_eq!(fs::read_to_string(&file).unwrap(), text, "сеанс не записан");
        assert_eq!(state(&h, "window").as_deref(), Some("800 400"));
        // Другой проект в окне просмотра - и после сброса `Session` его сеанс не читается.
        h.exec.panic_component(ComponentId::Session);
        h.settle();
        let other = other(&h);
        fs::write(other.join("x.rs"), "x\n").unwrap();
        let theirs = format!(
            "tab {}\nshown {}\n",
            other.join("x.rs").display(),
            other.join("x.rs").display()
        );
        let file = h.state_file("sessions").join(session_name(&other));
        fs::write(&file, &theirs).unwrap();
        h.exec
            .send(crate::session::msg::SessionMsg::Open(other.clone()));
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&other));
        assert_eq!(h.tabs(), "!|", "сеанс другого проекта не прочитан");
        h.check();
    }
}

/// Меню проекта без точки нажатия - у левого края окна под заголовком (точка 0).
#[test]
fn project_menu_without_a_point_stands_at_the_left_edge() {
    in_both_orders(FILES, |h| {
        let cause = crate::exec::view::OpenCause {
            action: crate::exec::input::Action::MainMenu,
            spot: crate::exec::input::HitSpot::Keyboard,
        };
        h.exec.send(crate::session::msg::SessionMsg::Menu {
            origin: cause,
            at: None,
        });
        h.settle();
        let menu = crate::exec::view::AreaKey {
            component: ComponentId::Popup,
            area: crate::exec::view::AreaId::Menu,
        };
        let menu = crate::exec::place_of(&h.exec, &menu).expect("меню");
        let head = crate::layout::view::project_menu_point(&h.exec.views()).unwrap();
        assert!(head.x > 0.0, "кнопка проекта не у края: {head:?}");
        assert_eq!(menu.y, head.y, "под заголовком");
        assert!(
            menu.x < head.x,
            "у левого края окна, а не у кнопки: {menu:?} {head:?}"
        );
    });
}

#[test]
fn session_written_by_main_is_read() {
    for reversed in [false, true] {
        let mut h = resumed(PROJECT, MAIN, reversed);
        h.settle();
        assert_eq!(h.tabs(), "!a.rs *c.rs|*b.rs");
        let split = h.see::<crate::layout::view::Split>(&()).unwrap();
        assert_eq!((split.panel, split.left_share), (0.0, 0.3));
        let c = h.path("c.rs");
        let caret = h.see::<crate::texts::view::Caret>(&c).unwrap().position;
        assert_eq!((caret.line, caret.column), (2, 3));
        assert_eq!(
            h.see::<crate::texts::view::Text>(&c).unwrap().wraps,
            Some(true)
        );
        let a = h.see::<crate::texts::view::Text>(&h.path("a.rs")).unwrap();
        assert_eq!(a.snapshot.encoding().name(), "windows-1251");
        let open = h.see::<crate::files::view::ExpandedFolders>(&()).unwrap();
        assert!(open.contains(&h.path("sub")), "{open:?}");
        h.check();
    }
}

#[test]
fn shown_file_of_the_session_is_read_first() {
    for reversed in [false, true] {
        let text = "tab <проект>/a.rs\ntab <проект>/b.rs\ntab <проект>/c.rs\nshown <проект>/c.rs\n";
        let mut h = resumed(PROJECT, text, reversed);
        h.settle();
        let read = h.read_files();
        assert_eq!(read.first(), Some(&h.path("c.rs")), "{read:?}");
        assert_eq!(h.tabs(), "!a.rs b.rs *c.rs|");
    }
}

#[test]
fn session_read_into_an_open_window_keeps_its_layout() {
    for reversed in [false, true] {
        let mut h = Harness::not_started(PROJECT, reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let a = h.path("a.rs").display().to_string();
        let b = h.path("b.rs").display().to_string();
        fs::write(file, format!("tab {a}\nside {b}\nshown {a}\nshare 0.2\n")).unwrap();
        h.exec.start();
        h.open("c.rs", false);
        h.settle();
        assert_eq!(h.tabs(), "!a.rs b.rs *c.rs|");
        let split = h.see::<crate::layout::view::Split>(&()).unwrap();
        assert_ne!(split.left_share, 0.2);
    }
}

#[test]
fn written_session_is_read_back_the_same() {
    for reversed in [false, true] {
        let mut h = Harness::new(PROJECT, reversed);
        h.open("a.rs", false);
        h.open("c.rs", false);
        h.open("b.rs", true);
        h.click(&h.text_area("c.rs"), 1, 2);
        h.key("Alt+Z");
        h.close_button();
        h.settle();
        assert!(h.exec.should_close());
        let text = session(&h).unwrap();
        let dir = h.path("");
        let mut again = Harness::with_project(
            dir.components().collect(),
            super::harness::window(super::harness::WIDTH, super::harness::HEIGHT),
            reversed,
        );
        again.begin();
        assert_eq!(again.tabs(), h.tabs(), "{text}");
        let c = again.path("c.rs");
        let caret = again.see::<crate::texts::view::Caret>(&c).unwrap().position;
        assert_eq!(caret.line, 1, "{text}");
        let wraps = again.see::<crate::texts::view::Text>(&c).unwrap().wraps;
        assert_eq!(wraps, h.see::<crate::texts::view::Text>(&c).unwrap().wraps);
        again.close_button();
        again.settle();
        assert_eq!(session(&again).unwrap(), text, "записанное тем же текстом");
    }
}

#[test]
fn place_of_a_closed_file_comes_back_when_it_is_opened() {
    in_both_orders(PROJECT, |h| {
        h.open("c.rs", false);
        h.key("Down");
        h.key("Down");
        h.key("End");
        h.close("c.rs");
        h.settle();
        h.open("c.rs", false);
        let c = h.path("c.rs");
        let caret = h.see::<crate::texts::view::Caret>(&c).unwrap().position;
        assert_eq!((caret.line, caret.column), (2, 8));
        // Цель перехода важнее места.
        h.close("c.rs");
        h.settle();
        let (path, at) = (c.clone(), Some((1, 0).into()));
        let how = crate::texts::msg::OpenParams {
            show: true,
            ..Default::default()
        };
        h.exec
            .send(crate::texts::msg::TextsMsg::Open { path, at, how });
        h.settle();
        let caret = h.see::<crate::texts::view::Caret>(&c).unwrap().position;
        assert_eq!((caret.line, caret.column), (1, 0));
    });
}

/// Окно без проекта с недавними `p2`, исчезнувшим и `p1`.
fn welcomed(reversed: bool) -> Harness {
    let files = [("p1/a.rs", "alpha\n"), ("p2/b.rs", "beta\n")];
    let dir = Harness::folder(&files);
    let listed = ["p2", "нет", "p1"].map(|name| format!("{}\n", dir.join(name).display()));
    let state = dir.with_extension("state");
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("recent"), listed.concat()).unwrap();
    let window = super::harness::window(super::harness::WIDTH, 700.0);
    let mut h = Harness::with_root(dir, std::path::PathBuf::new(), window, reversed);
    h.begin();

    h
}

fn recent(h: &Harness) -> (Vec<String>, usize) {
    let view = h.see::<crate::session::view::RecentProjects>(&()).unwrap();
    let names = view
        .projects
        .iter()
        .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned());

    (names.collect(), view.selected)
}

const WELCOME: crate::exec::view::AreaKey = crate::session::view::WELCOME;

#[test]
fn welcome_lists_the_recent_projects_that_are_there_and_takes_the_keys() {
    for reversed in [false, true] {
        let h = welcomed(reversed);
        assert!(h.visible(&WELCOME));
        assert_eq!(h.focus(), WELCOME);
        assert_eq!(recent(&h), (vec!["p2".into(), "p1".into()], 0));
        assert!(h.rows(&WELCOME).iter().any(|(_, text)| text == "p2"));
    }
}

#[test]
fn welcome_keys_pick_open_and_forget() {
    for reversed in [false, true] {
        let mut h = welcomed(reversed);
        for key in ["Down", "Down", "Down"] {
            h.key(key);
        }
        assert_eq!(recent(&h).1, 2, "упирается в последнюю");
        h.key("Up");
        h.key("Delete");
        h.settle();
        assert_eq!(recent(&h), (vec!["p1".into()], 1));
        let listed = parse(state(&h, "recent").unwrap().as_bytes());
        assert_eq!(listed, [h.path("нет"), h.path("p1")]);
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p1")));
        assert!(!h.visible(&WELCOME));
        let listed = parse(state(&h, "recent").unwrap().as_bytes());
        assert_eq!(listed[0], h.path("p1"));
    }
}

#[test]
fn held_delete_forgets_one_project() {
    for reversed in [false, true] {
        let mut h = welcomed(reversed);
        h.key("Down");
        h.key("Delete");
        h.repeat("Delete");
        h.settle();
        assert_eq!(recent(&h).0, ["p1"]);
    }
}

#[test]
fn welcome_rows_are_pressed_and_forgotten_by_the_pointer() {
    for reversed in [false, true] {
        let mut h = welcomed(reversed);
        let p1 = h.label(&WELCOME, "p1");
        h.click_at(p1, crate::exec::input::Button::Right);
        h.settle();
        assert_eq!(recent(&h).1, 2, "правая кнопка выбирает строку");
        h.key("Enter");
        h.settle();
        assert_eq!(recent(&h).0, ["p2"], "пункт меню убирает проект");
        let p2 = h.label(&WELCOME, "p2");
        h.click_at(p2, crate::exec::input::Button::Left);
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p2")));
    }
}

#[test]
fn selected_folder_opens_here_without_a_project_and_in_a_new_window_with_one() {
    for reversed in [false, true] {
        let mut h = welcomed(reversed);
        h.choose_folder(Some(h.path("p2")));
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p2")));
        assert!(h.launched().is_empty());
        h.choose_folder(Some(h.path("p1")));
        h.key("Ctrl+O");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p2")));
        assert_eq!(h.launched(), [h.path("p1")]);
        h.choose_folder(None);
        h.key("Ctrl+O");
        h.settle();
        assert!(h.launched().is_empty(), "передумал - ничего");
    }
}

#[test]
fn second_folder_choice_waits_for_the_first() {
    for reversed in [false, true] {
        let mut h = welcomed(reversed);
        h.key("Ctrl+O");
        let indicators = |h: &Harness| {
            let working = h.see::<crate::exec::view::WorkIndicators>(&()).unwrap();
            let choosing = working.iter().filter(|(indicator, _)| {
                *indicator == crate::registry::WorkIndicator::ChoosingFolder
            });

            choosing.count()
        };
        assert_eq!(indicators(&h), 1);
        let first = h.run_works();
        assert_eq!(first.len(), 1);
        h.key("Ctrl+O");
        assert!(
            h.run_works().is_empty(),
            "второго окошка, пока открыто первое, нет"
        );
        h.finish(first);
        h.settle();
        assert_eq!(indicators(&h), 0);
    }
}

#[test]
fn project_menu_opens_a_recent_project_and_forgets_one() {
    for reversed in [false, true] {
        let mut h = welcomed(reversed);
        h.choose_folder(Some(h.path("p1")));
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p1")));
        h.menu_button();
        h.settle();
        let items = |h: &Harness| {
            let menu = h.see::<crate::popup::view::OpenMenu>(&()).unwrap();

            menu.items
                .iter()
                .map(|item| item.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(items(&h).first().map(String::as_str), Some("p2"));
        assert_eq!(items(&h).len(), 2);
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p2")));
        h.menu_button();
        h.settle();
        assert_eq!(items(&h).first().map(String::as_str), Some("p1"));
        h.key("Delete");
        h.settle();
        assert_eq!(items(&h).len(), 1, "меню - с новыми строками");
        assert_eq!(recent(&h).0, ["p2"]);
        h.key("Esc");
        h.menu_button();
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.launched(), [h.path("p1")], "открыть папку - в новом окне");
    }
}

#[test]
fn welcome_survives_its_panics() {
    use crate::exec::ComponentCall;
    for at in [
        ComponentCall::Input,
        ComponentCall::HitTest,
        ComponentCall::Paint,
        ComponentCall::ComputeView,
    ] {
        for reversed in [false, true] {
            let mut h = welcomed(reversed);
            h.key("Down");
            h.panic_at(ComponentId::Session, at, 0);
            let p1 = h.label(&WELCOME, "p1");
            h.exec.move_pointer(p1);
            h.key("Down");
            h.settle();
            h.assert_panicked();
            h.check();
            assert!(h.visible(&WELCOME), "{at:?}");
            assert_eq!(recent(&h).0, ["p2", "p1"], "{at:?}");
            h.key("Down");
            h.key("Enter");
            h.settle();
            assert!(
                h.see::<Project>(&())
                    .is_some_and(|root| !root.as_os_str().is_empty())
            );
        }
    }
}

#[test]
fn rescued_stays_when_the_write_fails() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        h.key("Enter");
        h.settle();
        h.no_writes(true);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued("a.rs").as_deref(), Some("правка\n"));
        h.no_writes(false);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued("a.rs"), None);
    }
}

#[test]
fn session_is_not_written_over_before_it_is_read() {
    for reversed in [false, true] {
        let text = "tab <проект>/a.rs\nshown <проект>/a.rs\n";
        let mut h = Harness::not_started(PROJECT, reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let text = text.replace("<проект>", root.to_str().unwrap());
        fs::write(&file, &text).unwrap();
        h.exec.start();
        h.key("Right");
        h.advance_clock(Duration::from_secs(3));
        h.exec.wake();
        // Чтение ещё не исполнено, а срок записи пришёл: пишется только окно.
        let works = h.run_works();
        h.finish(works);
        h.settle();
        assert!(fs::read_to_string(&file).unwrap().contains("tab "));
    }
}

#[test]
fn places_survive_a_panic_of_the_session() {
    in_both_orders(PROJECT, |h| {
        h.open("c.rs", false);
        h.key("Down");
        h.close("c.rs");
        h.settle();
        h.exec.panic_component(ComponentId::Session);
        h.settle();
        h.open("c.rs", false);
        let c = h.path("c.rs");
        let caret = h.see::<crate::texts::view::Caret>(&c).unwrap().position;
        assert_eq!(caret.line, 1);
    });
}

/// Аварийная копия после записи файла: забывание прежней копии, которое эта запись поставила
/// в очередь работ записи, не стирает копию, сделанную позже.
#[test]
fn rescue_after_a_save_outlives_the_forget_of_that_save() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        h.key("Enter");
        h.settle();
        h.key("Ctrl+S");
        // Запись исполнена и доставлена; забывание аварийной копии ещё в очереди работ.
        let works = h.run_works();
        h.finish(works);
        assert!(!h.dirty("a.rs"));
        assert_eq!(h.rescued("a.rs").as_deref(), Some("правка\n"));
        h.key("x");
        let text = h.text("a.rs");
        for _ in 0..3 {
            h.exec.handle_internal_panic();
        }
        assert!(h.exec.has_crashed());
        assert_eq!(h.rescued("a.rs").as_deref(), Some(text.as_str()), "спасено");
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(
            h.rescued("a.rs").as_deref(),
            Some(text.as_str()),
            "и не забыто"
        );
    }
}

/// Аварийная копия после ответа "Отбросить": забывание отброшенного не стирает правки,
/// попавшие в аварийную копию позже.
#[test]
fn rescue_after_a_discard_outlives_the_forget_of_the_discarded() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.settle();
        rescue(h, "b.rs", "правка\n");
        let root = h.see::<Project>(&()).unwrap().clone();
        let answer = crate::exec::work::Answer::Fresh(rescue_files::read(
            &h.state_file("recovery").join(session_name(&root)),
        ));
        h.exec.send(SessionMsg::Rescued { root, answer });
        h.settle();
        h.key("Left");
        h.key("Enter");
        for _ in 0..3 {
            h.exec.handle_internal_panic();
        }
        assert_eq!(h.rescued("a.rs").as_deref(), Some("xalpha\n"), "спасено");
        h.settle();
        assert_eq!(
            h.rescued("a.rs").as_deref(),
            Some("xalpha\n"),
            "и не забыто"
        );
        assert_eq!(h.rescued("b.rs"), None, "отброшенное забыто");
    });
}

/// Вопрос об аварийной копии отменён сбросом окошка, файл правлен с диска и записан: копию не
/// восстанавливали, запись её не содержит.
#[test]
fn rescue_not_restored_outlives_a_write_of_the_file() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        h.exec.panic_component(ComponentId::Popup);
        h.settle();
        assert_eq!(h.title(), None);
        assert_eq!(h.text("a.rs"), "<закрыт>");
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.rescued("a.rs").as_deref(), Some("правка\n"));
    }
}

/// Под вопросом о смене проекта сочетания не правят текст: правки, о которых не спросили, под
/// ним не появляются.
#[test]
fn shortcuts_under_the_leave_question_do_not_edit() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.key("x");
        h.open("b.rs", false);
        h.key("y");
        h.key("Ctrl+Z");
        h.settle();
        assert!(!h.dirty("b.rs"));
        h.copy_from_outside("вставка ");
        h.exec.send(SessionMsg::Open(other(h)));
        h.settle();
        for combo in [
            "Ctrl+V",
            "Ctrl+X",
            "Ctrl+D",
            "Ctrl+Y",
            "Alt+Up",
            "Ctrl+Shift+K",
        ] {
            h.key(combo);
            h.settle();
            assert!(h.title().is_some(), "{combo}: вопрос о правках стоит");
            assert_eq!(h.text("b.rs"), "beta\n", "{combo}");
        }
        h.key("Esc");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Правки файла, открытого без проекта, из аварийной копии предлагаются в окне без проекта.
#[test]
fn rescue_without_a_project_is_asked_about_again() {
    for reversed in [false, true] {
        let dir = Harness::folder(FILES);
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let open = |h: &mut Harness| {
            h.exec.send(crate::texts::msg::TextsMsg::Open {
                path: h.path("a.rs"),
                at: None,
                how: crate::texts::msg::OpenParams {
                    show: true,
                    ..Default::default()
                },
            });
            h.settle();
        };
        let mut h = Harness::with_root(dir.clone(), std::path::PathBuf::new(), window, reversed);
        h.begin();
        open(&mut h);
        h.key("x");
        for _ in 0..3 {
            h.exec.handle_internal_panic();
        }
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.rescued("a.rs").as_deref(), Some("xalpha\n"), "спасено");
        let mut again = Harness::with_root(dir, std::path::PathBuf::new(), window, reversed);
        again.begin();
        assert!(again.title().is_some(), "вопрос о спасённом");
    }
}

/// Аварийная копия окна без проекта восстанавливается на стартовом экране и забывается записью;
/// в окне проекта о ней не спрашивают.
#[test]
fn rescue_without_a_project_is_restored_and_forgotten_by_its_write() {
    for reversed in [false, true] {
        let dir = Harness::folder(FILES);
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let mut project = Harness::with_project(dir.clone(), window, reversed);
        let lost = project.path("a.rs");
        let loose = project.state_file("recovery").join("no-project");
        rescue_files::write(&loose, &lost, "правка\n").unwrap();
        project.begin();
        assert_eq!(project.title(), None, "у проекта - не его спасённое");
        let mut h = Harness::with_root(dir, std::path::PathBuf::new(), window, reversed);
        h.begin();
        assert!(h.title().is_some(), "вопрос о спасённом");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "правка\n");
        assert!(h.dirty("a.rs"));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "правка\n");
        assert_eq!(h.rescued("a.rs"), None, "записан - забыт");
    }
}

/// Паника `Session` в любом месте восстановления прочитанного сеанса: вкладки прошлого сеанса либо
/// открыты, либо остались в его файле - запись по сроку не затирает их пустым сеансом.
#[test]
fn panic_while_the_session_is_handed_out_keeps_its_tabs() {
    use crate::exec::{
        ComponentCall,
        panic_injection::{self, InjectedPanic},
    };
    let text = "tab <проект>/a.rs\nshown <проект>/a.rs\n";
    for reversed in [false, true] {
        for call in 0..6 {
            for step in 0..12 {
                let mut h = Harness::not_started(PROJECT, reversed);
                let root = h.see::<Project>(&()).unwrap().clone();
                let file = h.state_file("sessions").join(session_name(&root));
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, text.replace("<проект>", root.to_str().unwrap())).unwrap();
                panic_injection::inject(Some(InjectedPanic {
                    component: ComponentId::Session,
                    method: ComponentCall::Handle,
                    call_number: call,
                    checkpoint: step,
                    times: 1,
                }));
                h.begin();
                let blown = panic_injection::pending().is_none();
                panic_injection::inject(None);
                h.key("F9");
                due(&mut h);
                let open = h.tabs().contains("a.rs");
                let kept = fs::read_to_string(&file).unwrap().contains("tab ");
                assert!(
                    open || kept,
                    "вызов {call}, шаг {step}, паника {blown}: {} / {}",
                    h.tabs(),
                    fs::read_to_string(&file).unwrap()
                );
            }
        }
    }
}

/// Паника `Session` в любом месте восстановления прочитанного сеанса или до неё: сеанс читается снова,
/// его вкладки открыты.
#[test]
fn panic_while_the_session_is_handed_out_opens_its_tabs_after_all() {
    use crate::exec::{
        ComponentCall,
        panic_injection::{self, InjectedPanic},
    };
    let text = "tab <проект>/a.rs\nshown <проект>/a.rs\n";
    for reversed in [false, true] {
        for call in 0..6 {
            for step in 0..12 {
                let mut h = Harness::not_started(PROJECT, reversed);
                let root = h.see::<Project>(&()).unwrap().clone();
                let file = h.state_file("sessions").join(session_name(&root));
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, text.replace("<проект>", root.to_str().unwrap())).unwrap();
                panic_injection::inject(Some(InjectedPanic {
                    component: ComponentId::Session,
                    method: ComponentCall::Handle,
                    call_number: call,
                    checkpoint: step,
                    times: 1,
                }));
                h.begin();
                panic_injection::inject(None);
                h.settle();
                assert!(
                    h.tabs().contains("a.rs"),
                    "вызов {call}, шаг {step}: {}",
                    h.tabs()
                );
            }
        }
    }
}

/// Второе окно того же проекта записывает файл, для которого первое сделало аварийную копию:
/// копия первого не забыта, пока о ней не спросили.
#[test]
fn write_in_a_second_window_keeps_the_rescue_of_the_first() {
    for reversed in [false, true] {
        let dir = Harness::folder(FILES);
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let mut second = Harness::with_project(dir.clone(), window, reversed);
        second.begin();
        second.open("a.rs", false);
        second.settle();
        let mut first = Harness::with_project(dir.clone(), window, reversed);
        first.begin();
        first.open("a.rs", false);
        first.key("x");
        for _ in 0..3 {
            first.exec.handle_internal_panic();
        }
        first.settle();
        assert!(first.exec.should_close());
        assert_eq!(first.rescued("a.rs").as_deref(), Some("xalpha\n"));
        second.key("y");
        second.key("Ctrl+S");
        second.settle();
        assert_eq!(second.on_disk("a.rs"), "yalpha\n");
        assert_eq!(second.rescued("a.rs").as_deref(), Some("xalpha\n"));
    }
}

/// Туда и сразу обратно: сеанс проекта читается после того, как записан при уходе из него.
#[test]
fn project_left_and_reopened_at_once_reads_its_saved_session() {
    for reversed in [false, true] {
        let mut h = Harness::new(FILES, reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.settle();
        h.exec.send(SessionMsg::Open(other(&h)));
        h.exec.send(SessionMsg::Open(root.clone()));
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert!(h.tabs().contains("a.rs"), "{}", h.tabs());
    }
}

/// Паника `Session` в любом месте записи по сроку: записанным не считается то, что не ушло в
/// очередь работ записи, - сеанс с открытой вкладкой записан на выходе.
#[test]
fn panic_while_the_session_is_saved_does_not_count_it_written() {
    use crate::exec::{
        ComponentCall,
        panic_injection::{self, InjectedPanic},
    };
    for reversed in [false, true] {
        for step in 0..12 {
            let mut h = Harness::new(FILES, reversed);
            let root = h.see::<Project>(&()).unwrap().clone();
            h.open("a.rs", false);
            h.settle();
            h.key("F9");
            panic_injection::inject(Some(InjectedPanic {
                component: ComponentId::Session,
                method: ComponentCall::Deadline,
                call_number: 0,
                checkpoint: step,
                times: 1,
            }));
            due(&mut h);
            let blown = panic_injection::pending().is_none();
            panic_injection::inject(None);
            h.close_button();
            h.settle();
            assert!(h.exec.should_close());
            let a = h.path("a.rs").display().to_string();
            let kept = session_of(&h, &root).unwrap_or_default();
            assert!(
                kept.contains(&format!("tab {a}\n")),
                "шаг {step}, паника {blown}: {kept:?}"
            );
        }
    }
}

/// Паника `Session` в любом месте записи по сроку: не ушедшая запись повторяется по следующему
/// сроку, без выхода и новых действий.
#[test]
fn panic_while_the_session_is_saved_writes_it_on_the_next_deadline() {
    use crate::exec::{
        ComponentCall,
        panic_injection::{self, InjectedPanic},
    };
    for reversed in [false, true] {
        for step in 0..12 {
            let mut h = Harness::new(FILES, reversed);
            h.open("a.rs", false);
            h.settle();
            h.key("F9");
            panic_injection::inject(Some(InjectedPanic {
                component: ComponentId::Session,
                method: ComponentCall::Deadline,
                call_number: 0,
                checkpoint: step,
                times: 1,
            }));
            due(&mut h);
            panic_injection::inject(None);
            due(&mut h);
            let a = h.path("a.rs").display().to_string();
            let kept = session(&h).unwrap_or_default();
            assert!(kept.contains(&format!("tab {a}\n")), "шаг {step}: {kept:?}");
        }
    }
}

/// Поиск аварийных копий прежнего проекта кончился после смены: в новом о них не спрашивают.
#[test]
fn rescue_of_the_previous_project_found_late_is_not_asked_about() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        rescue(h, "a.rs", "правка\n");
        let found = rescue_files::read(&h.state_file("recovery").join(session_name(&root)));
        h.exec.send(SessionMsg::Open(other(h)));
        h.settle();
        let answer = crate::exec::work::Answer::Fresh(found);
        h.exec.send(SessionMsg::Rescued { root, answer });
        h.settle();
        assert_eq!(h.title(), None);
    });
}

/// Записан один восстановленный файл: забыта аварийная копия только его.
#[test]
fn write_of_one_restored_file_keeps_the_rescue_of_another() {
    for reversed in [false, true] {
        let mut h = Harness::not_started(FILES, reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let dir = h.state_file("recovery").join(session_name(&root));
        rescue_files::write(&dir, &h.path("a.rs"), "правка а\n").unwrap();
        rescue_files::write(&dir, &h.path("b.rs"), "правка б\n").unwrap();
        h.begin();
        h.key("Enter");
        h.settle();
        h.open("a.rs", false);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "правка а\n");
        assert_eq!(h.rescued("a.rs"), None);
        assert_eq!(h.rescued("b.rs").as_deref(), Some("правка б\n"));
    }
}

/// Текст правлен, пока шла запись: записанное его не содержит, аварийная копия остаётся.
#[test]
fn rescue_stays_when_the_text_is_edited_during_its_write() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        h.key("Enter");
        h.settle();
        h.key("Ctrl+S");
        let works = h.run_works();
        h.key("x");
        h.finish(works);
        h.settle();
        assert!(h.dirty("a.rs"));
        assert_eq!(h.rescued("a.rs").as_deref(), Some("правка\n"));
    }
}

/// Восстановленный текст правлен и записан, в том числе после паники `Session`: аварийная копия
/// забыта, хоть записанное с ней и не совпадает.
#[test]
fn restored_rescue_edited_before_its_write_is_forgotten() {
    for reversed in [false, true] {
        for fall in [false, true] {
            let mut h = rescued(reversed);
            h.key("Enter");
            h.settle();
            // Паника переписывает аварийную копию нынешним текстом: правка - после неё.
            if fall {
                h.exec.panic_component(ComponentId::Session);
                h.settle();
            }
            h.key("x");
            h.key("Ctrl+S");
            h.settle();
            assert_eq!(h.on_disk("a.rs"), "xправка\n");
            assert_eq!(h.rescued("a.rs"), None, "паника {fall}");
        }
    }
}

/// Текст правлен, пока шла запись, и попал в аварийную копию при панике до её итога:
/// копия с правкой остаётся.
#[test]
fn rescue_of_the_edit_made_during_the_write_stays() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        h.key("Enter");
        h.settle();
        h.key("Ctrl+S");
        let works = h.run_works();
        h.key("x");
        let text = h.text("a.rs");
        h.exec.handle_internal_panic();
        h.finish(works);
        h.settle();
        assert!(h.dirty("a.rs"));
        assert_eq!(h.rescued("a.rs").as_deref(), Some(text.as_str()));
    }
}

/// Сеанс раздаётся один раз: повторный ответ чтения его вкладок не открывает.
#[test]
fn second_answer_of_the_session_read_is_dropped() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        let answer =
            crate::exec::work::Answer::Fresh(Box::new(crate::session::msg::SavedSession {
                tabs: vec![h.path("b.rs")],
                ..Default::default()
            }));
        h.exec.send(SessionMsg::Read { root, answer });
        h.settle();
        assert_eq!(h.tabs(), "!|");
    });
}

/// Спрятанная панель файлов, доля двух панелей и кодировка текста - в записанном сеансе.
#[test]
fn hidden_panel_share_and_encoding_are_written() {
    for reversed in [false, true] {
        let text = "tab <проект>/a.rs\nside <проект>/b.rs\nshown <проект>/a.rs\n\
                    other <проект>/b.rs\nshare 0.3\nencoding windows-1251 <проект>/a.rs\n";
        let mut h = resumed(PROJECT, text, reversed);
        h.settle();
        h.key("Alt+1");
        h.key("Alt+1");
        h.settle();
        assert_eq!(h.see::<crate::layout::view::Split>(&()).unwrap().panel, 0.0);
        due(&mut h);
        let kept = session(&h).unwrap();
        let a = h.path("a.rs").display().to_string();
        assert!(kept.contains("\nhidden\n"), "{kept}");
        assert!(kept.contains("\nshare 0.3\n"), "{kept}");
        assert!(
            kept.contains(&format!("\nencoding windows-1251 {a}\n")),
            "{kept}"
        );
    }
}
