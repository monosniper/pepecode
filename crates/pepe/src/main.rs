//! Команда `pepe`: разбирает аргументы, читает настройки и открывает окно.

// Отсюда макрос `log!`.
#[macro_use]
extern crate pepe_lib;

use std::{env, ffi::OsString, process::ExitCode};

use pepe::{
    config::msg::ConfigMsg,
    exec::{ComponentId, Exec},
    layout::msg::LayoutMsg,
    session::msg::SessionMsg,
    status::msg::{Notice, Origin, StatusMsg},
    system::{self, ApplyFn, Launch, LeftReview, StartupTask},
    texts::msg::{OpenParams, TextsMsg},
    updates::{msg::UpdatesMsg, view::restart_arguments},
};
use pepe_lib::{
    config::settings,
    infra::{log, panics},
    lang::grammars,
    session::projects,
    updates::app_version::AppVersion,
    viewers::picture,
};
use pepe_ui::{
    draw::parts::Tone,
    text::{self, UiText},
};

/// Ищет запасные шрифты системы (эмодзи, CJK). Пока их нет, вместо таких символов рисуется
/// заглушка.
fn fonts() -> StartupTask {
    Box::new(|_| -> ApplyFn {
        let font_database = pepe_lib::platform::system_fonts();

        Box::new(move |exec| exec.system_fonts(&font_database))
    })
}

/// Значок приложения для заголовка окна и стартового экрана.
fn favicon() -> StartupTask {
    Box::new(|scale| -> ApplyFn {
        // Берём картинку крупнее нужного: при уменьшении соседние точки усредняются, и край выходит
        // чётким.
        let bytes: &[u8] = match scale > 1.5 {
            true => include_bytes!("../../../assets/icons/pepe-512.png"),
            false => include_bytes!("../../../assets/icons/pepe-256.png"),
        };
        let picture = picture::png(bytes).ok();

        Box::new(move |exec| {
            if let Some(picture) = picture {
                exec.send(LayoutMsg::Favicon(picture));
            }
        })
    })
}

/// Говорит, что установленные грамматики устарели.
fn grammar_check() -> StartupTask {
    Box::new(|_| -> ApplyFn {
        let are_outdated = grammars::are_outdated();

        Box::new(move |exec| {
            if are_outdated {
                let origin = Origin::new(ComponentId::Highlighting, UiText::InstallGrammars);
                let notice = Notice::failure(origin, UiText::GrammarsOutdated);
                exec.send(StatusMsg::Notify(notice));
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
    let system_language = pepe_lib::platform::ui_language();
    text::set_language(system_language);
    // Ключи не трогают ни журнала, ни каталогов: `--version` спрашивают и у версии, которую ещё не
    // поставили.
    let mut arguments: Vec<OsString> = env::args_os().skip(1).collect();
    let is_debug = system::take_debug_flag(&mut arguments);
    if let Some(answer) = system::flag_answer(arguments.first().map(OsString::as_os_str)) {
        return match answer {
            Ok(text) => {
                println!("{text}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}", error.0);
                ExitCode::from(error.1)
            }
        };
    }
    let (config, state) = system::dirs();
    log::set_debug(is_debug);
    log::start(state.clone());
    panics::install();
    let settings_file = config.map(|config| config.join("settings.conf"));
    let (mut settings, mut problems) = settings::load(settings_file.as_deref());
    if text::set_language(settings.ui_language.resolve(system_language)) {
        // Ошибки в файле говорят на его языке.
        (settings, problems) = settings::load(settings_file.as_deref());
    }
    let launch = match Launch::parse(arguments, || projects::last(state.as_deref())) {
        Ok(launch) => launch,
        Err(error) => {
            eprintln!("{}", error.0);

            return ExitCode::from(error.1);
        }
    };
    log!("запуск {}: {launch:?}", AppVersion::current());
    for problem in problems.iter().chain(&settings.unknown_keys) {
        log!("{problem}");
    }
    let log_path = state.as_ref().map(|state| state.join("pepe.log"));
    let home = pepe_lib::platform::home();
    let display_path = (settings_file.as_deref())
        .map(|settings_file| {
            pepe_lib::infra::dirs::shorten_home(settings_file, &home.clone().unwrap_or_default())
        })
        .unwrap_or_default();
    let arguments = Box::new(|exec: &Exec| restart_arguments(&exec.views()));
    let result = system::run(
        launch.root,
        state,
        vec![favicon(), fonts(), grammar_check()],
        |exec| {
            exec.send(ConfigMsg::Settings(Box::new(settings)));
            exec.send(ConfigMsg::SettingsPath {
                file: settings_file,
                home,
                display_path,
            });
            if let Some(problem) = problems.into_iter().next() {
                let origin = Origin::new(ComponentId::Config, UiText::Settings);
                exec.send(StatusMsg::Notify(Notice::new(origin, Tone::Plain, problem)));
            }
            exec.send(UpdatesMsg::Start);
            if let Some(path) = log_path {
                exec.send(StatusMsg::Journal(path));
            }
            match launch.review {
                LeftReview::Skip => {}
                LeftReview::Remembered => exec.send(SessionMsg::RestoreReview(None)),
                LeftReview::Link(link) => exec.send(SessionMsg::RestoreReview(Some(link))),
            }
            if let Some(path) = launch.file {
                let params = OpenParams {
                    show: true,
                    ..OpenParams::default()
                };
                exec.send(TextsMsg::Open {
                    path,
                    at: None,
                    params,
                });
            }
        },
        arguments,
    );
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
