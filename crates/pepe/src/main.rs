// Макрос `log!` виден модулям, объявленным ниже.
#[macro_use]
mod log;

mod app;
mod clipboard;
mod dialog;
mod git;
mod paint;
mod picture;
mod save;
mod scroll;
mod settings;
mod syntax;
mod theme;

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    log::start();
    let path = env::args_os().nth(1);
    log!("запуск {}: {path:?}", env!("CARGO_PKG_VERSION"));
    let run = app::run(path.map(Into::into));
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
