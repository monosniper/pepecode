//! Команда `pepe-next`: запуск окна.

// Макрос `log!`.
#[macro_use]
extern crate pepe_lib;

use std::{env, process::ExitCode};

use pepe_lib::{
    infra::{guard, log},
    session::projects,
};
use pepe_next::{
    texts::msg::{How, TextsMsg},
    world::{self, Launch},
};

fn main() -> ExitCode {
    let state = world::dirs();
    log::start(state.clone());
    guard::install();
    let launch = match Launch::parse(env::args_os().skip(1), || projects::last(state.as_deref())) {
        Ok(launch) => launch,
        Err(refused) => {
            eprintln!("{}", refused.0);

            return ExitCode::from(refused.1);
        }
    };
    log!("запуск {}: {launch:?}", env!("CARGO_PKG_VERSION"));
    let run = world::run(launch.root, state, |exec| {
        if let Some(path) = launch.file {
            let how = How {
                show: true,
                ..How::default()
            };
            exec.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    });
    if let Err(error) = &run {
        eprintln!("pepe-next: {error}");
        log!("завершение с ошибкой: {error}");
    }
    log::flush();

    if run.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
