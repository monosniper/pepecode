//! Установка программ пакетами Ubuntu и Debian: имена пакетов, команда для терминала и команда,
//! которой пакет ставит сам редактор.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use super::shell::quoted;
use crate::infra::process;

const APT: &str = "apt";

/// Менеджер пакетов этой системы: имена пакетов в описаниях языков помечены именем менеджера.
/// `None` - менеджер системы редактору незнаком. Ищется один раз.
pub fn package_manager() -> Option<&'static str> {
    static MANAGER: OnceLock<Option<&str>> = OnceLock::new();

    *MANAGER.get_or_init(|| manager_among(|name| process::tool(name, Path::new(""))))
}

fn manager_among(find_program: impl Fn(&str) -> Option<PathBuf>) -> Option<&'static str> {
    find_program(APT).map(|_| APT)
}

/// Пакет каждой программы, которую редактор ищет в системе. У программ Rust подходящего нет.
const PACKAGES: [(&str, &str); 14] = [
    ("git", "git"),
    ("git-lfs", "git-lfs"),
    ("ffmpeg", "ffmpeg"),
    ("ffprobe", "ffmpeg"),
    ("tar", "tar"),
    ("xz", "xz-utils"),
    ("bzip2", "bzip2"),
    ("zstd", "zstd"),
    ("7z", "p7zip-full"),
    ("unrar", "unrar"),
    ("curl", "curl"),
    ("secret-tool", "libsecret-tools"),
    // Ставятся вместе: npm без node не работает.
    ("node", "nodejs npm"),
    ("npm", "nodejs npm"),
];

/// Системный пакет с программой `program`; если их несколько, имена стоят через пробел. `None` -
/// пакета нет или ставить его нечем.
pub fn package_of(program: &str) -> Option<&'static str> {
    package_manager()?;
    let row = PACKAGES.iter().find(|(name, _)| *name == program);

    row.map(|&(_, package)| package)
}

/// Команда, которой пакет `package` ставят из терминала; `None` - ставить нечем.
pub fn install_command(package: &str) -> Option<String> {
    let manager = package_manager()?;
    let names: Vec<String> = package.split(' ').map(quoted).collect();

    Some(format!("sudo {manager} install {}", names.join(" ")))
}

/// Команда, которой пакет `package` ставит сам редактор: пароль администратора спрашивает система.
/// `None` - спросить его нечем, и поставить пакет можно только из терминала.
pub fn package_installer(package: &str) -> Option<Vec<OsString>> {
    package_manager()?;
    let pkexec = process::tool("pkexec", Path::new(""))?;

    Some(installer(pkexec.into(), package))
}

fn installer(pkexec: OsString, package: &str) -> Vec<OsString> {
    let words = [APT, "install", "-y"].into_iter();
    let words = words.chain(package.split(' ')).map(OsString::from);

    std::iter::once(pkexec).chain(words).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_is_installed_by_the_terminal_and_by_the_editor() {
        let package = package_of("npm").unwrap();
        assert_eq!(
            install_command(package).as_deref(),
            Some("sudo apt install nodejs npm")
        );
        assert_eq!(
            installer("/usr/bin/pkexec".into(), package),
            ["/usr/bin/pkexec", "apt", "install", "-y", "nodejs", "npm"]
        );
        assert_eq!(
            install_command("a;b").as_deref(),
            Some("sudo apt install 'a;b'")
        );
        assert_eq!(package_of("cargo"), None);
    }

    /// В системе без `apt` редактор не предлагает команд, которых там нет.
    #[test]
    fn system_without_the_manager_gets_only_hints() {
        assert_eq!(manager_among(|_| None), None);
        assert_eq!(manager_among(|name| Some(name.into())), Some("apt"));
        let name = "platform::linux::packages::tests::system_without_the_manager_gets_only_hints";
        if !crate::infra::util::is_rerun("PATH=/nowhere", name) {
            return;
        }
        assert_eq!(package_manager(), None);
        assert_eq!(package_of("git"), None);
        assert_eq!(package_installer("git"), None);
        assert_eq!(
            crate::platform::install_hint("git", Some("git")),
            crate::platform::install_hint("git", None)
        );
        assert_eq!(
            crate::platform::requirements::installable_program("git"),
            crate::platform::requirements::Installable::Program("git")
        );
        let own = [crate::platform::PackageName::of_this_system("clangd")];
        assert_eq!(crate::platform::system_package(&own), None);
    }
}
