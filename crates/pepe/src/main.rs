//! Команда `pepe`: разбирает аргументы, читает настройки и открывает окно.

// Отсюда макрос `log!`.
#[macro_use]
extern crate pepe_lib;

use std::{env, process::ExitCode};

use pepe::{
    config::msg::ConfigMsg,
    layout::msg::LayoutMsg,
    servers::msg::ServersMsg,
    session::msg::SessionMsg,
    status::msg::StatusMsg,
    system::{self, ApplyFn, Launch, StartupTask},
    texts::msg::{OpenParams, TextsMsg},
    vcs::msg::VcsMsg,
};
use pepe_lib::{
    config::settings,
    infra::{log, panics},
    platform,
    session::projects,
    viewers::picture,
};

/// Ищет запасные шрифты системы (эмодзи, CJK). Пока их нет, вместо таких символов рисуется
/// заглушка.
fn fonts() -> StartupTask {
    Box::new(|_| -> ApplyFn {
        let font_database = platform::system_fonts();

        Box::new(move |exec| exec.system_fonts(&font_database))
    })
}

/// Читает значок приложения из установленной темы значков. Если его нет, заголовок остаётся без
/// значка.
fn favicon() -> StartupTask {
    Box::new(|scale| -> ApplyFn {
        // Берём картинку крупнее нужного: при уменьшении соседние точки усредняются, и край выходит
        // чётким.
        let size = if scale > 1.5 { 512 } else { 256 };
        let path = format!("icons/hicolor/{size}x{size}/apps/pepe.png");
        let picture = platform::data_home().and_then(|data| picture::open(&data.join(path)).ok());

        Box::new(move |exec| {
            if let Some(picture) = picture {
                exec.send(LayoutMsg::Favicon(picture));
            }
        })
    })
}

fn main() -> ExitCode {
    #[cfg(feature = "measure")]
    if env::args_os()
        .nth(1)
        .is_some_and(|first| first == "--measure")
    {
        return pepe::measure::run();
    }
    let (config, state) = system::dirs();
    log::start(state.clone());
    panics::install();
    let launch = match Launch::parse(env::args_os().skip(1), || projects::last(state.as_deref())) {
        Ok(launch) => launch,
        Err(error) => {
            eprintln!("{}", error.0);

            return ExitCode::from(error.1);
        }
    };
    log!("запуск {}: {launch:?}", env!("CARGO_PKG_VERSION"));
    let settings_file = config.map(|config| config.join("settings.conf"));
    let (settings, problems) = settings::load(settings_file.as_deref());
    for problem in &problems {
        log!("{problem}");
    }
    let log_path = state.as_ref().map(|state| state.join("pepe.log"));
    let home = pepe_lib::platform::home();
    let display_path = (settings_file.as_deref())
        .map(|settings_file| {
            pepe_lib::infra::dirs::shorten_home(settings_file, &home.clone().unwrap_or_default())
        })
        .unwrap_or_default();
    let result = system::run(launch.root, state, vec![favicon(), fonts()], |exec| {
        exec.send(ConfigMsg::Settings(Box::new(settings)));
        exec.send(ConfigMsg::SettingsPath {
            file: settings_file,
            home,
            shown: display_path,
        });
        if let Some(problem) = problems.into_iter().next() {
            exec.send(StatusMsg::Show(problem));
        }
        if let Some(base) = launch.base {
            exec.send(ServersMsg::Review);
            exec.send(SessionMsg::Review);
            let label = launch.label;
            exec.send(VcsMsg::ReviewWindow { base, label });
        }
        if let Some(path) = log_path {
            exec.send(StatusMsg::Journal(path));
        }
        if let Some(path) = launch.file {
            let params = OpenParams {
                show: true,
                ..OpenParams::default()
            };
            exec.send(TextsMsg::Open {
                path,
                at: None,
                how: params,
            });
        }
    });
    if let Err(error) = &result {
        eprintln!("pepe: {error}");
        log!("завершение с ошибкой: {error}");
    }
    log::flush();

    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
