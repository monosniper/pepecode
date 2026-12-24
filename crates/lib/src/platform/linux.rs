//! Реализация зависимых от системы функций для Linux.

mod watch;

use std::{
    env,
    ffi::{CStr, CString, OsStr, OsString},
    fs::{self, File, OpenOptions},
    io,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use rustix::{
    fs::{
        Access, OFlags, XattrFlags, access, fgetxattr, fgetxattr_query, flistxattr,
        flistxattr_query, fsetxattr, statvfs,
    },
    io::Errno,
    process::{Pid, Signal, kill_process_group, test_kill_process},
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

/// Каталог из переменной `variable`; если она не задана, пуста или путь в ней относительный -
/// `~/<fallback>`.
fn xdg_base(variable: &str, fallback: &str) -> Option<PathBuf> {
    let base = env::var_os(variable).map(PathBuf::from);

    base.filter(|base| base.is_absolute())
        .or_else(|| Some(home()?.join(fallback)))
}

fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    Some(xdg_base(variable, fallback)?.join("pepe"))
}

/// Каталог состояния, где хранятся сеансы, недавние проекты, окно, чаты и лог.
pub fn state() -> Option<PathBuf> {
    let base = xdg_base("XDG_STATE_HOME", ".local/state")?;

    Some(base.join(crate::updates::app_id()))
}

pub fn cache() -> Option<PathBuf> {
    xdg("XDG_CACHE_HOME", ".cache")
}

pub fn config() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// Общий каталог данных `$XDG_DATA_HOME`, по умолчанию `~/.local/share`, без подкаталога редактора.
pub fn data_home() -> Option<PathBuf> {
    xdg_base("XDG_DATA_HOME", ".local/share")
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

/// Запускает `command` на месте этого процесса. Возвращается, только если это не удалось.
pub fn replace_process(command: &mut Command) -> io::Error {
    command.exec()
}

/// Посылает KILL группе процессов `group`. Группа существует, пока в ней есть хоть один процесс.
pub fn kill_group(group: u32) -> io::Result<()> {
    let group = process_id(group).ok_or(io::ErrorKind::InvalidInput)?;

    Ok(kill_process_group(group, Signal::KILL)?)
}

/// Просит группу процессов `group` завершиться (сигнал TERM).
pub fn terminate_group(group: u32) -> io::Result<()> {
    let group = process_id(group).ok_or(io::ErrorKind::InvalidInput)?;

    Ok(kill_process_group(group, Signal::TERM)?)
}

fn process_id(id: u32) -> Option<Pid> {
    Pid::from_raw(id.try_into().ok()?)
}

/// Жив ли процесс `id`. Чужой процесс, которому нельзя послать сигнал, тоже жив.
pub fn is_process_alive(id: u32) -> bool {
    process_id(id).is_some_and(|id| test_kill_process(id) != Err(Errno::SRCH))
}

/// Программы всех процессов, о которых система разрешает узнать.
pub fn running_programs() -> Vec<PathBuf> {
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();

    processes
        .filter_map(|process| fs::read_link(process.path().join("exe")).ok())
        .collect()
}

/// Сколько байт можно записать на диск, где лежит каталог `directory`.
pub fn free_space(directory: &Path) -> io::Result<u64> {
    let volume = statvfs(directory)?;

    Ok(volume.f_bavail.saturating_mul(volume.f_frsize))
}

/// Можно ли запустить файл `path`.
pub fn is_executable(path: &Path) -> bool {
    path.is_file() && access(path, Access::EXEC_OK).is_ok()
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
    Ok(fs::metadata(path)?.permissions().mode())
}

/// Создаёт канал `path`: чтение из него ждёт писателя.
#[cfg(feature = "tests")]
pub fn fifo(path: &Path) -> io::Result<()> {
    let mode = rustix::fs::Mode::from_raw_mode(0o600);

    Ok(rustix::fs::mknodat(
        rustix::fs::CWD,
        path,
        rustix::fs::FileType::Fifo,
        mode,
        0,
    )?)
}

/// Создаёт сокет `path`: файл, который нельзя скопировать.
#[cfg(feature = "tests")]
pub fn socket(path: &Path) -> io::Result<()> {
    std::os::unix::net::UnixListener::bind(path).map(drop)
}

/// Имя расширенного атрибута тестов.
#[cfg(feature = "tests")]
const TEST_ATTRIBUTE: &str = "user.pepe.test";

/// Ставит файлу `path` расширенный атрибут тестов. Ошибка - файловая система их не хранит.
#[cfg(feature = "tests")]
pub fn set_attribute(path: &Path, value: &str) -> io::Result<()> {
    let flags = XattrFlags::empty();

    Ok(rustix::fs::setxattr(
        path,
        TEST_ATTRIBUTE,
        value.as_bytes(),
        flags,
    )?)
}

/// Значение расширенного атрибута тестов у файла `path`.
#[cfg(feature = "tests")]
pub fn attribute_value(path: &Path) -> io::Result<String> {
    let name = CString::new(TEST_ATTRIBUTE)?;
    let value = attribute(&File::open(path)?, &name)?;

    Ok(String::from_utf8_lossy(&value).into_owned())
}

/// Закрыт ли файл `path` для записи. Суперпользователю система разрешает писать в любой файл,
/// поэтому отдельно проверяются права: если они не дают писать никому, файл закрыт и для него.
pub fn is_read_only(path: &Path) -> bool {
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

/// Создаёт каталог `path` вместе с родителями и закрывает его от других пользователей, даже если он
/// уже был.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;

    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

/// Есть ли у файла другие имена, жёсткие ссылки: переименование поверх него отвязало бы это имя.
pub fn has_other_names(metadata: &fs::Metadata) -> bool {
    metadata.nlink() > 1
}

/// Передаёт файлу `file` владельца, права и расширенные атрибуты (в том числе ACL) файла `path` с
/// метаданными `metadata`. Ошибка - что-то передать нельзя.
pub fn copy_attributes(path: &Path, metadata: &fs::Metadata, file: &File) -> io::Result<()> {
    let own_metadata = file.metadata()?;
    let is_other = |own: u32, wanted: u32| (own != wanted).then_some(wanted);
    let owner = is_other(own_metadata.uid(), metadata.uid());
    let group = is_other(own_metadata.gid(), metadata.gid());
    if owner.or(group).is_some() {
        std::os::unix::fs::fchown(file, owner, group)?;
    }
    file.set_permissions(metadata.permissions())?;
    let source = File::open(path)?;
    for name in attribute_names(&source)? {
        let value = attribute(&source, &name)?;
        if attribute(file, &name).ok().as_ref() != Some(&value) {
            fsetxattr(file, &*name, &value, XattrFlags::empty())?;
        }
    }

    Ok(())
}

/// Имена расширенных атрибутов файла. Если файловая система их не хранит, список пуст.
fn attribute_names(file: &File) -> io::Result<Vec<CString>> {
    let mut names = match flistxattr_query(file) {
        Err(Errno::NOTSUP) => return Ok(Vec::new()),
        length => vec![0; length?],
    };
    let length = flistxattr(file, &mut *names)?;
    names.truncate(length);

    Ok(names
        .split(|&byte| byte == 0)
        .filter(|name| !name.is_empty())
        .filter_map(|name| CString::new(name).ok())
        .collect())
}

fn attribute(file: &File, name: &CStr) -> io::Result<Vec<u8>> {
    let mut value = vec![0; fgetxattr_query(file, name)?];
    let length = fgetxattr(file, name, &mut *value)?;
    value.truncate(length);

    Ok(value)
}

/// Открывает файл `path` для записи на месте. Файл только для чтения на время открытия получает
/// право записи, если `overwrite_read_only`.
pub fn open_in_place(
    path: &Path,
    metadata: &fs::Metadata,
    overwrite_read_only: bool,
) -> io::Result<File> {
    let open = || OpenOptions::new().read(true).write(true).open(path);
    match open() {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied && overwrite_read_only => {}
        result => return result,
    }
    let mode = metadata.permissions().mode();
    fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o600))?;
    let file = open();
    fs::set_permissions(path, metadata.permissions())?;

    file
}

/// Делает создаваемый файл доступным только владельцу.
pub fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

/// Открытие канала не ждёт другой его стороны.
pub fn non_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    options.custom_flags(OFlags::NONBLOCK.bits().cast_signed())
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
    use super::*;
    use crate::{
        files::disk::save,
        infra::util::{TempDir, is_rerun},
    };

    #[test]
    fn empty_and_relative_directory_variables_are_ignored() {
        let name = "platform::linux::tests::empty_and_relative_directory_variables_are_ignored";
        let variables = "HOME=/home/u XDG_STATE_HOME= XDG_CONFIG_HOME=conf XDG_CACHE_HOME=/c \\
                         XDG_DATA_HOME=./d";
        if !is_rerun(variables, name) {
            return;
        }
        assert_eq!(state(), Some("/home/u/.local/state/pepe".into()));
        assert_eq!(config(), Some("/home/u/.config/pepe".into()));
        assert_eq!(cache(), Some("/c/pepe".into()));
        assert_eq!(data(), Some("/home/u/.local/share/pepe".into()));
    }

    /// Процесс теста заменяет себя сценарием оболочки: дальше этой строки он не идёт.
    #[test]
    fn process_is_replaced_in_place() {
        const DIRECTORY: &str = "PEPE_TEST_REPLACE";
        let name = "platform::linux::tests::process_is_replaced_in_place";
        let Some(directory) = env::var_os(DIRECTORY) else {
            let directory = TempDir::new("replace-process");
            let child = Command::new(env::current_exe().unwrap())
                .args(["--exact", name])
                .env(DIRECTORY, &*directory)
                .stdout(std::process::Stdio::null())
                .spawn();
            let mut child = child.unwrap();
            assert!(child.wait().unwrap().success());
            let id = fs::read_to_string(directory.join("id")).unwrap();
            assert_eq!(id.trim(), child.id().to_string());
            return;
        };
        let file = Path::new(&directory).join("id");
        let mut missing = Command::new("/nonexistent/pepe");
        assert_eq!(
            replace_process(&mut missing).kind(),
            io::ErrorKind::NotFound
        );
        let script = format!("echo $$ > '{}'", file.display());
        panic!(
            "{}",
            replace_process(Command::new("sh").args(["-c", &script]))
        );
    }

    #[test]
    fn owner_and_extended_attributes_are_kept() {
        let directory = TempDir::new("save-attributes");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        if set_attribute(&path, "v").is_err() {
            // Файловая система каталога для временных файлов атрибутов не хранит.
            return;
        }
        // Чужой файл может сделать только суперпользователь.
        let _ = std::os::unix::fs::chown(&path, Some(12345), Some(12346));
        let owner = |path: &Path| {
            let metadata = fs::metadata(path).unwrap();

            (metadata.uid(), metadata.gid(), metadata.mode())
        };
        let old_owner = owner(&path);
        save::replace(&path, None, |writer| writer.write_all(b"new")).unwrap();
        assert_eq!(attribute_value(&path).unwrap(), "v");
        assert_eq!(owner(&path), old_owner);
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }

    #[test]
    fn permissions_are_enforced_for_everyone_but_the_superuser() {
        let superuser = std::env::var("USER").is_ok_and(|user| user == "root")
            || std::fs::read_dir("/root").is_ok();

        assert_eq!(super::permissions_are_enforced(), !superuser);
    }
}
