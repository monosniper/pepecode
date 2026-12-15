//! Команда `pepe`: разбор аргументов и запуск окна.

// Макрос `log!`.
#[macro_use]
extern crate pepe_lib;

mod app;
mod chat;
mod chrome;
mod config;
mod editor;
mod files;
mod frame;
mod guard;
mod history;
mod infra;
mod keymap;
mod lang;
mod layout;
mod lsp;
#[cfg(feature = "measure")]
mod measure;
mod scenarios;
mod search;
mod session;
mod vcs;
mod viewers;

use pepe_lib::platform;
use pepe_ui::{paint, text, theme};

use crate::text::Phrase;
use std::{env, process::ExitCode};

fn main() -> ExitCode {
    #[cfg(feature = "measure")]
    if env::args_os()
        .nth(1)
        .is_some_and(|first| first == "--measure")
    {
        return measure::run();
    }
    infra::log::start(platform::state());
    infra::guard::install();
    let mut arguments = env::args_os().skip(1);
    let (path, base, label) = (arguments.next(), arguments.next(), arguments.next());
    log!("запуск {}: {path:?} {base:?}", env!("CARGO_PKG_VERSION"));
    // Второй аргумент - ревизия git, от которой окно показывает изменения: её полный хеш.
    let base = base.map(|base| base.to_string_lossy().into_owned());
    if let Some(base) = base.as_ref().filter(|base| !is_revision(base)) {
        eprintln!("{}", Phrase::NotRevision(&base));

        return ExitCode::from(2);
    }
    // Третий аргумент - подпись того, что просматривается: ветка или запрос на слияние.
    let label = label.map(|label| label.to_string_lossy().into_owned());
    let run = app::run(path.map(Into::into), base, label);
    if let Err(error) = &run {
        eprintln!("pepe: {error}");
        log!("завершение с ошибкой: {error}");
    }
    infra::log::flush();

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
