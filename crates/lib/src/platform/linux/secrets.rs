//! Связка ключей системы через программу `secret-tool`.

use std::{path::Path, time::Duration};

use crate::infra::process;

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

/// Секрет узла `host`; ошибка - его нет или связка не ответила.
pub fn read(host: &str) -> Result<String, String> {
    let arguments = [&["lookup"][..], &attributes(host)].concat();

    process::call(SECRET_TOOL, &arguments, None, None, TIMEOUT)
}

/// Записывает секрет узла `host` вместо прежнего.
pub fn save(host: &str, secret: &str) -> Result<(), String> {
    let label = format!("--label=PepeCode: {host}");
    let arguments = [&["store", &label][..], &attributes(host)].concat();
    // Секрет передаётся через stdin, чтобы его не было видно в списке процессов.
    let result = process::run(SECRET_TOOL, &arguments, None, Some(secret), TIMEOUT)?;

    match result.success {
        true => Ok(()),
        false => Err(result.error_output.trim().to_owned()),
    }
}

/// Удаляет секрет узла `host`; если его и не было, это не ошибка.
pub fn remove(host: &str) -> Result<(), String> {
    let arguments = [&["clear"][..], &attributes(host)].concat();
    let result = process::run(SECRET_TOOL, &arguments, None, Some(""), TIMEOUT)?;

    removal_result(result.success, result.error_output.trim())
}

/// `clear` отказывает и тогда, когда удалять нечего, но причины при этом не называет.
fn removal_result(is_success: bool, error: &str) -> Result<(), String> {
    match is_success || error.is_empty() {
        true => Ok(()),
        false => Err(error.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::util::{TempDir, is_rerun, write_program};

    #[test]
    fn secret_that_was_not_removed_is_an_error() {
        assert_eq!(removal_result(true, ""), Ok(()));
        assert_eq!(removal_result(false, ""), Ok(()), "удалять нечего");
        assert_eq!(removal_result(false, "locked"), Err("locked".into()));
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
        assert_eq!(read("git.ru").as_deref(), Ok(""));
        assert_eq!(save("git.ru", "тайна"), Err(String::new()));
        assert_eq!(remove("git.ru"), Ok(()));
        assert_eq!(
            std::fs::read_to_string(calls).unwrap(),
            "lookup service pepecode host git.ru < \n\
             store --label=PepeCode: git.ru service pepecode host git.ru < тайна\n\
             clear service pepecode host git.ru < \n"
        );
    }
}
