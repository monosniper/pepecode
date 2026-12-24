//! Составляет для экрана настроек отчёт о подключениях: git, GitHub, ключи SSH; отдельно проверяет подключение
//! к GitLab.

use std::{fs, path::Path, thread, time::Duration};

use crate::text::{UiText, t};
use crate::{
    infra::process::{LOCAL_TIMEOUT, call},
    vcs::{git, tokens::token},
};

/// Сколько отчёт ждёт ответа одного подключения.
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
        until: Option<String>,
    },
    /// GitLab его не принял или не ответил.
    Refused {
        mask: String,
    },
}

/// Токен, у которого видны начало и последние знаки.
fn masked(token: &str) -> String {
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
    output.unwrap_or_else(|error| error)
}

fn token_status(host: &str) -> TokenStatus {
    let Some(token) = token(host) else {
        return TokenStatus::Missing;
    };
    let mask = masked(&token);
    // Заголовок с токеном передаётся через stdin, чтобы его не было видно в списке процессов.
    let header = format!("PRIVATE-TOKEN: {token}");
    let address = format!("https://{host}/api/v4/personal_access_tokens/self");
    let arguments = ["-s", "--max-time", "5", "--header", "@-", &address];
    let answer = call("curl", &arguments, None, Some(&header), PROBE_TIMEOUT).ok();
    let answer = answer.and_then(|it| serde_json::from_str::<serde_json::Value>(&it).ok());
    let is_active = (answer.as_ref())
        .and_then(|answer| answer.get("active")?.as_bool())
        .unwrap_or(false);
    let until = answer.and_then(|answer| Some(answer.get("expires_at")?.as_str()?.to_owned()));

    match is_active {
        true => TokenStatus::Valid { mask, until },
        false => TokenStatus::Refused { mask },
    }
}

/// Проверяет подключение к узлу GitLab `host`. Спрашивает сервер, поэтому вызывается из фонового
/// потока; токен отправляется только на этот узел.
pub fn gitlab_status(host: &str) -> GitlabStatus {
    let (greeting, token) = thread::scope(|scope| {
        let greeting = scope.spawn(|| ask_ssh(host));

        (greeting.join().unwrap_or_default(), token_status(host))
    });
    let last_line = || {
        greeting
            .lines()
            .last()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };

    GitlabStatus {
        ssh: (greeted_user(&greeting)).map_or_else(|| Err(last_line()), |name| Ok(name.into())),
        token,
    }
}

/// Отчёт о подключениях проекта `root`. Спрашивает программы и серверы, поэтому вызывается из
/// фонового потока. Пароль из адреса origin в отчёт не попадает.
pub fn connectors(root: Option<&Path>) -> String {
    let run_program = |program: &str, arguments: &[&str]| {
        call(program, arguments, None, None, PROBE_TIMEOUT).ok()
    };
    let answer_or = |answer: Option<String>, fallback: &str| {
        let answer = answer.map(|output| output.trim().to_owned());

        answer
            .filter(|output| !output.is_empty())
            .unwrap_or(fallback.into())
    };
    let ssh_greeting = |host: &str| {
        answer_or(
            ask_ssh(host).lines().last().map(str::to_owned),
            t(UiText::NotResponding),
        )
    };
    let origin =
        root.and_then(|root| git::run(root, &["remote", "get-url", "origin"], LOCAL_TIMEOUT).ok());
    let origin = origin.as_deref().and_then(git::origin);
    let origin = origin.map_or(t(UiText::No).into(), |(host, path)| {
        format!("{host}: {path}")
    });
    // Узлы спрашиваются одновременно, чтобы без сети отчёт ждал один срок, а не их сумму.
    let (version, name, email, gh_login, github_ssh) = thread::scope(|scope| {
        let gh_login = scope.spawn(|| run_program("gh", &["api", "user", "--jq", ".login"]));
        let github_ssh = scope.spawn(|| ssh_greeting("github.com"));
        let git_output =
            |arguments: &[&str]| git::run(Path::new("/"), arguments, PROBE_TIMEOUT).ok();
        let version = git_output(&["--version"]);
        let name = git_output(&["config", "--global", "user.name"]);
        let email = git_output(&["config", "--global", "user.email"]);
        (
            version,
            name,
            email,
            gh_login.join().ok().flatten(),
            github_ssh.join().unwrap_or_default(),
        )
    });
    let mut report = vec![
        format!("git: {}", answer_or(version, t(UiText::NotInstalled))),
        format!(
            "  {}: {}",
            t(UiText::GitName),
            answer_or(name, t(UiText::NotSetNeuter))
        ),
        format!(
            "  {}: {}",
            t(UiText::GitEmail),
            answer_or(email, t(UiText::NotSetFeminine))
        ),
        format!("  {}: {origin}", t(UiText::ProjectOrigin)),
        String::new(),
        "GitHub".to_owned(),
        format!("  gh: {}", answer_or(gh_login, t(UiText::GhNotInstalled))),
        format!("  SSH: {github_ssh}"),
    ];
    let keys = crate::platform::home().and_then(|home| fs::read_dir(home.join(".ssh")).ok());
    let keys = keys.into_iter().flatten().flatten();
    let keys = keys.map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut keys: Vec<_> = keys.filter(|name| name.ends_with(".pub")).collect();
    keys.sort();
    let keys = if keys.is_empty() {
        t(UiText::No).into()
    } else {
        keys.join(", ")
    };
    report.extend([String::new(), format!("{}: {keys}", t(UiText::SshKeys))]);

    report.join("\n") + "\n"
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
    fn greeting_names_the_user() {
        let greeting = "Warning: что-то\nWelcome to GitLab, @d.belov!\n";
        assert_eq!(greeted_user(greeting), Some("d.belov"));
        assert_eq!(greeted_user("git@h: Permission denied (publickey)."), None);
    }

    #[test]
    fn port_of_the_site_is_not_told_to_ssh() {
        assert_eq!(ssh_target("git.x:80"), "git@git.x");
        assert_eq!(ssh_target("github.com"), "git@github.com");
    }
}
