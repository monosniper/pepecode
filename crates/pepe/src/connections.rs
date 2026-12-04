//! Отчёт о подключениях для экрана настроек: git, GitHub, GitLab, ключи SSH.

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    git,
    process::{LOCAL, call},
};

/// Срок на проверку одного подключения в отчёте.
const PROBE: Duration = Duration::from_secs(8);

/// Отчёт о подключениях: git, GitHub, GitLab, ключи SSH. Спрашивает программы и серверы, поэтому
/// вызывается из фонового потока. Значения токенов и пароль из адреса origin в отчёт не попадают;
/// токен GitLab уходит только на узел `gitlab` из настроек.
pub fn connectors(root: Option<&Path>, gitlab: &str) -> String {
    let told = |program: &str, arguments: &[&str]| call(program, arguments, None, None, PROBE).ok();
    let or = |answer: Option<String>, none: &str| {
        let answer = answer.map(|said| said.trim().to_owned());

        answer
            .filter(|said| !said.is_empty())
            .unwrap_or(none.into())
    };
    let ssh = |host: &str| {
        let target = format!("git@{host}");
        let said = call(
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
            PROBE,
        );
        // Узел отвечает приветствием и кодом отказа: оболочки он не даёт.
        let said = said.unwrap_or_else(|error| error);

        or(said.lines().last().map(str::to_owned), "не отвечает")
    };
    let origin = root.and_then(|root| git::run(root, &["remote", "get-url", "origin"], LOCAL).ok());
    let origin = origin.as_deref().and_then(git::origin);
    let origin = origin.map_or("нет".into(), |(host, path)| format!("{host}: {path}"));
    let mut report = vec![
        format!("git: {}", or(told("git", &["--version"]), "не установлен")),
        format!(
            "  имя: {}",
            or(
                told("git", &["config", "--global", "user.name"]),
                "не задано"
            )
        ),
        format!(
            "  почта: {}",
            or(
                told("git", &["config", "--global", "user.email"]),
                "не задана"
            )
        ),
        format!("  origin проекта: {origin}"),
        String::new(),
        "GitHub".to_owned(),
        format!(
            "  gh: {}",
            or(
                told("gh", &["api", "user", "--jq", ".login"]),
                "не установлен или не вошёл"
            )
        ),
        format!("  SSH: {}", ssh("github.com")),
        String::new(),
    ];
    if gitlab.is_empty() {
        report.push("GitLab: узел не задан".into());
    } else {
        let token = env::var("GITLAB_TOKEN")
            .ok()
            .filter(|token| !token.is_empty());
        let user = token.as_ref().and_then(|token| {
            // Заголовок с токеном идёт через stdin: в списке процессов его не видно.
            let header = format!("PRIVATE-TOKEN: {token}");
            let address = format!("https://{gitlab}/api/v4/user");
            let asked = ["-s", "--max-time", "5", "--header", "@-", &address];
            let said = call("curl", &asked, None, Some(&header), PROBE).ok()?;
            let said: serde_json::Value = serde_json::from_str(&said).ok()?;
            let name = said.get("username")?.as_str()?;

            Some(format!("пользователь {name}"))
        });
        report.extend([
            format!("GitLab ({gitlab})"),
            format!(
                "  токен GITLAB_TOKEN: {}",
                if token.is_some() {
                    "задан"
                } else {
                    "не задан"
                }
            ),
            format!(
                "  API: {}",
                user.unwrap_or("не отвечает или токен не принят".into())
            ),
            format!("  SSH: {}", ssh(gitlab)),
        ]);
    }
    let keys =
        env::var_os("HOME").and_then(|home| fs::read_dir(PathBuf::from(home).join(".ssh")).ok());
    let keys = keys.into_iter().flatten().flatten();
    let keys = keys.map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut keys: Vec<_> = keys.filter(|name| name.ends_with(".pub")).collect();
    keys.sort();
    let keys = if keys.is_empty() {
        "нет".into()
    } else {
        keys.join(", ")
    };
    report.extend([String::new(), format!("Ключи SSH: {keys}")]);

    report.join("\n") + "\n"
}
