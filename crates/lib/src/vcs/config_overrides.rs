//! Перекрывает в служебных вызовах git настройки репозитория, которые запускают программы. Каталог
//! проекта может быть чужим (архив, копия) вместе с `.git/config`, поэтому его настройкам доверять
//! нельзя. Настройки пользователя и системы действуют без изменений.

use std::ffi::OsString;

use crate::{
    infra::failure::Failure,
    platform::NULL_FILE,
    text::{Phrase, shown},
};

/// Перекрытия, которые нужны всегда: выключают хуки, слежку `core.fsmonitor`, адреса `ext::` с
/// командой внутри, проверку подписей коммитов программой `gpg` и обход подмодулей, потому что у
/// подмодулей свои настройки.
fn fixed_settings() -> [String; 5] {
    [
        format!("core.hooksPath={NULL_FILE}"),
        "core.fsmonitor=false".into(),
        "protocol.ext.allow=never".into(),
        "log.showSignature=false".into(),
        "submodule.recurse=false".into(),
    ]
}

/// Чем перекрыть настройку, которая запускает программу.
enum Override {
    /// Значением, которое задал пользователь или система, а если такого нет - этим.
    Value(&'static str),
    /// Другой настройкой, потому что саму эту перекрыть нельзя.
    Setting(String),
    /// Это список программ доступа: его надо сбросить и собрать заново без настроек репозитория.
    Credentials,
}

/// Чем перекрыть настройку `key`; `None` - перекрывать не нужно: программ она не запускает.
fn override_for(key: &str) -> Option<Override> {
    let (section, rest) = key.split_once('.')?;
    let (name, variable) = rest.rsplit_once('.').unwrap_or(("", rest));

    Some(match (section, variable) {
        ("filter", "clean" | "smudge" | "process") => Override::Value(""),
        ("filter", "required") => Override::Value("false"),
        ("core", "sshcommand") => Override::Value("ssh"),
        ("core", "alternaterefscommand") => Override::Value(":"),
        ("gpg", "program") => Override::Value(match name {
            "ssh" => "ssh-keygen",
            "x509" => "gpgsm",
            _ => "gpg",
        }),
        // Из нескольких значений `uploadpack` и `core.gitProxy` действует первое, и `-c` его не
        // перекроет. `uploadpack` запускается локально, только если сервер - каталог на диске; по
        // ssh он запускается на самом сервере.
        ("remote", "uploadpack") => Override::Setting("protocol.file.allow=never".into()),
        ("core", "gitproxy") => Override::Setting("protocol.git.allow=never".into()),
        ("gc", "recentobjectshook") => Override::Setting("maintenance.auto=false".into()),
        ("hook", "command") => Override::Setting(format!("hook.{name}.enabled=false")),
        ("credential", "helper") => Override::Credentials,
        _ => return None,
    })
}

/// Настройка из вывода `git config --list`.
struct Entry {
    from_repository: bool,
    key: String,
    value: String,
}

fn entries(config_list: &str) -> Vec<Entry> {
    let mut parts = config_list.split_terminator('\0');
    let mut entries = Vec::new();
    while let (Some(scope), Some(setting)) = (parts.next(), parts.next()) {
        let (key, value) = setting.split_once('\n').unwrap_or((setting, "true"));
        entries.push(Entry {
            from_repository: !matches!(scope, "system" | "global" | "command"),
            key: key.to_owned(),
            value: value.to_owned(),
        });
    }

    entries
}

/// Аргументы `-c`, которые не дают настройкам репозитория запустить программы. `config_list` -
/// вывод `git config --list --show-scope -z`. `Err` - какую-то настройку перекрыть нельзя: её имя
/// не в UTF-8 или содержит `=`, а `-c` отделяет имя от значения по первому `=`.
pub(super) fn arguments(config_list: &[u8]) -> Result<Vec<OsString>, Failure> {
    let entries = entries(&String::from_utf8_lossy(config_list));
    let user_value = |key: &str| {
        let is_user_entry = |entry: &&Entry| !entry.from_repository && entry.key == key;

        entries
            .iter()
            .rfind(is_user_entry)
            .map(|entry| entry.value.as_str())
    };
    let mut settings: Vec<String> = fixed_settings().into();
    let mut has_credentials = false;
    // Хуки не нужны служебным вызовам, откуда бы они ни взялись.
    let overrides = (entries.iter())
        .filter(|entry| entry.from_repository || entry.key.starts_with("hook."))
        .filter_map(|entry| Some((&entry.key, override_for(&entry.key)?)));
    for (key, override_kind) in overrides {
        if key.contains(['=', char::REPLACEMENT_CHARACTER]) {
            return Err(Phrase::GitSettingRefused(shown(key)).into());
        }
        let setting = match override_kind {
            Override::Value(default_value) => {
                format!("{key}={}", user_value(key).unwrap_or(default_value))
            }
            Override::Setting(setting) => setting,
            Override::Credentials => {
                has_credentials = true;
                continue;
            }
        };
        if !settings.contains(&setting) {
            settings.push(setting);
        }
    }
    if has_credentials {
        settings.push("credential.helper=".into());
        let is_user_helper = |entry: &&Entry| {
            let is_helper = matches!(override_for(&entry.key), Some(Override::Credentials));

            !entry.from_repository && is_helper && !entry.key.contains('=')
        };
        let helpers = entries.iter().filter(is_user_helper);
        settings.extend(helpers.map(|entry| format!("{}={}", entry.key, entry.value)));
    }

    Ok((settings.into_iter())
        .flat_map(|setting| ["-c".into(), setting.into()])
        .collect())
}

/// Ключи, с которыми команда git `command` не запускает программы сравнения и перевода в текст из
/// настроек и не заходит в подмодули.
pub(super) fn options(command: &str) -> &'static [&'static str] {
    match command {
        "diff" | "show" => &[
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=dirty",
        ],
        "log" => &["--no-ext-diff", "--no-textconv"],
        "blame" => &["--no-textconv"],
        "status" => &["--ignore-submodules=dirty"],
        "fetch" => &["--no-recurse-submodules"],
        // Иначе git после переключения печатает список правок и ради него заходит в подмодули.
        "checkout" => &["--quiet"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Перекрытые настройки сверх постоянных.
    fn overridden(entries: &[(&str, &str, &str)]) -> Vec<String> {
        let config_list: String = (entries.iter())
            .map(|(scope, key, value)| format!("{scope}\0{key}\n{value}\0"))
            .collect();
        let arguments = arguments(config_list.as_bytes()).unwrap();
        let settings = arguments.iter().filter(|argument| *argument != "-c");

        (settings.skip(fixed_settings().len()))
            .map(|argument| argument.to_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn settings_of_the_user_stay_in_force() {
        let user_entries = [
            ("system", "filter.lfs.process", "git-lfs filter-process"),
            ("global", "core.sshcommand", "ssh -i key"),
            ("global", "credential.helper", "store"),
        ];
        assert!(overridden(&user_entries).is_empty());
        let mut all_entries = user_entries.to_vec();
        all_entries.extend([
            ("local", "filter.lfs.process", "bad"),
            ("local", "filter.lfs.required", "true"),
            ("worktree", "core.sshcommand", "bad"),
            ("local", "gpg.program", "bad"),
            ("local", "gpg.ssh.program", "bad"),
            ("local", "user.name", "x"),
        ]);
        assert_eq!(
            overridden(&all_entries),
            [
                "filter.lfs.process=git-lfs filter-process",
                "filter.lfs.required=false",
                "core.sshcommand=ssh -i key",
                "gpg.program=gpg",
                "gpg.ssh.program=ssh-keygen",
            ]
        );
    }

    #[test]
    fn credential_helpers_are_rebuilt_without_those_of_the_repository() {
        let entries = [
            ("global", "credential.helper", "store"),
            ("global", "credential.https://h.x.helper", "own"),
            ("local", "credential.https://h.x.helper", "bad"),
        ];
        assert_eq!(
            overridden(&entries),
            [
                "credential.helper=",
                "credential.helper=store",
                "credential.https://h.x.helper=own",
            ]
        );
    }

    #[test]
    fn config_hooks_are_off_wherever_they_come_from() {
        let entries = [("global", "hook.a.b.command", "x")];
        assert_eq!(overridden(&entries), ["hook.a.b.enabled=false"]);
        assert_eq!(
            overridden(&[("local", "gc.recentobjectshook", "x")]),
            ["maintenance.auto=false"]
        );
    }

    #[test]
    fn names_that_cannot_be_passed_are_refused() {
        assert!(arguments(b"local\0filter.a=b.clean\nx\0").is_err());
        assert!(arguments(b"local\0filter.\xFF.clean\nx\0").is_err());
        assert!(arguments(b"local\0user.name\n\xFF\0").is_ok());
    }
}
