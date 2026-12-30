//! Связка ключей системы через программу `secret-tool`.

use std::{path::Path, time::Duration};

use crate::{
    infra::{failure::Failure, process},
    text::UiText,
};

/// Программа, без которой до связки ключей не добраться.
pub const PROGRAM: Option<&str> = Some(SECRET_TOOL);
const SECRET_TOOL: &str = "secret-tool";

/// Связка может быть заперта: тогда программа ждёт пароль в своём окошке.
const TIMEOUT: Duration = Duration::from_secs(60);

fn attributes(host: &str) -> [&str; 4] {
    ["service", "pepecode", "host", host]
}

/// Есть ли чем читать и писать секреты.
pub fn is_available() -> bool {
    process::tool(SECRET_TOOL, Path::new("")).is_some()
}

/// Секрет узла `host`; `None` - его нет или читать нечем, а ошибка - связка его не отдала.
pub fn read(host: &str) -> Result<Option<String>, Failure> {
    let Some(program) = process::tool(SECRET_TOOL, Path::new("")) else {
        return Ok(None);
    };
    let arguments = [&["lookup"][..], &attributes(host)].concat();
    let result = process::run(program, &arguments, None, None, TIMEOUT)?;

    stored(result.success, result.output, result.error_output.trim())
}

/// Что ответила связка. `lookup` отказывает и тогда, когда секрета нет, но причины при этом не
/// называет.
fn stored(is_success: bool, output: String, error: &str) -> Result<Option<String>, Failure> {
    match (is_success, error) {
        (true, _) => Ok(Some(output)),
        (false, "") => Ok(None),
        (false, error) => Err(Failure::new(UiText::KeyringRefused, error)),
    }
}

/// Записывает секрет узла `host` вместо прежнего.
pub fn save(host: &str, secret: &str) -> Result<(), Failure> {
    let label = format!("--label=PepeCode: {host}");
    let arguments = [&["store", &label][..], &attributes(host)].concat();
    // Секрет передаётся через stdin, чтобы его не было видно в списке процессов.
    let result = process::run(SECRET_TOOL, &arguments, None, Some(secret), TIMEOUT)?;

    match result.success {
        true => Ok(()),
        false => Err(Failure::new(
            UiText::KeyringRefused,
            result.error_output.trim(),
        )),
    }
}

/// Удаляет секрет узла `host`; если его и не было, это не ошибка.
pub fn remove(host: &str) -> Result<(), Failure> {
    let arguments = [&["clear"][..], &attributes(host)].concat();
    let result = process::run(SECRET_TOOL, &arguments, None, Some(""), TIMEOUT)?;

    removal_result(result.success, result.error_output.trim())
}

/// `clear` отказывает и тогда, когда удалять нечего, но причины при этом не называет.
fn removal_result(is_success: bool, error: &str) -> Result<(), Failure> {
    match is_success || error.is_empty() {
        true => Ok(()),
        false => Err(Failure::new(UiText::KeyringRefused, error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::util::{TempDir, is_rerun, write_program};

    #[test]
    fn locked_keyring_differs_from_a_missing_secret() {
        assert_eq!(stored(true, "x".into(), ""), Ok(Some("x".into())));
        assert_eq!(stored(false, String::new(), ""), Ok(None));
        assert_eq!(
            stored(false, String::new(), "locked"),
            Err(Failure::new(UiText::KeyringRefused, "locked"))
        );
    }

    #[test]
    fn secret_that_was_not_removed_is_an_error() {
        assert_eq!(removal_result(true, ""), Ok(()));
        assert_eq!(removal_result(false, ""), Ok(()), "удалять нечего");
        assert_eq!(
            removal_result(false, "locked"),
            Err(Failure::new(UiText::KeyringRefused, "locked"))
        );
    }

    /// Подставная программа записывает свои аргументы и ввод, а на `store` отказывает молча.
    #[test]
    fn program_gets_the_host_in_arguments_and_the_secret_in_input() {
        let name = "platform::linux::secrets::tests::\
                    program_gets_the_host_in_arguments_and_the_secret_in_input";
        let directory = TempDir::at(std::env::temp_dir().join("pepe-secret-tool"));
        let calls = directory.join("calls");
        write_program(
            &directory.join(SECRET_TOOL),
            &format!(
                "echo \"$* < $(cat)\" >> '{}'; [ \"$1\" != store ]",
                calls.display()
            ),
        );
        if !is_rerun(&format!("PATH={}:$PATH", directory.display()), name) {
            return;
        }
        assert!(is_available());
        assert_eq!(read("git.ru"), Ok(Some(String::new())));
        assert_eq!(save("git.ru", "тайна"), Err(UiText::KeyringRefused.into()));
        assert_eq!(remove("git.ru"), Ok(()));
        assert_eq!(
            std::fs::read_to_string(calls).unwrap(),
            "lookup service pepecode host git.ru < \n\
             store --label=PepeCode: git.ru service pepecode host git.ru < тайна\n\
             clear service pepecode host git.ru < \n"
        );
    }
}
