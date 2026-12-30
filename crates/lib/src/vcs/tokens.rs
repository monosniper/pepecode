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

    choose(secrets::read(host), is_configured, || {
        env::var("GITLAB_TOKEN").ok()
    })
}

/// Токен из связки, а для узла из настроек без него - из окружения. Отказ связки важен, только
/// когда токена нет и там.
fn choose(
    stored_token: Result<Option<String>, Failure>,
    is_configured: bool,
    from_environment: impl FnOnce() -> Option<String>,
) -> Result<Option<String>, Failure> {
    let known = |token: String| Some(token.trim().to_owned()).filter(|token| !token.is_empty());
    let from_environment = || is_configured.then(from_environment).flatten();
    if let Ok(Some(token)) = &stored_token
        && let Some(token) = known(token.clone())
    {
        return Ok(Some(token));
    }

    match from_environment().and_then(known) {
        Some(token) => Ok(Some(token)),
        None => stored_token.map(|_| None),
    }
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
    use crate::text::UiText;

    #[test]
    fn token_from_the_environment_is_only_for_the_configured_host() {
        let environment = || Some(" env\n".to_owned());
        assert_eq!(choose(Ok(None), true, environment), Ok(Some("env".into())));
        assert_eq!(choose(Ok(None), false, environment), Ok(None));
        for is_configured in [true, false] {
            let stored_token = Ok(Some("own\n".into()));
            assert_eq!(
                choose(stored_token, is_configured, environment),
                Ok(Some("own".into()))
            );
        }
        assert_eq!(choose(Ok(Some("\n".into())), false, environment), Ok(None));
    }

    /// Программа связки есть, а служба её не отвечает.
    #[test]
    fn broken_keyring_does_not_hide_the_token_from_the_environment() {
        let refusal = || Err(Failure::new(UiText::SystemError, "нет службы"));
        let environment = || Some("env".to_owned());
        assert_eq!(choose(refusal(), true, environment), Ok(Some("env".into())));
        assert_eq!(choose(refusal(), false, environment), refusal());
        assert_eq!(choose(refusal(), true, || None), refusal());
    }
}
