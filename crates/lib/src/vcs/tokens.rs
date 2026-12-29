//! Токены серверов git. Хранит их связка ключей системы (`platform::secrets`); в файл настроек они
//! не попадают. Для узла из настроек без связки годится переменная окружения `GITLAB_TOKEN`.

use std::env;

use crate::{infra::failure::Failure, platform::secrets};

/// Токен узла `host`; `None` - его нет, а ошибка - связка его не отдала. `is_configured` - узел
/// назван в настройках: только ему достаётся токен из переменной окружения, потому что в ней не
/// сказано, чей он.
pub fn token(host: &str, is_configured: bool) -> Result<Option<String>, Failure> {
    if host.is_empty() {
        return Ok(None);
    }

    Ok(choose(secrets::read(host)?, is_configured, || {
        env::var("GITLAB_TOKEN").ok()
    }))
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
pub fn save_token(host: &str, token: &str) -> Result<(), Failure> {
    match token {
        // Без связки записывать токены было некуда, поэтому и забывать нечего.
        "" if !secrets::is_available() => Ok(()),
        "" => secrets::remove(host),
        token => secrets::save(host, token),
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
}
