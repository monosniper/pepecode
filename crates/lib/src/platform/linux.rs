//! Зависимое от системы под Linux.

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

/// Система для выбора готовой сборки языкового сервера (`registry::Build::system`).
pub const SYSTEM: Option<&str> = match cfg!(target_arch = "x86_64") {
    true => Some("x86_64-linux"),
    false => None,
};

pub fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

/// `$<variable>/pepe`, по умолчанию `~/<fallback>/pepe`.
fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    let base = env::var_os(variable).map(PathBuf::from);
    let base = base.or_else(|| Some(home()?.join(fallback)))?;

    Some(base.join("pepe"))
}

/// Каталог состояния: сеансы, недавние проекты, окно, чаты, лог.
pub fn state() -> Option<PathBuf> {
    xdg("XDG_STATE_HOME", ".local/state")
}

pub fn cache() -> Option<PathBuf> {
    xdg("XDG_CACHE_HOME", ".cache")
}

pub fn config() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// Каталог данных: `$XDG_DATA_HOME`, по умолчанию `~/.local/share`, без подкаталога редактора.
pub fn data_home() -> Option<PathBuf> {
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from);

    data.or_else(|| Some(home()?.join(".local/share")))
}

pub fn data() -> Option<PathBuf> {
    Some(data_home()?.join("pepe"))
}

/// Команда `command` (программа и аргументы) с пониженным приоритетом: через `nice -n 10`.
pub fn low_priority(command: &[impl AsRef<OsStr>]) -> Vec<OsString> {
    let nice = ["nice", "-n", "10"].map(OsString::from);

    nice.into_iter()
        .chain(command.iter().map(|word| word.as_ref().to_owned()))
        .collect()
}

/// Процесс запускается в своей группе: с ним завершается и то, что он запустил.
pub fn own_group(command: &mut Command) -> &mut Command {
    command.process_group(0)
}

/// Шлёт KILL группе процессов `group`; группа жива, пока в ней есть хоть один процесс.
pub fn kill_group(group: u32) -> io::Result<Child> {
    // Группа, которая уже завершилась сама, - не повод писать в терминал редактора.
    Command::new("kill")
        .args(["-KILL", "--", &format!("-{group}")])
        .stderr(Stdio::null())
        .spawn()
}

/// Случайный UUID от ядра.
pub fn uuid() -> Result<String, String> {
    let id =
        fs::read_to_string("/proc/sys/kernel/random/uuid").map_err(|error| error.to_string())?;

    Ok(id.trim().to_owned())
}

/// SHA-256 файла `file` шестнадцатеричной строкой; `limit` - срок `sha256sum`.
pub fn sha256(file: &Path, limit: Duration) -> Result<String, String> {
    let sum = process::call("sha256sum", &[file], None, None, limit)?;

    Ok(sum.split_whitespace().next().unwrap_or_default().to_owned())
}

#[cfg(feature = "tests")]
pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(feature = "tests")]
pub fn mode(path: &Path) -> io::Result<u32> {
    use std::os::unix::fs::PermissionsExt;

    Ok(fs::metadata(path)?.permissions().mode())
}

/// Закрыт ли файл `path` для записи. Суперпользователю система разрешает писать в любой файл,
/// поэтому файл, в который права не дают писать никому, закрыт и для него.
pub fn is_read_only(path: &Path) -> bool {
    use rustix::{
        fs::{Access, access},
        io::Errno,
    };

    fs::metadata(path).is_ok_and(|file| file.permissions().readonly())
        || matches!(
            access(path, Access::WRITE_OK),
            Err(Errno::ACCESS | Errno::PERM | Errno::ROFS)
        )
}

/// Новый каталог `path`, доступный только владельцу; занятое имя - отказ.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)
}

/// Создаваемый файл доступен только владельцу.
pub fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

/// Символьная ссылка `link` на `target`.
pub fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Байты пути как есть.
pub fn bytes(path: &OsStr) -> &[u8] {
    path.as_bytes()
}

/// Путь из байтов как есть.
pub fn os_str(bytes: &[u8]) -> &OsStr {
    OsStr::from_bytes(bytes)
}

pub fn os_string(bytes: Vec<u8>) -> OsString {
    OsString::from_vec(bytes)
}
