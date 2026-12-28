//! Токены серверов git. Хранит их связка ключей системы через программу `secret-tool`; в файл
//! настроек они не попадают. Для узла из настроек без связки годится переменная окружения
//! `GITLAB_TOKEN`.

use std::{env, path::Path, time::Duration};

use crate::infra::process;

/// Связка может быть заперта: тогда программа ждёт пароль в своём окошке.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Программа связки ключей; её пакет - в таблице проверки окружения.
pub const PROGRAM: &str = "secret-tool";

fn attributes(host: &str) -> [&str; 4] {
    ["service", "pepecode", "host", host]
}

/// Токен узла `host`; `None` - его нет, а ошибка - связка его не отдала. `is_configured` - узел
/// назван в настройках: только ему достаётся токен из переменной окружения, потому что в ней не
/// сказано, чей он.
pub fn token(host: &str, is_configured: bool) -> Result<Option<String>, String> {
    if host.is_empty() {
        return Ok(None);
    }
    let stored_token = match process::tool(PROGRAM, Path::new("")) {
        Some(program) => {
            let arguments = [&["lookup"][..], &attributes(host)].concat();
            let output = process::run(program, &arguments, None, None, TIMEOUT)?;

            stored(output.success, output.output, output.error_output.trim())?
        }
        None => None,
    };

    Ok(choose(stored_token, is_configured, || {
        env::var("GITLAB_TOKEN").ok()
    }))
}

/// Что ответила связка. `lookup` отказывает и тогда, когда токена нет, но причины при этом не
/// называет.
fn stored(is_success: bool, output: String, error: &str) -> Result<Option<String>, String> {
    match (is_success, error) {
        (true, _) => Ok(Some(output)),
        (false, "") => Ok(None),
        (false, error) => Err(error.to_owned()),
    }
}

/// Токен из связки, а для узла из настроек без него - из окружения.
fn choose(
    stored_token: Option<String>,
    is_configured: bool,
    from_environment: impl FnOnce() -> Option<String>,
) -> Option<String> {
    let known = |token: String| Some(token.trim().to_owned()).filter(|token| !token.is_empty());
    let from_environment = || is_configured.then(from_environment).flatten();

    (stored_token.and_then(known)).or_else(|| from_environment().and_then(known))
}

/// Запоминает токен узла `host`, а пустой - забывает.
pub fn save_token(host: &str, token: &str) -> Result<(), String> {
    // Без программы записывать токены было нечем, поэтому и забывать нечего.
    if token.is_empty() && process::tool(PROGRAM, Path::new("")).is_none() {
        return Ok(());
    }
    let label = format!("--label=PepeCode: {host}");
    let arguments = match token.is_empty() {
        true => [&["clear"][..], &attributes(host)].concat(),
        false => [&["store", &label][..], &attributes(host)].concat(),
    };
    // Токен передаётся через stdin, чтобы его не было видно в списке процессов.
    let result = process::run(PROGRAM, &arguments, None, Some(token), TIMEOUT)?;

    save_result(token, result.success, result.error_output.trim())
}

/// `clear` отказывает и тогда, когда забывать нечего, но причины при этом не называет.
fn save_result(token: &str, is_success: bool, error: &str) -> Result<(), String> {
    match is_success || (token.is_empty() && error.is_empty()) {
        true => Ok(()),
        false => Err(error.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_from_the_environment_is_only_for_the_configured_host() {
        let environment = || Some(" env\n".to_owned());
        assert_eq!(choose(None, true, environment), Some("env".into()));
        assert_eq!(choose(None, false, environment), None);
        for is_configured in [true, false] {
            let stored_token = Some("own\n".into());
            assert_eq!(
                choose(stored_token, is_configured, environment),
                Some("own".into())
            );
        }
        assert_eq!(choose(Some("\n".into()), false, environment), None);
    }

    #[test]
    fn locked_keyring_differs_from_a_missing_token() {
        assert_eq!(stored(true, "x".into(), ""), Ok(Some("x".into())));
        assert_eq!(stored(false, String::new(), ""), Ok(None));
        assert_eq!(stored(false, String::new(), "locked"), Err("locked".into()));
    }

    #[test]
    fn keyring_that_kept_the_token_is_an_error() {
        assert_eq!(save_result("", true, ""), Ok(()));
        assert_eq!(save_result("", false, ""), Ok(()), "забывать нечего");
        assert_eq!(save_result("", false, "locked"), Err("locked".into()));
        assert_eq!(save_result("x", false, ""), Err(String::new()));
    }
}
