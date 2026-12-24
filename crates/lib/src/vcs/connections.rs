//! Составляет для экрана настроек отчёт о подключениях: git, GitHub, GitLab, ключи SSH.

use std::{env, fs, path::Path, thread, time::Duration};

use crate::text::{Phrase, UiText, t};
use crate::{
    infra::process::{LOCAL_TIMEOUT, call},
    vcs::git,
};

/// Сколько отчёт ждёт ответа одного подключения.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);

/// Адрес узла `host` для ssh. Порт в нём - порт сайта, у ssh он свой.
fn ssh_target(host: &str) -> String {
    let name = host.split(':').next().unwrap_or(host);

    format!("git@{name}")
}

/// Отчёт о подключениях проекта `root`. Спрашивает программы и серверы, поэтому вызывается из
/// фонового потока. Значения токенов и пароль из адреса origin в отчёт не попадают; токен GitLab
/// отправляется только на узел `gitlab` из настроек.
pub fn connectors(root: Option<&Path>, gitlab: &str) -> String {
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
        let target = ssh_target(host);
        let output = call(
            "ssh",
            &[
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=5",
                &target,
            ],
            None,
            None,
            PROBE_TIMEOUT,
        );
        // Узел не даёт оболочки: он здоровается и завершает команду с кодом отказа.
        let output = output.unwrap_or_else(|error| error);

        answer_or(
            output.lines().last().map(str::to_owned),
            t(UiText::NotResponding),
        )
    };
    let origin =
        root.and_then(|root| git::run(root, &["remote", "get-url", "origin"], LOCAL_TIMEOUT).ok());
    let origin = origin.as_deref().and_then(git::origin);
    let origin = origin.map_or(t(UiText::No).into(), |(host, path)| {
        format!("{host}: {path}")
    });
    let token = env::var("GITLAB_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    let gitlab_user = || {
        // Заголовок с токеном передаётся через stdin, чтобы его не было видно в списке процессов.
        let header = format!("PRIVATE-TOKEN: {}", token.as_ref()?);
        let address = format!("https://{gitlab}/api/v4/user");
        let arguments = ["-s", "--max-time", "5", "--header", "@-", &address];
        let output = call("curl", &arguments, None, Some(&header), PROBE_TIMEOUT).ok()?;
        let output: serde_json::Value = serde_json::from_str(&output).ok()?;
        let name = output.get("username")?.as_str()?;

        Some(Phrase::GitUser(&name).to_string())
    };
    // Узлы спрашиваются одновременно, чтобы без сети отчёт ждал один срок, а не их сумму.
    let (version, name, email, gh_login, github_ssh, gitlab_answers) = thread::scope(|scope| {
        let gh_login = scope.spawn(|| run_program("gh", &["api", "user", "--jq", ".login"]));
        let github_ssh = scope.spawn(|| ssh_greeting("github.com"));
        let gitlab_answers = (!gitlab.is_empty()).then(|| {
            (
                scope.spawn(gitlab_user),
                scope.spawn(|| ssh_greeting(gitlab)),
            )
        });
        let git_output =
            |arguments: &[&str]| git::run(Path::new("/"), arguments, PROBE_TIMEOUT).ok();
        let version = git_output(&["--version"]);
        let name = git_output(&["config", "--global", "user.name"]);
        let email = git_output(&["config", "--global", "user.email"]);
        let gitlab_answers = gitlab_answers.map(|(user_probe, ssh_probe)| {
            (
                user_probe.join().ok().flatten(),
                ssh_probe.join().unwrap_or_default(),
            )
        });

        (
            version,
            name,
            email,
            gh_login.join().ok().flatten(),
            github_ssh.join().unwrap_or_default(),
            gitlab_answers,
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
        String::new(),
    ];
    match gitlab_answers {
        None => report.push(t(UiText::GitlabNoHost).into()),
        Some((api_user, ssh_answer)) => report.extend([
            format!("GitLab ({gitlab})"),
            format!(
                "  {}: {}",
                t(UiText::GitlabToken),
                if token.is_some() {
                    t(UiText::IsSet)
                } else {
                    t(UiText::NotSet)
                }
            ),
            format!(
                "  API: {}",
                api_user.unwrap_or(t(UiText::ApiNoAnswer).into())
            ),
            format!("  SSH: {ssh_answer}"),
        ]),
    }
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
    fn port_of_the_site_is_not_told_to_ssh() {
        assert_eq!(ssh_target("git.x:80"), "git@git.x");
        assert_eq!(ssh_target("github.com"), "git@github.com");
    }
}
