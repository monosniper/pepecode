//! Зависимое от системы под Linux.

mod folder_dialog;
mod watch;

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

pub use folder_dialog::Chooser;
pub use watch::Watcher;

use crate::infra::process::{self, LOCAL};
use crate::text::Phrase;

/// Готовая сборка языкового сервера PHP (PHPantom) и SHA-256 её архива: версия закреплена,
/// чтобы установка давала один и тот же сервер.
pub const PHPANTOM: Option<(&str, &str)> = Some((
    "https://github.com/PHPantom-dev/phpantom_lsp/releases/download/1.1.0/phpantom_lsp-x86_64-unknown-linux-gnu.tar.gz",
    "f374e72ebd51d5e991bb0e7e395ec3a49b3dc75f101e69e4743f908515e9d7e7",
));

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

/// Открывает `target` (файл или ссылку) программой по умолчанию через `xdg-open`, не ожидая её.
pub fn open(target: &OsStr) -> Result<(), String> {
    let mut child = Command::new("xdg-open")
        .arg(target)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("xdg-open: {error}"))?;
    // Завершившийся xdg-open не остаётся висеть процессом-зомби.
    crate::infra::guard::spawn("xdg-open", move || child.wait());

    Ok(())
}

/// Убирает `path` в корзину через `gio trash`; возвращает адрес в корзине, если он нашёлся.
pub fn trash(path: &Path) -> Result<Option<String>, String> {
    let before = trashed(path);
    let trash = [OsStr::new("trash"), OsStr::new("--"), path.as_os_str()];
    process::call("gio", &trash, None, None, LOCAL).map_err(|reason| {
        Phrase::TrashFailed {
            path: &path.display(),
            reason: &reason,
        }
        .to_string()
    })?;

    Ok(trashed(path).into_iter().find(|uri| !before.contains(uri)))
}

/// Адреса в корзине того, что лежало в `path`.
fn trashed(path: &Path) -> Vec<String> {
    let real = (path.parent().and_then(|dir| fs::canonicalize(dir).ok()))
        .zip(path.file_name())
        .map(|(dir, name)| dir.join(name));
    let list = [OsStr::new("trash"), OsStr::new("--list")];
    let listed = process::call("gio", &list, None, None, LOCAL).unwrap_or_default();

    (listed.lines())
        .filter_map(|line| line.split_once('\t'))
        .filter(|(_, from)| Path::new(from) == path || Some(Path::new(from)) == real.as_deref())
        .map(|(uri, _)| uri.to_owned())
        .collect()
}

/// Возвращает из корзины то, что лежит в ней по адресу `uri`, на прежнее место.
pub fn restore(uri: &str) -> Result<(), String> {
    let restore = [
        OsStr::new("trash"),
        OsStr::new("--restore"),
        OsStr::new(uri),
    ];

    process::call("gio", &restore, None, None, LOCAL).map(drop)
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

/// Права файла `path` (биты режима).
#[cfg(test)]
pub fn mode(path: &Path) -> io::Result<u32> {
    use std::os::unix::fs::PermissionsExt;

    Ok(fs::metadata(path)?.permissions().mode())
}

#[cfg(test)]
pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode))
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
