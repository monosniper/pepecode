//! Установка программ пакетами Ubuntu и Debian: имена пакетов, команда для терминала и команда,
//! которой пакет ставит сам редактор.

use std::{ffi::OsString, path::Path};

use super::shell::quoted;
use crate::infra::process;

/// Менеджер пакетов этой системы: имена пакетов в описаниях языков помечены именем менеджера.
pub const PACKAGE_MANAGER: Option<&str> = Some("apt");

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

/// Системный пакет с программой `program`; если их несколько, имена стоят через пробел.
pub fn package_of(program: &str) -> Option<&'static str> {
    let row = PACKAGES.iter().find(|(name, _)| *name == program);

    row.map(|&(_, package)| package)
}

/// Команда, которой пакет `package` ставят из терминала.
pub fn install_command(package: &str) -> Option<String> {
    let names: Vec<String> = package.split(' ').map(quoted).collect();

    Some(format!("sudo apt install {}", names.join(" ")))
}

/// Команда, которой пакет `package` ставит сам редактор: пароль администратора спрашивает система.
/// `None` - спросить его нечем, и поставить пакет можно только из терминала.
pub fn package_installer(package: &str) -> Option<Vec<OsString>> {
    let pkexec = process::tool("pkexec", Path::new(""))?;

    Some(installer(pkexec.into(), package))
}

fn installer(pkexec: OsString, package: &str) -> Vec<OsString> {
    let words = ["apt", "install", "-y"].into_iter();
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
}
