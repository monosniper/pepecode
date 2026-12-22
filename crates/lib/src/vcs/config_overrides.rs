//! Настройки репозитория, которые запускают программы: чем их перекрыть в служебных вызовах git.
//! Каталог проекта может быть чужим (архив, копия) вместе с `.git/config`; настройки пользователя
//! и системы действуют как есть.

use std::ffi::OsString;

use crate::text::Phrase;

/// Перекрывает настройки с известными именами: хуки, слежку `core.fsmonitor`, адреса `ext::` с
/// командой внутри и обход подмодулей - у них свои настройки.
const FIXED: [&str; 4] = [
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "protocol.ext.allow=never",
    "submodule.recurse=false",
];

/// Чем перекрыть настройку, которая запускает программу.
enum Override {
    /// Своим значением: у пользователя или системы его нет - этим.
    Value(&'static str),
    /// Другой настройкой: свою перекрыть нельзя.
    Setting(String),
    /// Список программ доступа: сбросить и собрать заново без настроек репозитория.
    Credentials,
}

/// Чем перекрыть настройку `key`; `None` - программ она не запускает.
fn override_for(key: &str) -> Option<Override> {
    let (section, rest) = key.split_once('.')?;
    let (name, variable) = rest.rsplit_once('.').unwrap_or(("", rest));

    Some(match (section, variable) {
        ("filter", "clean" | "smudge" | "process") => Override::Value(""),
        ("filter", "required") => Override::Value("false"),
        ("core", "sshcommand") => Override::Value("ssh"),
        ("core", "alternaterefscommand") => Override::Value(":"),
        // Из нескольких значений `uploadpack` и `core.gitProxy` действует первое. На этой машине
        // `uploadpack` запускается только для сервера в каталоге: по ssh - на самом сервере.
        ("remote", "uploadpack") => Override::Setting("protocol.file.allow=never".into()),
        ("core", "gitproxy") => Override::Setting("protocol.git.allow=never".into()),
        ("gc", "recentobjectshook") => Override::Setting("maintenance.auto=false".into()),
        ("hook", "command") => Override::Setting(format!("hook.{name}.enabled=false")),
        ("credential", "helper") => Override::Credentials,
        _ => return None,
    })
}

/// Настройка из вывода `git config --list`: из репозитория ли она, имя и значение.
struct Entry {
    from_repository: bool,
    key: String,
    value: String,
}

fn entries(listed: &str) -> Vec<Entry> {
    let mut parts = listed.split_terminator('\0');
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

/// Аргументы `-c` против программ из настроек репозитория по выводу
/// `git config --list --show-scope -z`. `Err` - настройку перекрыть нельзя: `-c` делит имя и
/// значение по первому `=`, а в имени оно уже есть, или имя не в UTF-8.
pub(super) fn arguments(listed: &[u8]) -> Result<Vec<OsString>, String> {
    let entries = entries(&String::from_utf8_lossy(listed));
    let user = |key: &str| {
        let own = |entry: &&Entry| !entry.from_repository && entry.key == key;

        entries.iter().rfind(own).map(|entry| entry.value.as_str())
    };
    let mut settings: Vec<String> = FIXED.map(str::to_owned).into();
    let mut credentials = false;
    // Хуки не нужны служебным вызовам, откуда бы они ни взялись.
    let dangerous = (entries.iter())
        .filter(|entry| entry.from_repository || entry.key.starts_with("hook."))
        .filter_map(|entry| Some((&entry.key, override_for(&entry.key)?)));
    for (key, replacement) in dangerous {
        if key.contains(['=', char::REPLACEMENT_CHARACTER]) {
            return Err(Phrase::GitSettingRefused(key).to_string());
        }
        let setting = match replacement {
            Override::Value(neutral) => format!("{key}={}", user(key).unwrap_or(neutral)),
            Override::Setting(setting) => setting,
            Override::Credentials => {
                credentials = true;
                continue;
            }
        };
        if !settings.contains(&setting) {
            settings.push(setting);
        }
    }
    if credentials {
        settings.push("credential.helper=".into());
        let helper = |entry: &&Entry| {
            let named = matches!(override_for(&entry.key), Some(Override::Credentials));

            !entry.from_repository && named && !entry.key.contains('=')
        };
        let helpers = entries.iter().filter(helper);
        settings.extend(helpers.map(|entry| format!("{}={}", entry.key, entry.value)));
    }

    Ok((settings.into_iter())
        .flat_map(|setting| ["-c".into(), setting.into()])
        .collect())
}

/// Ключи команды git `command`: без программ сравнения и перевода в текст из настроек, без
/// запуска git в подмодулях.
pub(super) fn options(command: &str) -> &'static [&'static str] {
    match command {
        "diff" | "show" => &[
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=dirty",
        ],
        "blame" => &["--no-textconv"],
        "status" => &["--ignore-submodules=dirty"],
        "fetch" => &["--no-recurse-submodules"],
        // Без списка правок после переключения: ради него git заходит в подмодули.
        "checkout" => &["--quiet"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Перекрытые настройки сверх постоянных.
    fn overridden(entries: &[(&str, &str, &str)]) -> Vec<String> {
        let listed: String = (entries.iter())
            .map(|(scope, key, value)| format!("{scope}\0{key}\n{value}\0"))
            .collect();
        let arguments = arguments(listed.as_bytes()).unwrap();
        let settings = arguments.iter().filter(|word| *word != "-c");

        (settings.skip(FIXED.len()))
            .map(|word| word.to_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn settings_of_the_user_stay_in_force() {
        let user = [
            ("system", "filter.lfs.process", "git-lfs filter-process"),
            ("global", "core.sshcommand", "ssh -i key"),
            ("global", "credential.helper", "store"),
        ];
        assert!(overridden(&user).is_empty());
        let mut both = user.to_vec();
        both.extend([
            ("local", "filter.lfs.process", "bad"),
            ("local", "filter.lfs.required", "true"),
            ("worktree", "core.sshcommand", "bad"),
            ("local", "user.name", "x"),
        ]);
        assert_eq!(
            overridden(&both),
            [
                "filter.lfs.process=git-lfs filter-process",
                "filter.lfs.required=false",
                "core.sshcommand=ssh -i key",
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
