mod app;
mod clipboard;
mod paint;
mod save;
mod scroll;

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let Some(path) = env::args_os().nth(1) else {
        eprintln!("usage: pepe <path>");

        return ExitCode::from(2);
    };
    match app::run(path.into()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pepe: {error}");

            ExitCode::FAILURE
        }
    }
}
