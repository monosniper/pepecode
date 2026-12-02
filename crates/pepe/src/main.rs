mod app;
mod clipboard;
mod dialog;
mod paint;
mod save;
mod scroll;

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    match app::run(env::args_os().nth(1).map(Into::into)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pepe: {error}");

            ExitCode::FAILURE
        }
    }
}
