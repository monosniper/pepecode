//! Проверяет для экрана настроек подключения к GitLab и к GitHub.

use std::{thread, time::Duration};

use crate::{
    infra::{
        failure::Failure,
        process::{LOCAL_TIMEOUT, call, run},
    },
    text::{Phrase, UiText},
    vcs::{merge_requests::gitlab_answer, tokens::token},
};

/// Сколько проверка ждёт ответа одного подключения.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);

/// Адрес узла `host` для ssh. Порт в нём - порт сайта, у ssh он свой.
fn ssh_target(host: &str) -> String {
    let name = host.split(':').next().unwrap_or(host);

    format!("git@{name}")
}

/// Подключение к GitLab: ключ SSH нужен самому git, токен - только для названий запросов.
#[derive(Clone, Debug, PartialEq)]
pub struct GitlabStatus {
    /// Под кем сервер пускает по ключу или что он ответил.
    pub ssh: Result<String, String>,
    pub token: TokenStatus,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenStatus {
    Missing,
    /// GitLab его принял: видимая часть токена и последний день, если он есть.
    Valid {
        mask: String,
        expiry_date: Option<String>,
    },
    /// GitLab его не принял.
    Refused {
        mask: String,
    },
    /// GitLab не ответил, поэтому о токене ничего не известно.
    Unchecked {
        mask: String,
        failure: Failure,
    },
}

/// Токен, у которого видны начало и последние знаки.
pub fn masked(token: &str) -> String {
    /// Короче токенов не бывает: у такого не видно ничего.
    const MIN_LEN: usize = 12;
    const PREFIX: &str = "glpat-";
    let count = token.chars().count();
    let (prefix, end) = match count >= MIN_LEN {
        true => (
            if token.starts_with(PREFIX) {
                PREFIX
            } else {
                ""
            },
            token.chars().skip(count - 4).collect(),
        ),
        false => ("", String::new()),
    };

    format!("{prefix}••••••••{end}")
}

/// Имя из приветствия "Welcome to GitLab, @имя!".
fn greeted_user(greeting: &str) -> Option<&str> {
    let (_, name) = greeting.lines().find_map(|line| line.split_once(", @"))?;

    Some(name.trim_end().trim_end_matches('!'))
}

/// Имя из приветствия GitHub "Hi имя! You've successfully authenticated…".
fn github_user(greeting: &str) -> Option<&str> {
    let (name, _) = greeting
        .lines()
        .find_map(|line| line.strip_prefix("Hi "))?
        .split_once('!')?;

    Some(name)
}

fn ask_ssh(host: &str) -> String {
    let target = ssh_target(host);
    let arguments = [
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=5",
        &target,
    ];
    let output = call("ssh", &arguments, None, None, PROBE_TIMEOUT);

    // Узел не даёт оболочки: он здоровается и завершает команду, бывает, с кодом отказа.
    output.unwrap_or_else(|failure| match failure.detail {
        Some(answer) => answer.to_string(),
        None => failure.to_string(),
    })
}

fn token_status(host: &str, is_configured: bool) -> TokenStatus {
    let token = match token(host, is_configured) {
        Ok(Some(token)) => token,
        Ok(None) => return TokenStatus::Missing,
        Err(failure) => {
            let mask = "…".to_owned();

            return TokenStatus::Unchecked { mask, failure };
        }
    };
    let mask = masked(&token);
    // Заголовок с токеном передаётся через stdin, чтобы его не было видно в списке процессов.
    let header = format!("PRIVATE-TOKEN: {token}");
    let address = format!("https://{host}/api/v4/personal_access_tokens/self");
    let answer = gitlab_answer(&address, &header, Duration::from_secs(5), PROBE_TIMEOUT);

    status_of(mask, answer)
}

/// Что ответ GitLab `answer` - код и содержимое - говорит о токене.
fn status_of(mask: String, answer: Result<(u16, String), Failure>) -> TokenStatus {
    let (code, body) = match answer {
        Ok(answer) => answer,
        Err(error) => {
            return TokenStatus::Unchecked {
                mask,
                failure: error.of(UiText::GitlabNoAnswer),
            };
        }
    };
    let body = serde_json::from_str::<serde_json::Value>(&body).unwrap_or_default();
    match (code, body.get("active").and_then(|it| it.as_bool())) {
        (200, Some(true)) => TokenStatus::Valid {
            mask,
            expiry_date: (body.get("expires_at"))
                .and_then(|it| it.as_str())
                .map(str::to_owned),
        },
        (200, Some(false)) | (401 | 403, _) => TokenStatus::Refused { mask },
        _ => TokenStatus::Unchecked {
            mask,
            failure: Phrase::HttpStatus(code).into(),
        },
    }
}

/// Проверяет подключение к узлу GitLab `host`. Спрашивает сервер, поэтому вызывается из фонового
/// потока; токен отправляется только на этот узел. `is_configured` - узел назван в настройках.
pub fn gitlab_status(host: &str, is_configured: bool) -> GitlabStatus {
    let (ssh, token) = thread::scope(|scope| {
        let ssh = scope.spawn(|| ssh_user(host, greeted_user));
        // Токен проверяется, пока идёт ssh.
        let token = token_status(host, is_configured);

        (ssh.join().unwrap_or_else(|_| Err(String::new())), token)
    });

    GitlabStatus { ssh, token }
}

/// Под кем узел `host` пускает по ключу, по его приветствию; без имени - последняя строка ответа.
fn ssh_user(host: &str, user: fn(&str) -> Option<&str>) -> Result<String, String> {
    let greeting = ask_ssh(host);
    let last_line = || {
        greeting
            .lines()
            .last()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };

    user(&greeting).map_or_else(|| Err(last_line()), |name| Ok(name.into()))
}

/// Подключение к GitHub: git ходит по ключу SSH, а `gh` знает, под кем в него вошли.
#[derive(Clone, Debug, PartialEq)]
pub struct GithubStatus {
    /// Под кем GitHub пускает по ключу или что он ответил.
    pub ssh: Result<String, String>,
    pub gh: GhLogin,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GhLogin {
    NotInstalled,
    SignedOut,
    SignedIn(String),
}

/// Под кем вошли в `gh`: он помнит это в своих настройках, сеть не нужна.
fn gh_login() -> GhLogin {
    let arguments = ["config", "get", "user", "-h", "github.com"];
    let Ok(output) = run("gh", &arguments, None, None, LOCAL_TIMEOUT) else {
        return GhLogin::NotInstalled;
    };
    let login = output.output.trim();

    match output.success && !login.is_empty() {
        true => GhLogin::SignedIn(login.to_owned()),
        false => GhLogin::SignedOut,
    }
}

/// Проверяет ключ SSH на GitHub и вход в `gh`. Спрашивает сервер, поэтому вызывается из фонового
/// потока.
pub fn github_status() -> GithubStatus {
    thread::scope(|scope| {
        let ssh = scope.spawn(|| ssh_user("github.com", github_user));
        let gh = gh_login();

        GithubStatus {
            ssh: ssh.join().unwrap_or_else(|_| Err(String::new())),
            gh,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_shown_only_by_its_ends() {
        assert_eq!(masked("glpat-abcdefgh3f9a"), "glpat-••••••••3f9a");
        assert_eq!(masked("abcdefghijklmnop"), "••••••••mnop");
        assert_eq!(masked("короткий"), "••••••••");
    }

    #[test]
    fn silent_server_does_not_refuse_the_token() {
        let status = |code, body: &str| status_of("м".into(), Ok((code, body.into())));
        let refused = TokenStatus::Refused { mask: "м".into() };
        assert_eq!(status(401, "{\"message\":\"401\"}"), refused);
        assert_eq!(status(200, "{\"active\":false}"), refused);
        let valid = status(200, "{\"active\":true,\"expires_at\":\"2027-03-14\"}");
        assert!(
            matches!(valid, TokenStatus::Valid { expiry_date: Some(day), .. } if day == "2027-03-14")
        );
        for unknown in [
            status(502, "<html>"),
            status(200, "<html>"),
            status_of(
                "м".into(),
                Err(Failure::new(UiText::NoServerConnection, "нет связи")),
            ),
        ] {
            assert!(
                matches!(unknown, TokenStatus::Unchecked { .. }),
                "{unknown:?}"
            );
        }
    }

    #[test]
    fn greeting_names_the_user() {
        let greeting = "Warning: что-то\nWelcome to GitLab, @d.belov!\n";
        assert_eq!(greeted_user(greeting), Some("d.belov"));
        assert_eq!(greeted_user("git@h: Permission denied (publickey)."), None);
    }

    #[test]
    fn github_greeting_names_the_user() {
        let greeting = "Hi octo-cat! You've successfully authenticated, but GitHub does not provide \
                        shell access.";
        assert_eq!(github_user(greeting), Some("octo-cat"));
        assert_eq!(
            github_user("git@github.com: Permission denied (publickey)."),
            None
        );
    }

    #[test]
    fn port_of_the_site_is_not_told_to_ssh() {
        assert_eq!(ssh_target("git.x:80"), "git@git.x");
        assert_eq!(ssh_target("github.com"), "git@github.com");
    }
}
