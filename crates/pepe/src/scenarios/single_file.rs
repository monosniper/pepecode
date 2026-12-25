//! Сценарии окна с одним файлом без проекта: нет ни дерева файлов, ни поиска по проекту, ни
//! сервера языка, а директория открывается в том же окне.

use std::path::PathBuf;

use pepe_ui::draw::parts::Tone;
use pepe_ui::text::{UiText, t};

use super::{
    claude_chats::send_message,
    harness::{HEIGHT, Harness, WIDTH, window},
};
use crate::{
    config::view::Language,
    exec::view::Project,
    layout::view::FilesPanelWidth,
    search::view::Prompt,
    texts::msg::{OpenParams, TextsMsg},
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\nbeta\n"), ("p1/b.rs", "beta\n")];

/// Окно, запущенное с файлом `a.rs` вне репозитория.
fn in_single_file_window(scenario: impl Fn(&mut Harness)) {
    for is_order_reversed in [false, true] {
        let dir = Harness::folder(FILES);
        let mut h = Harness::with_root(
            dir,
            PathBuf::new(),
            window(WIDTH, HEIGHT),
            is_order_reversed,
        );
        h.begin();
        h.exec.send(TextsMsg::Open {
            path: h.path("a.rs"),
            at: None,
            params: OpenParams {
                show: true,
                ..OpenParams::default()
            },
        });
        h.settle();
        assert_eq!(h.text("a.rs"), "alpha\nbeta\n");
        scenario(&mut h);
    }
}

fn panel_width(h: &Harness) -> f32 {
    *h.see::<FilesPanelWidth>(&()).unwrap()
}

#[test]
fn file_without_a_project_has_no_tree_search_or_server() {
    in_single_file_window(|h| {
        assert_eq!(panel_width(h), 0.0, "дерева файлов нет");
        assert_eq!(h.servers(), [], "сервер языка не запущен");
        for shortcut in ["Ctrl+Shift+F", "Ctrl+Shift+R", "Ctrl+Shift+N"] {
            h.key("Down");
            h.key(shortcut);
            h.settle();
            assert!(h.see::<Prompt>(&()).is_none(), "{shortcut}");
            assert_eq!(h.notice(), Some((t(UiText::NoProject), Tone::Plain)));
        }
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs").matches('x').count(), 1);
    });
}

#[test]
fn definition_without_a_project_tells_there_is_no_folder() {
    in_single_file_window(|h| {
        h.key("Ctrl+B");
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::NoProject), Tone::Plain)));
        assert_eq!(h.servers(), []);
    });
}

#[test]
fn folder_opened_from_a_single_file_becomes_the_project_of_the_window() {
    in_single_file_window(|h| {
        h.choose_folder(Some(h.path("p1")));
        h.key("Ctrl+O");
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&h.path("p1")));
        assert!(h.launched().is_empty(), "директория открыта в том же окне");
        assert!(panel_width(h) > 0.0);
        h.exec.send(TextsMsg::Open {
            path: h.path("p1/b.rs"),
            at: None,
            params: OpenParams {
                show: true,
                ..OpenParams::default()
            },
        });
        h.settle();
        assert_eq!(h.servers(), [Language::Rust]);
        h.key("Ctrl+Shift+F");
        assert!(h.see::<Prompt>(&()).is_some());
    });
}

#[test]
fn chat_without_a_project_starts_in_the_folder_of_the_file() {
    in_single_file_window(|h| {
        send_message(h, "сделай");
        let start = h.started_chats().pop().expect("чат запущен");
        assert_eq!(start.root, *h.path("a.rs").parent().unwrap());
    });
}
