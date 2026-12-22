//! Реализация зависимых от системы функций для Linux.

mod watch;

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{DirBuilderExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

pub use watch::Watcher;

use crate::infra::process;

/// Имя системы, по которому выбирается готовая сборка языкового сервера
/// (`registry::Build::system`).
pub const SYSTEM: Option<&str> = match cfg!(target_arch = "x86_64") {
    true => Some("x86_64-linux"),
    false => None,
};

pub fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

/// Каталог `$<variable>/pepe`; если переменная не задана - `~/<fallback>/pepe`.
fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    let base = env::var_os(variable).map(PathBuf::from);
    let base = base.or_else(|| Some(home()?.join(fallback)))?;

    Some(base.join("pepe"))
}

/// Каталог состояния, где хранятся сеансы, недавние проекты, окно, чаты и лог.
pub fn state() -> Option<PathBuf> {
    xdg("XDG_STATE_HOME", ".local/state")
}

pub fn cache() -> Option<PathBuf> {
    xdg("XDG_CACHE_HOME", ".cache")
}

pub fn config() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// Общий каталог данных `$XDG_DATA_HOME`, по умолчанию `~/.local/share`, без подкаталога редактора.
pub fn data_home() -> Option<PathBuf> {
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from);

    data.or_else(|| Some(home()?.join(".local/share")))
}

pub fn data() -> Option<PathBuf> {
    Some(data_home()?.join("pepe"))
}

/// Дополняет команду `command` запуском через `nice -n 10`, чтобы понизить приоритет.
pub fn low_priority(command: &[impl AsRef<OsStr>]) -> Vec<OsString> {
    let nice = ["nice", "-n", "10"].map(OsString::from);

    nice.into_iter()
        .chain(command.iter().map(|word| word.as_ref().to_owned()))
        .collect()
}

/// Запускает процесс в своей группе, чтобы вместе с ним завершались и его потомки.
pub fn own_group(command: &mut Command) -> &mut Command {
    command.process_group(0)
}

/// Посылает KILL группе процессов `group`. Группа существует, пока в ней есть хоть один процесс.
pub fn kill_group(group: u32) -> io::Result<Child> {
    // Если группа уже завершилась, `kill` сообщил бы об ошибке в терминал редактора.
    Command::new("kill")
        .args(["-KILL", "--", &format!("-{group}")])
        .stderr(Stdio::null())
        .spawn()
}

/// Случайный UUID от ядра.
pub fn uuid() -> Result<String, String> {
    let text =
        fs::read_to_string("/proc/sys/kernel/random/uuid").map_err(|error| error.to_string())?;

    Ok(text.trim().to_owned())
}

/// SHA-256 файла `file` шестнадцатеричной строкой; `timeout` ограничивает работу `sha256sum`.
pub fn sha256(file: &Path, timeout: Duration) -> Result<String, String> {
    let output = process::call("sha256sum", &[file], None, None, timeout)?;

    Ok(output
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned())
}

#[cfg(feature = "tests")]
pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Не дают ли права доступа обойти себя: под суперпользователем закрытый каталог читается.
/// Тесты закрытых файлов и каталогов без этого ничего не проверяют.
#[cfg(feature = "tests")]
pub fn permissions_are_enforced() -> bool {
    static ENFORCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

    *ENFORCED.get_or_init(|| {
        let dir = crate::infra::util::TempDir::new("permissions");
        let closed = dir.join("closed");
        fs::create_dir(&closed).unwrap();
        set_mode(&closed, 0).unwrap();
        let readable = fs::read_dir(&closed).is_ok();
        set_mode(&closed, 0o700).unwrap();

        !readable
    })
}

#[cfg(feature = "tests")]
pub fn mode(path: &Path) -> io::Result<u32> {
    use std::os::unix::fs::PermissionsExt;

    Ok(fs::metadata(path)?.permissions().mode())
}

/// Закрыт ли файл `path` для записи. Суперпользователю система разрешает писать в любой файл,
/// поэтому отдельно проверяются права: если они не дают писать никому, файл закрыт и для него.
pub fn is_read_only(path: &Path) -> bool {
    use rustix::{
        fs::{Access, access},
        io::Errno,
    };

    fs::metadata(path).is_ok_and(|metadata| metadata.permissions().readonly())
        || matches!(
            access(path, Access::WRITE_OK),
            Err(Errno::ACCESS | Errno::PERM | Errno::ROFS)
        )
}

/// Создаёт каталог `path`, доступный только владельцу. Если имя занято, возвращает ошибку.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)
}

/// Делает создаваемый файл доступным только владельцу.
pub fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

/// Создаёт символьную ссылку `link` на `target`.
pub fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Байты пути без преобразования.
pub fn bytes(path: &OsStr) -> &[u8] {
    path.as_bytes()
}

/// Путь из байтов без преобразования.
pub fn os_str(bytes: &[u8]) -> &OsStr {
    OsStr::from_bytes(bytes)
}

pub fn os_string(bytes: Vec<u8>) -> OsString {
    OsString::from_vec(bytes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn permissions_are_enforced_for_everyone_but_the_superuser() {
        let superuser = std::env::var("USER").is_ok_and(|user| user == "root")
            || std::fs::read_dir("/root").is_ok();

        assert_eq!(super::permissions_are_enforced(), !superuser);
    }
}
