//! Отчёт о подключениях для экрана настроек: git, GitHub, GitLab, ключи SSH.

use std::{env, fs, path::Path, thread, time::Duration};

use crate::text::{Phrase, UiText, t};
use crate::{
    infra::process::{LOCAL_TIMEOUT, call},
    vcs::git,
};

/// Срок на проверку одного подключения в отчёте.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);

/// Отчёт о подключениях: git, GitHub, GitLab, ключи SSH. Спрашивает программы и серверы, поэтому
/// вызывается из фонового потока. Значения токенов и пароль из адреса origin в отчёт не попадают;
/// токен GitLab уходит только на узел `gitlab` из настроек.
pub fn connectors(root: Option<&Path>, gitlab: &str) -> String {
    let run = |program: &str, arguments: &[&str]| {
        call(program, arguments, None, None, PROBE_TIMEOUT).ok()
    };
    let or = |answer: Option<String>, none: &str| {
        let answer = answer.map(|output| output.trim().to_owned());

        answer
            .filter(|output| !output.is_empty())
            .unwrap_or(none.into())
    };
    let ssh = |host: &str| {
        let target = format!("git@{host}");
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
        // Узел отвечает приветствием и кодом отказа: оболочки он не даёт.
        let output = output.unwrap_or_else(|error| error);

        or(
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
    let user = || {
        // Заголовок с токеном идёт через stdin: в списке процессов его не видно.
        let header = format!("PRIVATE-TOKEN: {}", token.as_ref()?);
        let address = format!("https://{gitlab}/api/v4/user");
        let asked = ["-s", "--max-time", "5", "--header", "@-", &address];
        let output = call("curl", &asked, None, Some(&header), PROBE_TIMEOUT).ok()?;
        let output: serde_json::Value = serde_json::from_str(&output).ok()?;
        let name = output.get("username")?.as_str()?;

        Some(Phrase::GitUser(&name).to_string())
    };
    // Узлы спрашиваются одновременно: без сети отчёт ждёт один срок, а не сумму.
    let (version, name, email, gh, github, lab) = thread::scope(|scope| {
        let gh = scope.spawn(|| run("gh", &["api", "user", "--jq", ".login"]));
        let github = scope.spawn(|| ssh("github.com"));
        let lab = (!gitlab.is_empty()).then(|| (scope.spawn(user), scope.spawn(|| ssh(gitlab))));
        let ask = |arguments: &[&str]| git::run(Path::new("/"), arguments, PROBE_TIMEOUT).ok();
        let version = ask(&["--version"]);
        let name = ask(&["config", "--global", "user.name"]);
        let email = ask(&["config", "--global", "user.email"]);
        let lab =
            lab.map(|(user, ssh)| (user.join().ok().flatten(), ssh.join().unwrap_or_default()));

        (
            version,
            name,
            email,
            gh.join().ok().flatten(),
            github.join().unwrap_or_default(),
            lab,
        )
    });
    let mut report = vec![
        format!("git: {}", or(version, t(UiText::NotInstalled))),
        format!(
            "  {}: {}",
            t(UiText::GitName),
            or(name, t(UiText::NotSetNeuter))
        ),
        format!(
            "  {}: {}",
            t(UiText::GitEmail),
            or(email, t(UiText::NotSetFeminine))
        ),
        format!("  {}: {origin}", t(UiText::ProjectOrigin)),
        String::new(),
        "GitHub".to_owned(),
        format!("  gh: {}", or(gh, t(UiText::GhNotInstalled))),
        format!("  SSH: {github}"),
        String::new(),
    ];
    match lab {
        None => report.push(t(UiText::GitlabNoHost).into()),
        Some((user, ssh)) => report.extend([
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
            format!("  API: {}", user.unwrap_or(t(UiText::ApiNoAnswer).into())),
            format!("  SSH: {ssh}"),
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
