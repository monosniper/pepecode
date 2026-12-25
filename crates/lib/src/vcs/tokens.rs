//! Токены серверов git. Хранит их связка ключей системы через программу `secret-tool`; в файл
//! настроек они не попадают. Без связки годится переменная окружения `GITLAB_TOKEN`.

use std::{env, time::Duration};

use crate::infra::process::{self, call};

/// Связка может быть заперта: тогда программа ждёт пароль в своём окошке.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Программа связки ключей; её пакет - в таблице проверки окружения.
pub const PROGRAM: &str = "secret-tool";

fn attributes(host: &str) -> [&str; 4] {
    ["service", "pepecode", "host", host]
}

/// Токен узла `host`; `None` - его нет.
pub fn token(host: &str) -> Option<String> {
    if host.is_empty() {
        return None;
    }
    let arguments = [&["lookup"][..], &attributes(host)].concat();
    let stored_token = call(PROGRAM, &arguments, None, None, TIMEOUT).ok();
    let from_environment = || env::var("GITLAB_TOKEN").ok();
    let is_known = |token: &String| !token.trim().is_empty();
    let token = (stored_token.filter(is_known)).or_else(|| from_environment().filter(is_known));

    token.map(|token| token.trim().to_owned())
}

/// Запоминает токен узла `host`, а пустой - забывает.
pub fn save_token(host: &str, token: &str) -> Result<(), String> {
    let label = format!("--label=PepeCode: {host}");
    let arguments = match token.is_empty() {
        true => [&["clear"][..], &attributes(host)].concat(),
        false => [&["store", &label][..], &attributes(host)].concat(),
    };
    // Токен передаётся через stdin, чтобы его не было видно в списке процессов.
    let result = process::run(PROGRAM, &arguments, None, Some(token), TIMEOUT)?;

    // `clear` отказывает и тогда, когда забывать нечего.
    match result.success || token.is_empty() {
        true => Ok(()),
        false => Err(result.error_output.trim().to_owned()),
    }
}
