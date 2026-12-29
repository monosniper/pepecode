//! Сценарии сеанса: когда он записан и как восстановлен, размер окна, недавние проекты и стартовый
//! экран, смена проекта с вопросом о правках, аварийная копия.

use std::{fs, path::Path, time::Duration};

use pepe_lib::{
    infra::util::MAX_STATE_FILE_SIZE,
    session::{
        file_view_states::file_view_states,
        projects::{parse, session_name},
        rescue_files,
    },
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::HitSpot,
        view::{Point, Project},
    },
    panes::{msg::TabOrder, view::PaneTabs},
    session::{
        msg::SessionMsg,
        view::{ClosedFileState, MAX_REMEMBERED_FILES, SAVE_INTERVAL},
    },
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n")];

/// Текст файла из каталога состояния или `None`, если файла нет.
fn read_state(h: &Harness, name: &str) -> Option<String> {
    fs::read_to_string(h.state_file(name)).ok()
}

/// Текст файла сеанса проекта `root`.
fn read_session_of(h: &Harness, root: &Path) -> Option<String> {
    let name = Path::new("sessions").join(session_name(root));

    read_state(h, name.to_str().unwrap())
}

/// Текст файла сеанса открытого проекта.
pub(super) fn read_session(h: &Harness) -> Option<String> {
    let root = h.see::<Project>(&()).unwrap().clone();

    read_session_of(h, &root)
}

/// Ждёт, пока после действия пройдёт срок записи сеанса, и доводит запись до конца.
pub(super) fn pass_save_deadline(h: &mut Harness) {
    h.advance_and_wake(SAVE_INTERVAL);
    h.settle();
}

/// Сеанс не записался: в следующий раз он пишется, даже если с тех пор не менялся.
#[test]
fn session_that_failed_to_write_is_written_again() {
    in_both_orders(PROJECT_FILES, |h| {
        let directory = h.state_file("sessions");
        let _ = fs::remove_dir_all(&directory);
        fs::write(&directory, "").unwrap();
        h.open("a.rs", false);
        h.key("Right");
        h.key("Left");
        pass_save_deadline(h);
        assert!(directory.is_file());
        fs::remove_file(&directory).unwrap();
        h.key("Right");
        h.key("Left");
        pass_save_deadline(h);
        assert!(read_session(h).is_some_and(|text| text.contains("a.rs")));
    });
}

/// Создаёт ещё один проект внутри каталога сценария.
fn create_other_project(h: &Harness) -> std::path::PathBuf {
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
        assert_eq!(read_session(h), None, "срок ещё не пришёл");
        h.advance_and_wake(Duration::from_millis(1));
        h.settle();
        let session_text = read_session(h).expect("сеанс записан");
        let file_path = h.path("a.rs").display().to_string();
        assert!(
            session_text.contains(&format!("tab {file_path}\n")),
            "{session_text}"
        );
        assert!(
            session_text.contains(&format!("shown {file_path}\n")),
            "{session_text}"
        );
        assert_eq!(read_state(h, "window").as_deref(), Some("800 400"));
    });
}

#[test]
fn idle_window_writes_nothing() {
    in_both_orders(FILES, |h| {
        h.wait(5000);
        h.settle();
        assert_eq!(read_state(h, "window"), None);
        assert!(h.exec.sleep_until().is_none());
    });
}

#[test]
fn window_that_changed_only_its_size_is_remembered_and_survives_a_crash() {
    in_both_orders(FILES, |h| {
        h.resize(600.0, 300.0);
        pass_save_deadline(h);
        assert_eq!(read_state(h, "window").as_deref(), Some("600 300"));
        for _ in 0..3 {
            h.exec.handle_internal_panic();
        }
        assert!(h.exec.has_crashed());
        assert_eq!(read_state(h, "window").as_deref(), Some("600 300"));
    });
}

#[test]
fn exit_waits_for_the_write_of_the_session() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.settle();
        h.close_button();
        assert!(!h.exec.should_close(), "запись сеанса ещё идёт");
        assert_eq!(read_session(h), None);
        h.settle();
        assert!(h.exec.should_close());
        let file_path = h.path("a.rs").display().to_string();
        assert!(
            read_session(h)
                .unwrap()
                .contains(&format!("tab {file_path}\n"))
        );
    });
}

#[test]
fn project_change_keeps_the_session_of_the_previous_project_under_its_own_name() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.settle();
        let other_root = create_other_project(h);
        h.exec.send(SessionMsg::Open(other_root.clone()));
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&other_root));
        assert_eq!(h.tabs(), "!|", "тексты прежнего закрыты");
        let file_path = h.path("a.rs").display().to_string();
        let old_session = read_session_of(h, &root).expect("сеанс прежнего");
        assert!(
            old_session.contains(&format!("tab {file_path}\n")),
            "{old_session}"
        );
        pass_save_deadline(h);
        let new_session = read_session_of(h, &other_root).unwrap_or_default();
        assert!(!new_session.contains("a.rs"), "{new_session}");
        let recent_roots = parse(read_state(h, "recent").unwrap().as_bytes());
        assert_eq!(recent_roots, [other_root, root]);
    });
}

#[test]
fn project_does_not_change_without_the_answer_about_the_edits() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.key("x");
        h.exec.send(SessionMsg::Open(create_other_project(h)));
        h.settle();
        assert!(h.title().is_some(), "вопрос о правках");
        h.key("Esc");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.text("a.rs"), "xalpha\n");
        // "Не сохранять" меняет проект, а правки отбрасывает.
        h.exec.send(SessionMsg::Open(create_other_project(h)));
        h.settle();
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&create_other_project(h)));
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
    });
}

#[test]
fn panic_of_unsaved_changes_keeps_the_project() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.key("x");
        h.exec.send(SessionMsg::Open(create_other_project(h)));
        h.settle();
        h.exec.panic_component(ComponentId::UnsavedChanges);
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Записывает аварийную копию файла `name` открытого проекта.
fn write_rescue(h: &Harness, name: &str, text: &str) {
    let root = h.see::<Project>(&()).unwrap();
    let dir = h.state_file("recovery").join(session_name(root));
    rescue_files::write_abandoned(&dir, &h.path(name), text).unwrap();
}

/// Окно проекта, у которого для `a.rs` есть аварийная копия с текстом `правка`.
fn window_with_rescue(is_order_reversed: bool) -> Harness {
    let mut h = Harness::not_started(FILES, is_order_reversed);
    let root = h.see::<Project>(&()).unwrap().clone();
    let dir = h.state_file("recovery").join(session_name(&root));
    rescue_files::write_abandoned(&dir, &h.path("a.rs"), "правка\n").unwrap();
    h.begin();

    h
}

#[test]
fn rescued_text_is_asked_about_and_restored() {
    for is_order_reversed in [false, true] {
        let mut h = window_with_rescue(is_order_reversed);
        assert!(h.title().is_some(), "вопрос о спасённом");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "правка\n");
        assert!(h.is_dirty("a.rs"));
        assert_eq!(h.on_disk("a.rs"), "alpha\n");
        assert_eq!(
            h.rescued_text("a.rs").as_deref(),
            Some("правка\n"),
            "до записи"
        );
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued_text("a.rs"), None, "записан - забыт");
        h.check();
    }
}

#[test]
fn rescued_text_restored_into_an_open_text_replaces_it() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        write_rescue(h, "a.rs", "правка\n");
        let root = h.see::<Project>(&()).unwrap().clone();
        let answer = crate::exec::work::Answer::Fresh(rescue_files::read(
            &h.state_file("recovery").join(session_name(&root)),
            rescue_files::decode_utf8,
        ));
        h.exec.send(SessionMsg::Rescued { root, answer });
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "правка\n");
        assert!(h.is_dirty("a.rs"));
    });
}

#[test]
fn discarded_rescue_is_forgotten() {
    for is_order_reversed in [false, true] {
        let mut h = window_with_rescue(is_order_reversed);
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(h.rescued_text("a.rs"), None);
        assert_eq!(h.text("a.rs"), "<закрыт>");
    }
}

#[test]
fn rescued_is_retained_while_the_question_is_not_answered() {
    for is_order_reversed in [false, true] {
        let mut h = window_with_rescue(is_order_reversed);
        h.exec.panic_component(ComponentId::Popup);
        h.settle();
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("правка\n"));
    }
}

#[test]
fn places_of_closed_files_are_remembered_in_the_session() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("End");
        h.close("a.rs");
        h.settle();
        pass_save_deadline(h);
        let session_text = read_session(h).unwrap();
        let view_states = file_view_states(session_text.as_bytes());
        assert_eq!(view_states.len(), 1, "{session_text}");
        assert_eq!(view_states[0].0, h.path("a.rs"));
        assert_eq!(view_states[0].1.carets[0].position.column, 5);
    });
}

#[test]
fn closed_places_of_the_previous_project_are_not_its_successors() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("End");
        h.settle();
        let other_root = create_other_project(h);
        h.exec.send(SessionMsg::Open(other_root.clone()));
        h.settle();
        h.key("F9");
        pass_save_deadline(h);
        let new_session = read_session_of(h, &other_root).unwrap_or_default();
        assert!(!new_session.contains("place"), "{new_session}");
    });
}

#[test]
fn session_of_the_previous_root_read_late_is_dropped() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        let name = Path::new("sessions").join(session_name(&root));
        let session_file = h.state_file(name.to_str().unwrap());
        fs::create_dir_all(session_file.parent().unwrap()).unwrap();
        let file_path = h.path("a.rs").display().to_string();
        fs::write(
            &session_file,
            format!("place 0.0-0.3;0.0;0;0; {file_path}\n"),
        )
        .unwrap();
        let other_root = create_other_project(h);
        let file_view_states = file_view_states(&fs::read(&session_file).unwrap());
        let answer =
            crate::exec::work::Answer::Fresh(Ok(Box::new(crate::session::msg::SavedSession {
                file_view_states,
                ..Default::default()
            })));
        // Сеанс нового проекта ещё не прочитан, а чтение прежнего уже закончено.
        h.exec.send(SessionMsg::Open(other_root));
        h.exec.send(SessionMsg::Read { root, answer });
        h.settle();
        h.key("F9");
        pass_save_deadline(h);
        let saved_session = read_session(h).expect("сеанс нового корня прочитан и записан");
        assert!(!saved_session.contains("place"), "{saved_session}");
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
        assert!(read_session(h).is_some());
    });
}

#[test]
fn panicked_write_of_the_state_leaves_the_editor_whole() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.make_state_panic(false, true);
        h.key("Right");
        pass_save_deadline(h);
        assert_eq!(read_session(h), None);
        h.make_state_panic(false, false);
        h.key("Right");
        pass_save_deadline(h);
        assert!(read_session(h).is_some());
        h.check();
    });
}

#[test]
fn panicked_read_of_the_session_reads_an_empty_one() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        h.make_state_panic(true, false);
        h.begin();
        h.make_state_panic(false, false);
        h.exec.send(crate::texts::msg::TextsMsg::Open {
            path: h.path("a.rs"),
            at: None,
            params: crate::texts::msg::OpenParams {
                show: true,
                ..Default::default()
            },
        });
        h.key("Right");
        pass_save_deadline(&mut h);
        assert!(read_session(&h).is_some(), "сеанс пишется поверх");
    }
}

/// Окно проекта `files`, для которого записан сеанс `text`. На месте `<проект>` в тексте - корень.
fn window_with_session(files: &[(&str, &str)], text: &str, is_order_reversed: bool) -> Harness {
    let mut h = Harness::not_started(files, is_order_reversed);
    let root = h.see::<Project>(&()).unwrap().clone();
    let text = text.replace("<проект>", root.to_str().unwrap());
    let session_file = h.state_file("sessions").join(session_name(&root));
    fs::create_dir_all(session_file.parent().unwrap()).unwrap();
    fs::write(session_file, text).unwrap();
    h.begin();

    h
}

const PROJECT_FILES: &[(&str, &str)] = &[
    ("a.rs", "alpha\n"),
    ("b.rs", "beta\n"),
    ("c.rs", "строка 1\nстрока 2\nстрока 3\n"),
    ("sub/d.rs", "delta\n"),
    ("w.txt", "\u{0}"),
];

/// Записанный сеанс: раскрытый каталог, две панели и их доля, спрятанная панель файлов, кодировка,
/// перенос строк, место курсора и файл, которого уже нет.
const SAVED_SESSION: &str = "dir <проект>/sub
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

/// У запроса на слияние сеанса нет: он не читается, не пишется и среди недавних не бывает. Проект,
/// из которого запрос открыли, возвращается со своими вкладками.
#[test]
fn opened_request_has_no_session() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(PROJECT_FILES, is_order_reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        h.begin();
        h.settle();
        h.open("a.rs", false);
        h.open("c.rs", false);
        let review = create_other_project(&h);
        fs::write(review.join("x.rs"), "x\n").unwrap();
        let line = format!("tab {}\n", review.join("x.rs").display());
        let session_file = h.state_file("sessions").join(session_name(&review));
        fs::create_dir_all(session_file.parent().unwrap()).unwrap();
        fs::write(&session_file, &line).unwrap();
        let recent = read_state(&h, "recent");
        let open_review = crate::session::msg::SessionMsg::OpenReview(review.clone());
        h.exec.send(open_review);
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&review));
        assert_eq!(h.tabs(), "!|", "сеанс не прочитан");
        h.exec.panic_component(ComponentId::Session);
        h.settle();
        h.key("Right");
        pass_save_deadline(&mut h);
        assert_eq!(fs::read_to_string(&session_file).unwrap(), line);
        assert_eq!(read_state(&h, "recent"), recent);
        h.exec
            .send(crate::session::msg::SessionMsg::Open(root.clone()));
        h.settle();
        assert_eq!(h.tabs(), "!a.rs *c.rs|");
        h.check();
    }
}

/// Меню проекта, открытое без точки нажатия, стоит у левого края окна под заголовком.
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
        let menu_area = crate::exec::view::AreaKey {
            component: ComponentId::Popup,
            area: crate::exec::view::AreaId::Menu,
        };
        let menu_place = crate::exec::place_of(&h.exec, &menu_area).expect("меню");
        let button_point = crate::layout::view::project_menu_point(&h.exec.views()).unwrap();
        assert!(
            button_point.x > 0.0,
            "кнопка проекта не у края: {button_point:?}"
        );
        assert_eq!(menu_place.y, button_point.y, "под заголовком");
        assert!(
            menu_place.x < button_point.x,
            "у левого края окна, а не у кнопки: {menu_place:?} {button_point:?}"
        );
    });
}

#[test]
fn session_written_by_main_is_read() {
    for is_order_reversed in [false, true] {
        let mut h = window_with_session(PROJECT_FILES, SAVED_SESSION, is_order_reversed);
        h.settle();
        assert_eq!(h.tabs(), "!a.rs *c.rs|*b.rs");
        assert_eq!(h.splits(), "(right 0.3 * 0.7 *)");
        assert_eq!(
            h.see::<crate::layout::view::FilesPanelWidth>(&()),
            Some(&0.0)
        );
        let file_path = h.path("c.rs");
        let caret = h
            .see::<crate::texts::view::Caret>(&file_path)
            .unwrap()
            .position;
        assert_eq!((caret.line, caret.column), (2, 3));
        assert_eq!(
            h.see::<crate::texts::view::Text>(&file_path).unwrap().wraps,
            Some(true)
        );
        let text = h.see::<crate::texts::view::Text>(&h.path("a.rs")).unwrap();
        assert_eq!(text.snapshot.encoding().name(), "windows-1251");
        let expanded = h.see::<crate::files::view::ExpandedFolders>(&()).unwrap();
        assert!(expanded.contains(&h.path("sub")), "{expanded:?}");
        h.check();
    }
}

/// Панели в три разреза: файла второй уже нет, поэтому её место занимает первая.
#[test]
fn nested_splits_come_back_with_the_session() {
    for is_order_reversed in [false, true] {
        let session_text = "tab <проект>/a.rs\npane 1 <проект>/нет.rs\npane 2 <проект>/b.rs\n\
                    pane 2 <проект>/w.txt\npane 3 <проект>/c.rs\nshown <проект>/c.rs\n\
                    other <проект>/a.rs\nother <проект>/b.rs\n\
                    splits (right 0.2 * 0.2 * 0.6 (down 0.3 * 0.7 *))\n";
        let mut h = window_with_session(PROJECT_FILES, session_text, is_order_reversed);
        h.settle();
        assert_eq!(h.tabs(), "*a.rs|*b.rs w.txt|!*c.rs");
        assert_eq!(h.splits(), "(right 0.4 * 0.6 (down 0.3 * 0.7 *))");
        assert_eq!(h.focus(), h.text_area("c.rs"));
        h.key("Alt+1");
        h.key("Alt+1");
        pass_save_deadline(&mut h);
        let saved_session = read_session(&h).unwrap();
        for line in [
            format!("pane 1 {}\n", h.path("b.rs").display()),
            format!("pane 2 {}\n", h.path("c.rs").display()),
            format!("other {}\n", h.path("b.rs").display()),
            "splits (right 0.4 * 0.6 (down 0.3 * 0.7 *))\n".to_owned(),
        ] {
            assert!(saved_session.contains(&line), "{line}: {saved_session}");
        }
        h.check();
    }
}

/// Панели сеанса, которые меньше наименьшей, встают наименьшими, в сеансе прежнего вида тоже.
#[test]
fn tiny_panes_of_the_session_grow_to_the_limit() {
    let min_width = crate::panes::view::MIN_PANE_WIDTH as usize;
    let min_height = crate::panes::view::MIN_PANE_HEIGHT as usize;
    let sessions = [
        "tab <проект>/a.rs\npane 1 <проект>/b.rs\npane 2 <проект>/c.rs\nshown <проект>/c.rs\n\
         splits (right 0.01 * 0.99 (down 0.98 * 0.02 *))\n",
        "tab <проект>/a.rs\nside <проект>/c.rs\nshown <проект>/c.rs\nshare 0\n",
    ];
    for text in sessions {
        for is_order_reversed in [false, true] {
            let mut h = window_with_session(PROJECT_FILES, text, is_order_reversed);
            h.settle();
            let places = h.see::<crate::panes::view::SplitLayout>(&()).unwrap();
            assert_eq!(places.panes[0].1.width, min_width);
            for (pane, rect) in &places.panes {
                assert!(rect.width >= min_width, "{pane:?}: {rect:?}");
                assert!(rect.height >= min_height, "{pane:?}: {rect:?}");
            }
            assert_eq!(h.focus(), h.text_area("c.rs"));
            h.check();
        }
    }
}

/// Испорченное дерево разрезов не мешает открыть вкладки: все они собираются в первой панели.
#[test]
fn broken_splits_of_the_session_leave_one_pane() {
    let session_text = "tab <проект>/a.rs\npane 1 <проект>/c.rs\npane 2 <проект>/b.rs\nshown <проект>/c.rs\nsplits (right 0.2 *\n";
    let mut h = window_with_session(PROJECT_FILES, session_text, false);
    h.settle();
    assert_eq!(h.tabs(), "!a.rs *c.rs b.rs|");
}

#[test]
fn shown_file_of_the_session_is_read_first() {
    for is_order_reversed in [false, true] {
        let session_text =
            "tab <проект>/a.rs\ntab <проект>/b.rs\ntab <проект>/c.rs\nshown <проект>/c.rs\n";
        let mut h = window_with_session(PROJECT_FILES, session_text, is_order_reversed);
        h.settle();
        let read_files = h.read_files();
        assert_eq!(read_files.first(), Some(&h.path("c.rs")), "{read_files:?}");
        assert_eq!(h.tabs(), "!a.rs b.rs *c.rs|");
    }
}

#[test]
fn session_read_into_an_open_window_keeps_its_layout() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(PROJECT_FILES, is_order_reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let session_file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(session_file.parent().unwrap()).unwrap();
        let a_path = h.path("a.rs").display().to_string();
        let b_path = h.path("b.rs").display().to_string();
        fs::write(
            session_file,
            format!("tab {a_path}\nside {b_path}\nshown {a_path}\nshare 0.2\n"),
        )
        .unwrap();
        h.exec.start();
        h.open("c.rs", false);
        h.settle();
        assert_eq!(h.tabs(), "!a.rs b.rs *c.rs|");
        assert_eq!(h.splits(), "*");
    }
}

#[test]
fn written_session_is_read_back_the_same() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::new(PROJECT_FILES, is_order_reversed);
        h.open("a.rs", false);
        h.open("c.rs", false);
        h.open("b.rs", true);
        h.click(&h.text_area("c.rs"), 1, 2);
        h.key("Alt+Z");
        h.close_button();
        h.settle();
        assert!(h.exec.should_close());
        let session_text = read_session(&h).unwrap();
        let dir = h.path("");
        let mut reopened = Harness::with_project(
            dir.components().collect(),
            super::harness::window(super::harness::WIDTH, super::harness::HEIGHT),
            is_order_reversed,
        );
        reopened.begin();
        assert_eq!(reopened.tabs(), h.tabs(), "{session_text}");
        let file_path = reopened.path("c.rs");
        let caret = reopened
            .see::<crate::texts::view::Caret>(&file_path)
            .unwrap()
            .position;
        assert_eq!(caret.line, 1, "{session_text}");
        let wraps = reopened
            .see::<crate::texts::view::Text>(&file_path)
            .unwrap()
            .wraps;
        assert_eq!(
            wraps,
            h.see::<crate::texts::view::Text>(&file_path).unwrap().wraps
        );
        reopened.close_button();
        reopened.settle();
        assert_eq!(
            read_session(&reopened).unwrap(),
            session_text,
            "записанное тем же текстом"
        );
    }
}

#[test]
fn place_of_a_closed_file_comes_back_when_it_is_opened() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.rs", false);
        h.key("Down");
        h.key("Down");
        h.key("End");
        h.close("c.rs");
        h.settle();
        h.open("c.rs", false);
        let file_path = h.path("c.rs");
        let caret = h
            .see::<crate::texts::view::Caret>(&file_path)
            .unwrap()
            .position;
        assert_eq!((caret.line, caret.column), (2, 8));
        // Место, к которому переходят, важнее запомненного.
        h.close("c.rs");
        h.settle();
        let (path, position) = (file_path.clone(), Some((1, 0).into()));
        let params = crate::texts::msg::OpenParams {
            show: true,
            ..Default::default()
        };
        h.exec.send(crate::texts::msg::TextsMsg::Open {
            path,
            at: position,
            params,
        });
        h.settle();
        let caret = h
            .see::<crate::texts::view::Caret>(&file_path)
            .unwrap()
            .position;
        assert_eq!((caret.line, caret.column), (1, 0));
    });
}

/// Окно без проекта. В списке недавних `p2`, исчезнувший каталог и `p1`.
fn window_without_project(is_order_reversed: bool) -> Harness {
    let files = [("p1/a.rs", "alpha\n"), ("p2/b.rs", "beta\n")];
    let dir = Harness::folder(&files);
    let recent_lines = ["p2", "нет", "p1"].map(|name| format!("{}\n", dir.join(name).display()));
    let state_dir = dir.with_extension("state");
    fs::create_dir_all(&state_dir).unwrap();
    fs::write(state_dir.join("recent"), recent_lines.concat()).unwrap();
    let window = super::harness::window(super::harness::WIDTH, 700.0);
    let mut h = Harness::with_root(dir, std::path::PathBuf::new(), window, is_order_reversed);
    h.begin();

    h
}

fn recent_projects(h: &Harness) -> (Vec<String>, usize) {
    let recent = h.see::<crate::session::view::RecentProjects>(&()).unwrap();
    let names = recent
        .projects
        .iter()
        .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned());

    (names.collect(), recent.selected)
}

const WELCOME: crate::exec::view::AreaKey = crate::session::view::WELCOME;

#[test]
fn welcome_lists_the_recent_projects_that_are_there_and_takes_the_keys() {
    for is_order_reversed in [false, true] {
        let h = window_without_project(is_order_reversed);
        assert!(h.is_visible(&WELCOME));
        assert_eq!(h.focus(), WELCOME);
        assert_eq!(recent_projects(&h), (vec!["p2".into(), "p1".into()], 0));
        assert!(h.rows(&WELCOME).iter().any(|(_, text)| text == "p2"));
        let version = "версия 1.0.0-beta.1 (0123abc)";
        assert!(h.rows(&WELCOME).iter().any(|(_, text)| text == version));
    }
}

#[test]
fn welcome_keys_pick_open_and_forget() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(is_order_reversed);
        for key in ["Down", "Down", "Down"] {
            h.key(key);
        }
        assert_eq!(recent_projects(&h).1, 2, "упирается в последнюю");
        h.key("Up");
        h.key("Delete");
        h.settle();
        assert_eq!(recent_projects(&h), (vec!["p1".into()], 1));
        let saved_projects = parse(read_state(&h, "recent").unwrap().as_bytes());
        assert_eq!(saved_projects, [h.path("нет"), h.path("p1")]);
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p1")));
        assert!(!h.is_visible(&WELCOME));
        let saved_projects = parse(read_state(&h, "recent").unwrap().as_bytes());
        assert_eq!(saved_projects[0], h.path("p1"));
    }
}

/// Список недавних не записан: проект вернётся в него при следующем запуске, и об этом сказано.
#[test]
fn unsaved_list_of_projects_is_told_about() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(is_order_reversed);
        h.key("Down");
        // На месте файла каталог: ни прочесть, ни записать.
        let file = h.state_file("recent");
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        h.key("Delete");
        h.settle();
        assert_eq!(
            h.notice().map(|it| it.1),
            Some(pepe_ui::draw::parts::Tone::Error)
        );
    }
}

/// Подсказка крестика стоит у него, а не посередине экрана.
#[test]
fn tooltip_of_the_cross_is_next_to_it() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(is_order_reversed);
        let row = h.label(&WELCOME, "p1");
        let cross = (0..800)
            .map(|x| Point {
                x: f64::from(x),
                y: row.y,
            })
            .find(|&at| {
                h.exec.move_pointer(at);
                let target = h.see::<crate::exec::view::PointerTarget>(&()).unwrap();

                matches!(target.hovered, Some((_, HitSpot::RemoveRow(_))))
            });
        let cross = cross.expect("крестик найден");
        h.wait(3000);
        let tooltip = h.see::<crate::exec::view::Tooltip>(&()).unwrap();
        let anchor = tooltip.as_ref().expect("подсказка показана").anchor;
        assert!(anchor.contains(cross) && anchor.width < 60.0, "{anchor:?}");
    }
}

#[test]
fn held_delete_forgets_one_project() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(is_order_reversed);
        h.key("Down");
        h.key("Delete");
        h.repeat("Delete");
        h.settle();
        assert_eq!(recent_projects(&h).0, ["p1"]);
    }
}

#[test]
fn welcome_rows_are_pressed_and_forgotten_by_the_pointer() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(is_order_reversed);
        let row_point = h.label(&WELCOME, "p1");
        h.click_at(row_point, crate::exec::input::Button::Right);
        h.settle();
        assert_eq!(recent_projects(&h).1, 2, "правая кнопка выбирает строку");
        h.key("Enter");
        h.settle();
        assert_eq!(recent_projects(&h).0, ["p2"], "пункт меню убирает проект");
        let row_point = h.label(&WELCOME, "p2");
        h.click_at(row_point, crate::exec::input::Button::Left);
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p2")));
    }
}

#[test]
fn selected_folder_opens_here_without_a_project_and_in_a_new_window_with_one() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(is_order_reversed);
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
        assert_eq!(h.notice(), None);
        h.fail_file_dialog(Some("портала нет"));
        h.key("Ctrl+O");
        h.settle();
        assert!(
            h.notice()
                .is_some_and(|(text, _)| text.contains("портала нет"))
        );
    }
}

#[test]
fn second_folder_choice_waits_for_the_first() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(is_order_reversed);
        h.key("Ctrl+O");
        let choosing_count = |h: &Harness| {
            let indicators = h.see::<crate::exec::view::WorkIndicators>(&()).unwrap();
            let choosing = indicators.iter().filter(|(indicator, _)| {
                *indicator == crate::registry::WorkIndicator::ChoosingFolder
            });

            choosing.count()
        };
        assert_eq!(choosing_count(&h), 1);
        let finished_choices = h.run_works();
        assert_eq!(finished_choices.len(), 1);
        h.key("Ctrl+O");
        assert!(
            h.run_works().is_empty(),
            "второго окошка, пока открыто первое, нет"
        );
        h.finish(finished_choices);
        h.settle();
        assert_eq!(choosing_count(&h), 0);
    }
}

#[test]
fn project_menu_opens_a_recent_project_and_forgets_one() {
    for is_order_reversed in [false, true] {
        let mut h = window_without_project(is_order_reversed);
        h.choose_folder(Some(h.path("p1")));
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p1")));
        h.menu_button();
        h.settle();
        let item_texts = |h: &Harness| {
            let menu = h.see::<crate::popup::view::OpenMenu>(&()).unwrap();

            menu.items
                .iter()
                .map(|item| item.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(item_texts(&h).first().map(String::as_str), Some("p2"));
        assert_eq!(item_texts(&h).len(), 2);
        h.key("Enter");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p2")));
        h.menu_button();
        h.settle();
        assert_eq!(item_texts(&h).first().map(String::as_str), Some("p1"));
        h.key("Delete");
        h.settle();
        assert_eq!(item_texts(&h).len(), 1, "меню - с новыми строками");
        assert_eq!(recent_projects(&h).0, ["p2"]);
        h.key("Esc");
        h.menu_button();
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(
            h.launched(),
            [h.path("p1")],
            "открыть директорию - в новом окне"
        );
    }
}

#[test]
fn welcome_survives_its_panics() {
    use crate::exec::ComponentCall;
    for call in [
        ComponentCall::Input,
        ComponentCall::HitTest,
        ComponentCall::Paint,
        ComponentCall::ComputeView,
    ] {
        for is_order_reversed in [false, true] {
            let mut h = window_without_project(is_order_reversed);
            h.key("Down");
            h.panic_at(ComponentId::Session, call, 0);
            let row_point = h.label(&WELCOME, "p1");
            h.exec.move_pointer(row_point);
            h.key("Down");
            h.settle();
            h.assert_panicked();
            h.check();
            assert!(h.is_visible(&WELCOME), "{call:?}");
            assert_eq!(recent_projects(&h).0, ["p2", "p1"], "{call:?}");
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
    for is_order_reversed in [false, true] {
        let mut h = window_with_rescue(is_order_reversed);
        h.key("Enter");
        h.settle();
        h.no_writes(true);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("правка\n"));
        h.no_writes(false);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.rescued_text("a.rs"), None);
    }
}

#[test]
fn session_is_not_written_over_before_it_is_read() {
    for is_order_reversed in [false, true] {
        let session_text = "tab <проект>/a.rs\nshown <проект>/a.rs\n";
        let mut h = Harness::not_started(PROJECT_FILES, is_order_reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let session_file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(session_file.parent().unwrap()).unwrap();
        let session_text = session_text.replace("<проект>", root.to_str().unwrap());
        fs::write(&session_file, &session_text).unwrap();
        h.exec.start();
        h.key("Right");
        h.advance_clock(Duration::from_secs(3));
        h.exec.wake();
        // Сеанс ещё не прочитан, а срок записи уже пришёл: записывается только размер окна.
        let finished_works = h.run_works();
        h.finish(finished_works);
        h.settle();
        assert!(fs::read_to_string(&session_file).unwrap().contains("tab "));
    }
}

#[test]
fn places_survive_a_panic_of_the_session() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.rs", false);
        h.key("Down");
        h.close("c.rs");
        h.settle();
        h.exec.panic_component(ComponentId::Session);
        h.settle();
        h.open("c.rs", false);
        let file_path = h.path("c.rs");
        let caret = h
            .see::<crate::texts::view::Caret>(&file_path)
            .unwrap()
            .position;
        assert_eq!(caret.line, 1);
    });
}

/// После записи файла его прежняя аварийная копия должна быть забыта, и эта работа ждёт в очереди.
/// Копия, сделанная тем временем, при этом не стирается.
#[test]
fn rescue_after_a_save_outlives_the_forget_of_that_save() {
    for is_order_reversed in [false, true] {
        let mut h = window_with_rescue(is_order_reversed);
        h.key("Enter");
        h.settle();
        h.key("Ctrl+S");
        // Файл записан, а работа, которая забудет аварийную копию, ещё в очереди.
        let finished_works = h.run_works();
        h.finish(finished_works);
        assert!(!h.is_dirty("a.rs"));
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("правка\n"));
        h.key("x");
        let edited_text = h.text("a.rs");
        for _ in 0..3 {
            h.exec.handle_internal_panic();
        }
        assert!(h.exec.has_crashed());
        assert_eq!(
            h.rescued_text("a.rs").as_deref(),
            Some(edited_text.as_str()),
            "спасено"
        );
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(
            h.rescued_text("a.rs").as_deref(),
            Some(edited_text.as_str()),
            "и не забыто"
        );
    }
}

/// После ответа "Отбросить" забыта только отброшенная аварийная копия, а правки, спасённые позже,
/// остаются.
#[test]
fn rescue_after_a_discard_outlives_the_forget_of_the_discarded() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.settle();
        write_rescue(h, "b.rs", "правка\n");
        let root = h.see::<Project>(&()).unwrap().clone();
        let answer = crate::exec::work::Answer::Fresh(rescue_files::read(
            &h.state_file("recovery").join(session_name(&root)),
            rescue_files::decode_utf8,
        ));
        h.exec.send(SessionMsg::Rescued { root, answer });
        h.settle();
        h.key("Left");
        h.key("Enter");
        for _ in 0..3 {
            h.exec.handle_internal_panic();
        }
        assert_eq!(
            h.rescued_text("a.rs").as_deref(),
            Some("xalpha\n"),
            "спасено"
        );
        h.settle();
        assert_eq!(
            h.rescued_text("a.rs").as_deref(),
            Some("xalpha\n"),
            "и не забыто"
        );
        assert_eq!(h.rescued_text("b.rs"), None, "отброшенное забыто");
    });
}

/// Вопрос об аварийной копии закрыт сбросом `Popup`, и файл правят с того, что на диске. Запись
/// такого текста копию не забывает: в нём нет её правок.
#[test]
fn rescue_not_restored_outlives_a_write_of_the_file() {
    for is_order_reversed in [false, true] {
        let mut h = window_with_rescue(is_order_reversed);
        h.exec.panic_component(ComponentId::Popup);
        h.settle();
        assert_eq!(h.title(), None);
        assert_eq!(h.text("a.rs"), "<закрыт>");
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("правка\n"));
    }
}

/// Пока на экране вопрос о смене проекта, сочетания клавиш не правят текст, иначе появились бы
/// правки, о которых не спросили.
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
        assert!(!h.is_dirty("b.rs"));
        h.copy_from_outside("вставка ");
        h.exec.send(SessionMsg::Open(create_other_project(h)));
        h.settle();
        for shortcut in [
            "Ctrl+V",
            "Ctrl+X",
            "Ctrl+D",
            "Ctrl+Y",
            "Alt+Up",
            "Ctrl+Shift+K",
        ] {
            h.key(shortcut);
            h.settle();
            assert!(h.title().is_some(), "{shortcut}: вопрос о правках стоит");
            assert_eq!(h.text("b.rs"), "beta\n", "{shortcut}");
        }
        h.key("Esc");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Правки файла, открытого без проекта, предлагаются из аварийной копии в следующем окне без
/// проекта.
#[test]
fn rescue_without_a_project_is_asked_about_again() {
    for is_order_reversed in [false, true] {
        let dir = Harness::folder(FILES);
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let open_file = |h: &mut Harness| {
            h.exec.send(crate::texts::msg::TextsMsg::Open {
                path: h.path("a.rs"),
                at: None,
                params: crate::texts::msg::OpenParams {
                    show: true,
                    ..Default::default()
                },
            });
            h.settle();
        };
        let mut h = Harness::with_root(
            dir.clone(),
            std::path::PathBuf::new(),
            window,
            is_order_reversed,
        );
        h.begin();
        open_file(&mut h);
        h.key("x");
        for _ in 0..3 {
            h.exec.handle_internal_panic();
        }
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(
            h.rescued_text("a.rs").as_deref(),
            Some("xalpha\n"),
            "спасено"
        );
        h.end_suddenly();
        let mut reopened =
            Harness::with_root(dir, std::path::PathBuf::new(), window, is_order_reversed);
        reopened.begin();
        assert!(reopened.title().is_some(), "вопрос о спасённом");
    }
}

/// Аварийная копия окна без проекта восстанавливается в таком же окне и забывается после записи, а
/// в окне проекта о ней не спрашивают.
#[test]
fn rescue_without_a_project_is_restored_and_forgotten_by_its_write() {
    for is_order_reversed in [false, true] {
        let dir = Harness::folder(FILES);
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let mut project_window = Harness::with_project(dir.clone(), window, is_order_reversed);
        let file_path = project_window.path("a.rs");
        let rescue_dir = project_window.state_file("recovery").join("no-project");
        rescue_files::write_abandoned(&rescue_dir, &file_path, "правка\n").unwrap();
        project_window.begin();
        assert_eq!(project_window.title(), None, "у проекта - не его спасённое");
        let mut h = Harness::with_root(dir, std::path::PathBuf::new(), window, is_order_reversed);
        h.begin();
        assert!(h.title().is_some(), "вопрос о спасённом");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "правка\n");
        assert!(h.is_dirty("a.rs"));
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "правка\n");
        assert_eq!(h.rescued_text("a.rs"), None, "записан - забыт");
    }
}

/// `Session` запаниковал в любом месте, пока восстанавливал сеанс: вкладки либо открыты, либо
/// остались в файле сеанса, и запись по сроку не заменяет их пустым сеансом.
#[test]
fn panic_while_the_session_is_handed_out_keeps_its_tabs() {
    use crate::exec::{
        ComponentCall,
        panic_injection::{self, InjectedPanic},
    };
    let session_text = "tab <проект>/a.rs\nshown <проект>/a.rs\n";
    const CALLS: usize = 6;
    const STEPS: usize = 12;
    for is_order_reversed in [false, true] {
        for call in 0..CALLS {
            for step in 0..STEPS {
                let mut h = Harness::not_started(PROJECT_FILES, is_order_reversed);
                let root = h.see::<Project>(&()).unwrap().clone();
                let session_file = h.state_file("sessions").join(session_name(&root));
                fs::create_dir_all(session_file.parent().unwrap()).unwrap();
                fs::write(
                    &session_file,
                    session_text.replace("<проект>", root.to_str().unwrap()),
                )
                .unwrap();
                panic_injection::inject(Some(InjectedPanic {
                    component: ComponentId::Session,
                    method: ComponentCall::Handle,
                    call_number: call,
                    checkpoint: step,
                    times: 1,
                }));
                h.begin();
                let has_panicked = panic_injection::pending().is_none();
                panic_injection::inject(None);
                assert!(
                    !has_panicked || (call < CALLS - 1 && step < STEPS - 1),
                    "вызовов и шагов больше, чем перебирается: {call}, {step}"
                );
                h.key("F9");
                pass_save_deadline(&mut h);
                let is_open = h.tabs().contains("a.rs");
                let is_saved = fs::read_to_string(&session_file).unwrap().contains("tab ");
                assert!(
                    is_open || is_saved,
                    "вызов {call}, шаг {step}, паника {has_panicked}: {} / {}",
                    h.tabs(),
                    fs::read_to_string(&session_file).unwrap()
                );
            }
        }
    }
}

/// `Session` запаниковал в любом месте, пока восстанавливал сеанс, или до этого: сеанс читается
/// снова, и его вкладки открыты.
#[test]
fn panic_while_the_session_is_handed_out_opens_its_tabs_after_all() {
    use crate::exec::{
        ComponentCall,
        panic_injection::{self, InjectedPanic},
    };
    let session_text = "tab <проект>/a.rs\nshown <проект>/a.rs\n";
    const CALLS: usize = 6;
    const STEPS: usize = 12;
    for is_order_reversed in [false, true] {
        for call in 0..CALLS {
            for step in 0..STEPS {
                let mut h = Harness::not_started(PROJECT_FILES, is_order_reversed);
                let root = h.see::<Project>(&()).unwrap().clone();
                let session_file = h.state_file("sessions").join(session_name(&root));
                fs::create_dir_all(session_file.parent().unwrap()).unwrap();
                fs::write(
                    &session_file,
                    session_text.replace("<проект>", root.to_str().unwrap()),
                )
                .unwrap();
                panic_injection::inject(Some(InjectedPanic {
                    component: ComponentId::Session,
                    method: ComponentCall::Handle,
                    call_number: call,
                    checkpoint: step,
                    times: 1,
                }));
                h.begin();
                let has_panicked = panic_injection::pending().is_none();
                panic_injection::inject(None);
                assert!(
                    !has_panicked || (call < CALLS - 1 && step < STEPS - 1),
                    "вызовов и шагов больше, чем перебирается: {call}, {step}"
                );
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

/// Второе окно того же проекта записывает файл, для которого первое оставило аварийную копию: копия
/// остаётся, пока о ней не спросили.
#[test]
fn write_in_a_second_window_keeps_the_rescue_of_the_first() {
    for is_order_reversed in [false, true] {
        let dir = Harness::folder(FILES);
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let mut second = Harness::with_project(dir.clone(), window, is_order_reversed);
        second.begin();
        second.open("a.rs", false);
        second.settle();
        let mut first = Harness::with_project(dir.clone(), window, is_order_reversed);
        first.begin();
        first.open("a.rs", false);
        first.key("x");
        for _ in 0..3 {
            first.exec.handle_internal_panic();
        }
        first.settle();
        assert!(first.exec.should_close());
        assert_eq!(first.rescued_text("a.rs").as_deref(), Some("xalpha\n"));
        second.key("y");
        second.key("Ctrl+S");
        second.settle();
        assert_eq!(second.on_disk("a.rs"), "yalpha\n");
        assert_eq!(second.rescued_text("a.rs").as_deref(), Some("xalpha\n"));
    }
}

/// Из проекта ушли и сразу вернулись: его сеанс читается после того, как записан при уходе.
#[test]
fn project_left_and_reopened_at_once_reads_its_saved_session() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.settle();
        h.exec.send(SessionMsg::Open(create_other_project(h)));
        h.exec.send(SessionMsg::Open(root.clone()));
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert!(h.tabs().contains("a.rs"), "{}", h.tabs());
    });
}

/// `Session` запаниковал в любом месте записи по сроку: сеанс, который не попал в очередь работ, не
/// считается записанным и записывается при выходе.
#[test]
fn panic_while_the_session_is_saved_does_not_count_it_written() {
    use crate::exec::{
        ComponentCall,
        panic_injection::{self, InjectedPanic},
    };
    const STEPS: usize = 20;
    for is_order_reversed in [false, true] {
        for step in 0..STEPS {
            let mut h = Harness::new(FILES, is_order_reversed);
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
            pass_save_deadline(&mut h);
            let has_panicked = panic_injection::pending().is_none();
            panic_injection::inject(None);
            assert!(
                !has_panicked || step < STEPS - 1,
                "шагов больше, чем перебирается"
            );
            h.close_button();
            h.settle();
            assert!(h.exec.should_close());
            let file_path = h.path("a.rs").display().to_string();
            let saved_session = read_session_of(&h, &root).unwrap_or_default();
            assert!(
                saved_session.contains(&format!("tab {file_path}\n")),
                "шаг {step}, паника {has_panicked}: {saved_session:?}"
            );
        }
    }
}

/// `Session` запаниковал в любом месте записи по сроку: запись, не попавшая в очередь, повторяется
/// на следующем сроке без выхода и новых действий.
#[test]
fn panic_while_the_session_is_saved_writes_it_on_the_next_deadline() {
    use crate::exec::{
        ComponentCall,
        panic_injection::{self, InjectedPanic},
    };
    const STEPS: usize = 20;
    for is_order_reversed in [false, true] {
        for step in 0..STEPS {
            let mut h = Harness::new(FILES, is_order_reversed);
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
            pass_save_deadline(&mut h);
            let has_panicked = panic_injection::pending().is_none();
            panic_injection::inject(None);
            assert!(
                !has_panicked || step < STEPS - 1,
                "шагов больше, чем перебирается"
            );
            pass_save_deadline(&mut h);
            let file_path = h.path("a.rs").display().to_string();
            let saved_session = read_session(&h).unwrap_or_default();
            assert!(
                saved_session.contains(&format!("tab {file_path}\n")),
                "шаг {step}: {saved_session:?}"
            );
        }
    }
}

/// Аварийные копии прежнего проекта найдены уже после смены: в новом проекте о них не спрашивают.
#[test]
fn rescue_of_the_previous_project_found_late_is_not_asked_about() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        write_rescue(h, "a.rs", "правка\n");
        let rescued_files = rescue_files::read(
            &h.state_file("recovery").join(session_name(&root)),
            rescue_files::decode_utf8,
        );
        h.exec.send(SessionMsg::Open(create_other_project(h)));
        h.settle();
        let answer = crate::exec::work::Answer::Fresh(rescued_files);
        h.exec.send(SessionMsg::Rescued { root, answer });
        h.settle();
        assert_eq!(h.title(), None);
    });
}

/// Записан один из двух восстановленных файлов: забыта только его аварийная копия.
#[test]
fn write_of_one_restored_file_keeps_the_rescue_of_another() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let dir = h.state_file("recovery").join(session_name(&root));
        rescue_files::write_abandoned(&dir, &h.path("a.rs"), "правка а\n").unwrap();
        rescue_files::write_abandoned(&dir, &h.path("b.rs"), "правка б\n").unwrap();
        h.begin();
        h.key("Enter");
        h.settle();
        h.open("a.rs", false);
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "правка а\n");
        assert_eq!(h.rescued_text("a.rs"), None);
        assert_eq!(h.rescued_text("b.rs").as_deref(), Some("правка б\n"));
    }
}

/// Текст правили во время записи: в записанном этих правок нет, поэтому аварийная копия остаётся.
#[test]
fn rescue_stays_when_the_text_is_edited_during_its_write() {
    for is_order_reversed in [false, true] {
        let mut h = window_with_rescue(is_order_reversed);
        h.key("Enter");
        h.settle();
        h.key("Ctrl+S");
        let finished_works = h.run_works();
        h.key("x");
        h.finish(finished_works);
        h.settle();
        assert!(h.is_dirty("a.rs"));
        assert_eq!(h.rescued_text("a.rs").as_deref(), Some("правка\n"));
    }
}

/// Восстановленный текст правили и записали: аварийная копия забыта, хотя записанное от неё
/// отличается, даже если перед этим паниковал `Session`.
#[test]
fn restored_rescue_edited_before_its_write_is_forgotten() {
    for is_order_reversed in [false, true] {
        for has_panic in [false, true] {
            let mut h = window_with_rescue(is_order_reversed);
            h.key("Enter");
            h.settle();
            // При панике пишется ещё одна копия - с нынешним текстом, поэтому правка сделана после
            // неё.
            if has_panic {
                h.exec.panic_component(ComponentId::Session);
                h.settle();
            }
            h.key("x");
            h.key("Ctrl+S");
            h.settle();
            assert_eq!(h.on_disk("a.rs"), "xправка\n");
            assert_eq!(h.rescued_text("a.rs"), None, "паника {has_panic}");
        }
    }
}

/// Текст правили во время записи, и паника до её итога сохранила эту правку в аварийной копии:
/// копия остаётся.
#[test]
fn rescue_of_the_edit_made_during_the_write_stays() {
    for is_order_reversed in [false, true] {
        let mut h = window_with_rescue(is_order_reversed);
        h.key("Enter");
        h.settle();
        h.key("Ctrl+S");
        let finished_works = h.run_works();
        h.key("x");
        let edited_text = h.text("a.rs");
        h.exec.handle_internal_panic();
        h.finish(finished_works);
        h.settle();
        assert!(h.is_dirty("a.rs"));
        assert_eq!(
            h.rescued_text("a.rs").as_deref(),
            Some(edited_text.as_str())
        );
    }
}

/// Сеанс восстанавливается один раз: вкладки из повторного ответа не открываются.
#[test]
fn second_answer_of_the_session_read_is_dropped() {
    in_both_orders(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        let answer =
            crate::exec::work::Answer::Fresh(Ok(Box::new(crate::session::msg::SavedSession {
                tabs: TabOrder {
                    panes: vec![PaneTabs {
                        tabs: vec![h.path("b.rs")],
                        ..PaneTabs::default()
                    }],
                    ..TabOrder::default()
                },
                ..Default::default()
            })));
        h.exec.send(SessionMsg::Read { root, answer });
        h.settle();
        assert_eq!(h.tabs(), "!|");
    });
}

/// В сеанс записаны спрятанная панель файлов, доля двух панелей и кодировка текста.
#[test]
fn hidden_panel_share_and_encoding_are_written() {
    for is_order_reversed in [false, true] {
        let session_text = "tab <проект>/a.rs\nside <проект>/b.rs\nshown <проект>/a.rs\n\
                    other <проект>/b.rs\nshare 0.3\nencoding windows-1251 <проект>/a.rs\n";
        let mut h = window_with_session(PROJECT_FILES, session_text, is_order_reversed);
        h.settle();
        h.key("Alt+1");
        h.key("Alt+1");
        h.settle();
        assert_eq!(
            *h.see::<crate::layout::view::FilesPanelWidth>(&()).unwrap(),
            0.0
        );
        pass_save_deadline(&mut h);
        let saved_session = read_session(&h).unwrap();
        let file_path = h.path("a.rs").display().to_string();
        assert!(saved_session.contains("\nhidden\n"), "{saved_session}");
        assert!(
            saved_session.contains("\nsplits (right 0.3 * 0.7 *)\n"),
            "{saved_session}"
        );
        assert!(
            saved_session.contains(&format!("\nencoding windows-1251 {file_path}\n")),
            "{saved_session}"
        );
    }
}

/// Закрытых файлов больше предела: из прошлого сеанса забываются самые давние, а не первые по
/// алфавиту.
#[test]
fn oldest_places_of_a_long_session_are_forgotten() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let session_file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(session_file.parent().unwrap()).unwrap();
        // Имена идут против алфавита: самый давний файл - последний по нему.
        let count = MAX_REMEMBERED_FILES + 2;
        let names = (0..count).map(|number| format!("{:04}.rs", count - number));
        let paths: Vec<_> = names.map(|name| h.path(&name)).collect();
        let view_state =
            |path: &std::path::PathBuf| format!("place 0.1-0.1;0.0;0;0; {}\n", path.display());
        fs::write(
            &session_file,
            paths.iter().map(view_state).collect::<String>(),
        )
        .unwrap();
        assert_eq!(
            file_view_states(&fs::read(&session_file).unwrap()).len(),
            count
        );
        h.begin();
        let is_remembered = |path| h.see::<ClosedFileState>(path).is_some();
        let forgotten_paths: Vec<_> = (paths.iter().filter(|path| !is_remembered(path))).collect();
        assert_eq!(forgotten_paths, [&paths[0], &paths[1]]);
    }
}

/// Файл сеанса есть, но не читается: об этом сказано, и пустой сеанс его не затирает.
#[test]
fn unreadable_session_is_not_written_over() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let session_file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(&session_file).unwrap();
        h.begin();
        let (notice, _) = h.notice().expect("сообщение о сеансе");
        assert!(notice.contains("sessions"), "{notice}");
        h.open("a.rs", false);
        h.key("Right");
        pass_save_deadline(&mut h);
        assert!(session_file.is_dir(), "сеанс не тронут");
    }
}

/// О файле вкладки не узнать, есть ли он: вкладка не пропадает из сеанса, а удалённый файл из него
/// выпадает.
#[test]
fn tab_of_an_unavailable_file_stays_in_the_session() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let session_file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(session_file.parent().unwrap()).unwrap();
        // Ссылка на саму себя: отметка файла не читается.
        std::os::unix::fs::symlink(h.path("петля.rs"), h.path("петля.rs")).unwrap();
        let tab = |h: &Harness, name: &str| format!("tab {}\n", h.path(name).display());
        let (unavailable, deleted) = (tab(&h, "петля.rs"), tab(&h, "удалён.rs"));
        fs::write(
            &session_file,
            [&*tab(&h, "a.rs"), &unavailable, &deleted].concat(),
        )
        .unwrap();
        h.begin();
        assert_eq!(h.tabs(), "!*a.rs|");
        h.key("Right");
        pass_save_deadline(&mut h);
        let session_text = read_session(&h).unwrap();
        assert!(session_text.contains(&unavailable), "{session_text}");
        assert!(!session_text.contains(&deleted), "{session_text}");
        // Файл снова на месте: он открылся, и закрытая вкладка в сеанс не возвращается.
        fs::remove_file(h.path("петля.rs")).unwrap();
        h.rewrite("петля.rs", "снова здесь\n");
        h.open("петля.rs", false);
        h.close("петля.rs");
        h.key("Right");
        pass_save_deadline(&mut h);
        assert!(!read_session(&h).unwrap().contains(&unavailable));
    }
}

/// Последний файл сеанса не открылся: порядок вкладок прошлого сеанса больше ни на что не влияет.
#[test]
fn order_of_the_session_ends_with_its_last_unread_file() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        let root = h.see::<Project>(&()).unwrap().clone();
        let session_file = h.state_file("sessions").join(session_name(&root));
        fs::create_dir_all(session_file.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(h.path("петля.rs"), h.path("петля.rs")).unwrap();
        let tab = |name: &str| format!("tab {}\n", h.path(name).display());
        fs::write(
            &session_file,
            [tab("a.rs"), tab("b.rs"), tab("петля.rs")].concat(),
        )
        .unwrap();
        h.begin();
        h.close("a.rs");
        assert_eq!(h.tabs().matches(".rs").count(), 1);
        h.open("a.rs", false);
        let tabs = h.tabs();
        assert!(tabs.find("b.rs") < tabs.find("a.rs"), "{tabs}");
    }
}

/// Список недавних проектов не читается: он остаётся прежним, а не заменяется списком из одного
/// проекта.
#[test]
fn unreadable_recent_projects_are_not_written_over() {
    in_both_orders(FILES, |h| {
        let recent = h.state_file("recent");
        let too_large = MAX_STATE_FILE_SIZE + 1;
        let file = fs::File::options().write(true).open(&recent).unwrap();
        file.set_len(too_large).unwrap();
        let other_root = create_other_project(h);
        h.exec.send(SessionMsg::Open(other_root));
        h.settle();
        assert_eq!(fs::metadata(&recent).unwrap().len(), too_large);
    });
}

/// Сколько бы ни было недавних проектов, выбор директории виден в меню без прокрутки.
#[test]
fn folder_choice_is_seen_under_many_recent_projects() {
    in_both_orders(FILES, |h| {
        let recent = (0..20).map(|number| {
            let name = format!("p{number}");

            (std::path::PathBuf::from(format!("/{name}")), name)
        });
        let recent = crate::exec::work::Answer::Fresh(recent.collect::<Vec<_>>());
        h.resize(1000.0, 1400.0);
        h.exec.send(crate::session::msg::SessionMsg::Recent(recent));
        h.menu_button();
        h.settle();
        let menu =
            crate::exec::view::AreaKey::new(ComponentId::Popup, crate::exec::view::AreaId::Menu);
        let texts: Vec<String> = h.rows(&menu).into_iter().map(|(_, text)| text).collect();
        assert!(
            texts.contains(&pepe_ui::text::t(pepe_ui::text::UiText::OpenFolderDots).into()),
            "{texts:?}"
        );
        assert!(texts.contains(&"p5".into()), "{texts:?}");
    });
}
