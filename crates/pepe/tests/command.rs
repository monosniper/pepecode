//! Программа `pepe` как процесс: ключи, после которых она завершается без окна.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "тест запускает саму программу и пишет её настройки"
)]

use std::{
    path::Path,
    process::{Command, Output},
};

use pepe_lib::lang::{grammars, languages::Language};

fn answer(flag: &str, locale: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pepe"))
        .arg(flag)
        .env("LC_ALL", locale)
        .output()
        .expect("программа не запустилась")
}

/// Ответ идёт в вывод, отказ - в вывод ошибок с кодом 2, оба на языке системы.
#[test]
fn flags_are_answered_in_the_language_of_the_system() {
    let version = answer("--version", "ru_RU.UTF-8");
    assert!(version.status.success());
    let version = String::from_utf8(version.stdout).unwrap();
    let number = version
        .strip_prefix("pepe ")
        .and_then(|it| it.split_whitespace().next());
    assert_eq!(number, Some(env!("CARGO_PKG_VERSION")), "{version}");
    let (russian, english) = (answer("--x", "ru_RU.UTF-8"), answer("--x", "en_US.UTF-8"));
    for refusal in [&russian, &english] {
        assert_eq!(refusal.status.code(), Some(2));
        assert!(refusal.stdout.is_empty());
        assert!(String::from_utf8_lossy(&refusal.stderr).contains("--x"));
    }
    assert_ne!(russian.stderr, english.stderr);
}

/// Отказ открыть то, о чём просят, - на языке из настроек, а не системы.
#[test]
fn refused_launch_speaks_the_language_of_the_settings() {
    let name = format!("launch-language-{}", std::process::id());
    let directory = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let (config, state) = (directory.join("config"), directory.join("state"));
    std::fs::create_dir_all(config.join("pepe")).unwrap();
    let refusal = |settings: &str| {
        std::fs::write(config.join("pepe/settings.conf"), settings).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_pepe"))
            .args(["a", "b"])
            .env("LC_ALL", "ru_RU.UTF-8")
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_STATE_HOME", &state)
            .output()
            .expect("программа не запустилась");
        assert_eq!(output.status.code(), Some(2));

        String::from_utf8(output.stderr).unwrap()
    };
    let (of_system, chosen) = (refusal(""), refusal("ui_language = en\n"));
    std::fs::remove_dir_all(&directory).unwrap();
    assert!(of_system.starts_with("pepe: b: "), "{of_system}");
    assert!(
        chosen.starts_with("pepe: b: ") && chosen.is_ascii(),
        "{chosen}"
    );
    assert_ne!(of_system, chosen);
}

/// Сборка кладёт рядом с программой грамматики всех языков, и каждая - той версии, что в описании.
#[test]
fn grammars_of_every_language_lie_next_to_the_program() {
    let directory = Path::new(env!("CARGO_BIN_EXE_pepe")).with_file_name("grammars");
    for (rules, _) in Language::grammars() {
        if let Err(error) = grammars::installed(&directory, rules) {
            panic!("{}: {}", rules.name, error.full_text());
        }
    }
}
