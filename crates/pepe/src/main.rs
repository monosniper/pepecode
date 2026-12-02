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
    let mut arguments = env::args_os().skip(1);
    let (path, base) = (arguments.next(), arguments.next());
    log!("запуск {}: {path:?} {base:?}", env!("CARGO_PKG_VERSION"));
    // Второй аргумент - ревизия git, от которой окно показывает изменения.
    let base = base.map(|base| base.to_string_lossy().into_owned());
    let run = app::run(path.map(Into::into), base);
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
