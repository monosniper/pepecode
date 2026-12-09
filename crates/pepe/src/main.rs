//! Команда `pepe`: разбор аргументов и запуск окна.

// Макрос `log!` виден модулям, объявленным ниже.
#[macro_use]
mod log;

mod app;
mod archive;
mod chat;
mod clipboard;
mod connections;
mod dirs;
mod docblock;
mod folder_dialog;
mod fuzzy;
mod git;
mod grammars;
mod guard;
mod lsp;
use pepe_ui::markdown;
use pepe_ui::paint;
mod branch_review;
mod pdf;
mod picture;
mod preview;
mod process;
mod proxy;
mod rescue;
mod save;
mod scroll;
mod semantic_tokens;
mod settings;
mod syntax;
mod work_queue;
use pepe_ui::theme;
mod url;
mod util;
mod video;
mod watch;

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    log::start();
    guard::install();
    let mut arguments = env::args_os().skip(1);
    let (path, base, label) = (arguments.next(), arguments.next(), arguments.next());
    log!("запуск {}: {path:?} {base:?}", env!("CARGO_PKG_VERSION"));
    // Второй аргумент - ревизия git, от которой окно показывает изменения: её полный хеш.
    let base = base.map(|base| base.to_string_lossy().into_owned());
    if let Some(base) = base.as_ref().filter(|base| !is_revision(base)) {
        eprintln!("pepe: второй аргумент \"{base}\" - не ревизия git: нужен хеш коммита");

        return ExitCode::from(2);
    }
    // Третий аргумент - подпись того, что просматривается: ветка или запрос на слияние.
    let label = label.map(|label| label.to_string_lossy().into_owned());
    let run = app::run(path.map(Into::into), base, label);
    if let Err(error) = &run {
        eprintln!("pepe: {error}");
        log!("завершение с ошибкой: {error}");
    }
    log::flush();

    if run.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Хеш коммита: 40 или 64 шестнадцатеричных знака.
fn is_revision(base: &str) -> bool {
    matches!(base.len(), 40 | 64) && base.bytes().all(|byte| byte.is_ascii_hexdigit())
}
