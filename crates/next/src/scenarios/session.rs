//! Сеанс: запись по сроку и на выходе, окно, недавние, смена проекта с вопросом, спасённое.

use std::{fs, path::Path, time::Duration};

use pepe_lib::session::{
    places::places,
    projects::{parse, session_name},
    rescue_files,
};

use super::harness::{Harness, both};
use crate::{
    exec::{Part, view::Project},
    session::msg::SessionMsg,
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
    h.wait(2000);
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
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("Right");
        h.settle();
        h.wait(1900);
        h.settle();
        assert_eq!(session(h), None, "срок ещё не пришёл");
        h.wait(100);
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
    both(FILES, |h| {
        h.wait(5000);
        h.settle();
        assert_eq!(state(h, "window"), None);
        assert!(h.exec.sleep_until().is_none());
    });
}

#[test]
fn window_that_changed_only_its_size_is_kept_and_survives_a_crash() {
    both(FILES, |h| {
        h.resize(600.0, 300.0);
        due(h);
        assert_eq!(state(h, "window").as_deref(), Some("600 300"));
        for _ in 0..3 {
            h.exec.stumbled();
        }
        assert!(h.exec.crashed());
        assert_eq!(state(h, "window").as_deref(), Some("600 300"));
    });
}

#[test]
fn exit_waits_for_the_write_of_the_session() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.settle();
        h.close_button();
        assert!(!h.exec.closed(), "запись сеанса ещё идёт");
        assert_eq!(session(h), None);
        h.settle();
        assert!(h.exec.closed());
        let a = h.path("a.rs").display().to_string();
        assert!(session(h).unwrap().contains(&format!("tab {a}\n")));
    });
}

#[test]
fn project_change_keeps_the_session_of_the_previous_project_under_its_own_name() {
    both(FILES, |h| {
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
    both(FILES, |h| {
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
fn panic_of_the_guard_keeps_the_project() {
    both(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.key("x");
        h.exec.send(SessionMsg::Open(other(h)));
        h.settle();
        h.exec.fell(Part::Guard);
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert_eq!(h.text("a.rs"), "xalpha\n");
    });
}

/// Спасённое после сбоя для файла `name` проекта сценария.
fn rescue(h: &Harness, name: &str, text: &str) {
    let root = h.see::<Project>(&()).unwrap();
    let dir = h.state_file("recovery").join(session_name(root));
    rescue_files::write(&dir, &h.path(name), text).unwrap();
}

/// Окно с найденным спасённым `правка` для `a.rs`.
fn rescued(reversed: bool) -> Harness {
    let mut h = Harness::unstarted(FILES, reversed);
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
    both(FILES, |h| {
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
fn rescued_is_kept_while_the_question_is_not_answered() {
    for reversed in [false, true] {
        let mut h = rescued(reversed);
        h.exec.fell(Part::Popup);
        h.settle();
        assert_eq!(h.rescued("a.rs").as_deref(), Some("правка\n"));
    }
}

#[test]
fn places_of_closed_files_are_kept_in_the_session() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.key("End");
        h.close("a.rs");
        h.settle();
        due(h);
        let text = session(h).unwrap();
        let kept = places(text.as_bytes());
        assert_eq!(kept.len(), 1, "{text}");
        assert_eq!(kept[0].0, h.path("a.rs"));
        assert_eq!(kept[0].1.carets[0].1.column, 5);
    });
}

#[test]
fn closed_places_of_the_previous_project_are_not_its_successors() {
    both(FILES, |h| {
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
    both(FILES, |h| {
        let root = h.see::<Project>(&()).unwrap().clone();
        let name = Path::new("sessions").join(session_name(&root));
        let file = h.state_file(name.to_str().unwrap());
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let a = h.path("a.rs").display().to_string();
        fs::write(&file, format!("place 0.0-0.3;0.0;0;0; {a}\n")).unwrap();
        let other = other(h);
        let answer = crate::exec::work::Answer::Fresh(Some(fs::read(&file).unwrap()));
        h.exec.send(SessionMsg::Open(other));
        h.settle();
        h.exec.send(SessionMsg::Read { root, answer });
        h.key("F9");
        due(h);
        assert!(!session(h).unwrap_or_default().contains("place"));
    });
}

#[test]
fn write_of_the_session_survives_a_panic_of_its_owner() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.settle();
        h.key("F9");
        h.tick(Duration::from_secs(2));
        h.exec.wake();
        h.exec.fell(Part::Session);
        h.settle();
        assert!(session(h).is_some());
    });
}

#[test]
fn fallen_write_of_the_state_leaves_the_editor_whole() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.state_falls(false, true);
        h.key("Right");
        due(h);
        assert_eq!(session(h), None);
        h.state_falls(false, false);
        h.key("Right");
        due(h);
        assert!(session(h).is_some());
        h.check();
    });
}

#[test]
fn fallen_read_of_the_session_reads_an_empty_one() {
    for reversed in [false, true] {
        let mut h = Harness::unstarted(FILES, reversed);
        h.state_falls(true, false);
        h.begin();
        h.state_falls(false, false);
        h.exec.send(crate::texts::msg::TextsMsg::Open {
            path: h.path("a.rs"),
            at: None,
            how: crate::texts::msg::How {
                show: true,
                ..Default::default()
            },
        });
        h.key("Right");
        due(&mut h);
        assert!(session(&h).is_some(), "сеанс пишется поверх");
    }
}
