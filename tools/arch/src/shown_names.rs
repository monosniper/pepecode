//! Правило 13: имя файла показывается через `pepe_core::shown_name`. Перевод пути в строку
//! средствами стандартной библиотеки теряет байты не из UTF-8, а перевод строки и знаки
//! направления письма оставляет как есть.

use std::path::Path;

use quote::ToTokens;

use crate::Finding;
use crate::bounds::{flatten_tokens, token_positions};
use crate::labels::sources;

const RULE: &str = "Н13";

/// Где путь показывают.
const CHECKED: &[&str] = &["crates/pepe/src", "crates/ui/src"];

/// Чем переводят путь в строку.
const LOSSY: &[&[&str]] = &[&[".", "to_string_lossy", "("], &[".", "display", "(", ")"]];

/// Макросы журнала: в нём путь записан как в сообщениях других программ.
const LOGS: &[&str] = &["log", "debug_log"];

/// Файлы, где путь переводят в строку не для показа: файл и причина.
const ALLOWED: &[(&str, &str)] = &[
    ("crates/pepe/src/changes/index.rs", GIT_PATH),
    ("crates/pepe/src/diffs/comparison.rs", GIT_PATH),
    ("crates/pepe/src/diffs/history.rs", GIT_PATH),
    ("crates/pepe/src/vcs/lfs.rs", GIT_PATH),
    ("crates/pepe/src/vcs/lines.rs", GIT_PATH),
    ("crates/pepe/src/vcs/request_panel.rs", GIT_PATH),
    ("crates/pepe/src/vcs/review.rs", GIT_PATH),
    ("crates/pepe/src/vcs/view.rs", GIT_PATH),
];
const GIT_PATH: &str = "путь от корня репозитория, который git получает строкой";

pub fn check(root: &Path, errors: &mut Vec<Finding>) -> Result<(), String> {
    for directory in CHECKED {
        for (path, syntax) in sources(root, directory)? {
            // Замеры печатают в терминал и пользователю не видны.
            if ALLOWED.iter().any(|(file, _)| *file == path) || path.contains("/measure/") {
                continue;
            }
            let mut tokens = Vec::new();
            flatten_tokens(syntax.to_token_stream(), &mut tokens);
            check_tokens(&path, &without_logs(tokens), errors);
        }
    }

    Ok(())
}

/// Лексемы без вызовов журнала.
fn without_logs(tokens: Vec<(String, usize)>) -> Vec<(String, usize)> {
    let mut kept = Vec::with_capacity(tokens.len());
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        let is_log = LOGS.contains(&&*token.0) && tokens.peek().is_some_and(|(it, _)| it == "!");
        kept.push(token);
        if !is_log {
            continue;
        }
        let mut depth = 0;
        for (token, _) in tokens.by_ref() {
            match &*token {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
            if depth == 0 && token == ")" {
                break;
            }
        }
    }

    kept
}

fn check_tokens(path: &str, tokens: &[(String, usize)], errors: &mut Vec<Finding>) {
    for pattern in LOSSY {
        for index in token_positions(tokens, pattern) {
            let text = format!("имя показано мимо shown_name: {}()", pattern[1]);
            errors.push(Finding::new(RULE, path, tokens[index + 1].1, text));
        }
    }
}
