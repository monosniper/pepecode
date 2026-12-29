//! Программа `pepe` как процесс: ключи, после которых она завершается без окна.

#![expect(clippy::disallowed_types, reason = "тест запускает саму программу")]

use std::process::{Command, Output};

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
