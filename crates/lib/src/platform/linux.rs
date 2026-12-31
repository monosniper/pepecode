//! Реализация зависимых от системы функций для Linux.

mod clipboard;
mod file_dialogs;
mod packages;
pub mod secrets;
pub mod shell;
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

pub use clipboard::SystemClipboard;
pub use file_dialogs::{choose_folder, choose_program, choose_save_path};
pub use packages::{PACKAGE_MANAGER, install_command, package_installer, package_of};
use rustix::{
    fs::{
        Access, CWD, OFlags, RenameFlags, XattrFlags, access, fgetxattr, fgetxattr_query,
        flistxattr, flistxattr_query, fremovexattr, fsetxattr, fstatfs, renameat_with, statvfs,
        syncfs,
    },
    io::Errno,
    process::{Pid, Signal, kill_process_group, test_kill_process},
};
pub use watch::Watcher;

use crate::infra::{failure::Failure, process};

/// Имя системы, по которому выбирается готовая сборка языкового сервера
/// (`registry::Build::system`).
pub const SYSTEM: Option<&str> = match cfg!(target_arch = "x86_64") {
    true => Some("x86_64-linux"),
    false => None,
};

/// Конец имени файла динамической библиотеки: в таких лежат грамматики подсветки.
pub const LIBRARY_EXTENSION: &str = "so";

/// Файл, который всегда пуст и принимает любую запись.
pub const NULL_FILE: &str = "/dev/null";

/// Файл, запись в который попадает в вывод ошибок самой программы.
pub const ERROR_OUTPUT_FILE: Option<&str> = Some("/dev/stderr");

/// Каталоги настроек, данных и состояния в том виде, в каком их показывают образец настроек и справка
/// команды.
pub const SHOWN_CONFIG: &str = "~/.config/pepe";
pub const SHOWN_DATA: &str = "~/.local/share/pepe";
pub const SHOWN_STATE: &str = "~/.local/state/pepe";

/// Домашний каталог из `HOME`; пустой и относительный путь не годится: он вёл бы в текущий каталог.
pub fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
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

/// Каталог состояния, где хранятся сеансы, недавние проекты, окно и лог.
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

/// Каталог, в котором лежат команды программ, поставленных пользователем для себя.
pub fn user_programs() -> Option<PathBuf> {
    Some(home()?.join(".local/bin"))
}

/// Где искать программы сверх `PATH`: `~/.cargo/bin` и каталоги node под nvm, начиная с самой новой
/// версии. Редактор, запущенный из меню приложений, не получает их в `PATH`.
pub fn program_directories(home: &Path) -> Vec<PathBuf> {
    let version = |bin_dir: &PathBuf| {
        let version_name = bin_dir
            .parent()?
            .file_name()?
            .to_str()?
            .trim_start_matches('v')
            .to_owned();

        Some(
            version_name
                .split('.')
                .map(|part| part.parse().unwrap_or(0))
                .collect::<Vec<u32>>(),
        )
    };
    let mut nvm_dirs: Vec<PathBuf> = fs::read_dir(home.join(".nvm/versions/node"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("bin"))
        .collect();
    nvm_dirs.sort_by_key(|bin_dir| std::cmp::Reverse(version(bin_dir)));

    std::iter::once(home.join(".cargo/bin"))
        .chain(nvm_dirs)
        .collect()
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

/// Посылает KILL группе процессов `group`; если её уже нет, делать нечего. Ошибка - процессы группы
/// чужие и работают дальше.
pub fn kill_group(group: u32) -> io::Result<()> {
    let group = process_id(group).ok_or(io::ErrorKind::InvalidInput)?;

    match kill_process_group(group, Signal::KILL) {
        Err(Errno::SRCH) => Ok(()),
        result => Ok(result?),
    }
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

/// Аргументы процессов программы `name`, которые работают в каталоге `directory` или внутри него.
/// Процесс программы с таким именем, о каталоге которого система не говорит (он чужой), тоже
/// здесь. `None` - система о процессах не рассказывает.
pub fn running_commands(name: &str, directory: &Path) -> Option<Vec<Vec<String>>> {
    commands_of(
        Path::new("/proc"),
        &|link| fs::read_link(link),
        name,
        directory,
    )
}

/// `running_commands` по каталогу процессов `processes`; ссылки в нём читает `read_link`.
fn commands_of(
    processes: &Path,
    read_link: &dyn Fn(&Path) -> io::Result<PathBuf>,
    name: &str,
    directory: &Path,
) -> Option<Vec<Vec<String>>> {
    let is_hidden = |error: &io::Error| error.kind() == io::ErrorKind::PermissionDenied;
    let commands = fs::read_dir(processes)
        .ok()?
        .flatten()
        .filter_map(|process| {
            let process = process.path();
            let is_named = match read_link(&process.join("exe")) {
                Ok(program) => program.file_name()? == name,
                // Имя процесса видно и у чужого.
                Err(error) if is_hidden(&error) => {
                    fs::read_to_string(process.join("comm")).ok()?.trim_end() == name
                }
                Err(_) => return None,
            };
            let is_inside = match read_link(&process.join("cwd")) {
                Ok(working_directory) => working_directory.starts_with(directory),
                Err(error) => is_hidden(&error),
            };
            if !is_named || !is_inside {
                return None;
            }
            let command = fs::read(process.join("cmdline")).unwrap_or_default();
            let command = String::from_utf8_lossy(&command);

            Some(command.split_terminator('\0').map(str::to_owned).collect())
        });

    Some(commands.collect())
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

/// Местное время вида `1797861720 2026-12-21 14:02`: секунды с начала 1970 года, дата, часы и
/// минуты. Печатает его программа `date`, она же знает пояс.
pub fn local_time(timeout: Duration) -> Result<String, Failure> {
    process::call("date", &["+%s %Y-%m-%d %H:%M"], None, None, timeout)
}

/// SHA-256 файла `file` шестнадцатеричной строкой; `timeout` ограничивает работу `sha256sum`.
pub fn sha256(file: &Path, timeout: Duration) -> Result<String, Failure> {
    let mut command = process::command("sha256sum");
    command.arg(file);
    let output = process::output_of(command, None, timeout)?;
    let sum = output.split_whitespace().next().unwrap_or_default();

    // С `\` начинается строка файла, в пути которого есть `\` или перевод строки.
    Ok(sum.trim_start_matches('\\').to_owned())
}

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

/// Переименовывает `from` в `to`, не затирая занятого места: тогда ошибка - `AlreadyExists`.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Файловая система этого не умеет: остаётся проверить место прямо перед переименованием.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) if to.symlink_metadata().is_err() => {
            fs::rename(from, to)
        }
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {
            Err(io::ErrorKind::AlreadyExists.into())
        }
        result => Ok(result?),
    }
}

/// Одна ли запись диска стоит за метаданными `one` и `other`.
pub fn is_same_file(one: &fs::Metadata, other: &fs::Metadata) -> bool {
    (one.dev(), one.ino()) == (other.dev(), other.ino())
}

/// Сбрасывает на диск всё записанное в файловую систему, где лежит `path`.
pub fn sync_volume(path: &Path) -> io::Result<()> {
    Ok(syncfs(File::open(path)?)?)
}

/// Номер файла `file` на его диске; `None` - файловая система номеров не хранит и может дать тому
/// же файлу другой.
pub fn file_number(file: &File) -> Option<(u64, u64)> {
    /// `f_type` из `statfs(2)`: ext2-ext4, XFS, Btrfs, tmpfs, F2FS.
    const STABLE: [u64; 5] = [0xef53, 0x5846_5342, 0x9123_683e, 0x0102_1994, 0xf2f5_2010];
    let volume = fstatfs(file).ok()?.f_type as u64;
    let metadata = file.metadata().ok()?;

    STABLE
        .contains(&(volume & 0xffff_ffff))
        .then(|| (metadata.dev(), metadata.ino()))
}

/// Есть ли у файла другие имена, жёсткие ссылки: переименование поверх него отвязало бы это имя.
pub fn has_other_names(metadata: &fs::Metadata) -> bool {
    metadata.nlink() > 1
}

/// Передаёт файлу `file` владельца, права и расширенные атрибуты (в том числе ACL) файла `path` с
/// метаданными `metadata`. ACL, которого у `path` нет, файл теряет: он достался ему от каталога.
/// Ошибка - что-то передать нельзя.
pub fn copy_attributes(path: &Path, metadata: &fs::Metadata, file: &File) -> io::Result<()> {
    let own_metadata = file.metadata()?;
    let is_other = |own_id: u32, wanted_id: u32| (own_id != wanted_id).then_some(wanted_id);
    let owner = is_other(own_metadata.uid(), metadata.uid());
    let group = is_other(own_metadata.gid(), metadata.gid());
    if owner.or(group).is_some() {
        std::os::unix::fs::fchown(file, owner, group)?;
    }
    let source = File::open(path)?;
    let names = attribute_names(&source)?;
    let mut open_for_writing = Ok(());
    if !names.is_empty() && own_metadata.permissions().readonly() {
        open_for_writing = file.set_permissions(fs::Permissions::from_mode(0o600));
    }
    let set_attributes = || {
        open_for_writing?;
        for name in &names {
            let value = attribute(&source, name)?;
            if attribute(file, name).ok().as_ref() != Some(&value) {
                fsetxattr(file, &**name, &value, XattrFlags::empty())?;
            }
        }
        if !names.iter().any(|name| name.as_c_str() == ACCESS_ACL)
            && attribute_names(file)?
                .iter()
                .any(|name| name.as_c_str() == ACCESS_ACL)
        {
            fremovexattr(file, ACCESS_ACL)?;
        }

        Ok(())
    };
    let result = set_attributes();

    // Права ставятся последними: атрибуты файла, закрытого для записи, не меняются.
    file.set_permissions(metadata.permissions()).and(result)
}

/// Атрибут, в котором лежит ACL файла.
const ACCESS_ACL: &CStr = c"system.posix_acl_access";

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
    fs::set_permissions(path, metadata.permissions()).inspect_err(|error| {
        log!("права {} остались изменёнными: {error}", path.display());
    })?;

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

/// Путь из байтов без преобразования: здесь путём бывают любые.
pub fn os_str(bytes: &[u8]) -> Option<&OsStr> {
    Some(OsStr::from_bytes(bytes))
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

    #[test]
    fn home_that_is_not_a_full_path_is_no_home() {
        let name = "platform::linux::tests::home_that_is_not_a_full_path_is_no_home";
        for value in ["", "u"] {
            if is_rerun(&format!("HOME={value} XDG_STATE_HOME="), name) {
                assert_eq!((home(), state()), (None, None));
            }
        }
    }

    #[test]
    fn sum_of_a_file_with_a_backslash_in_its_path_is_plain() {
        let directory = TempDir::new("sha256");
        let sum = |name: &str| {
            let path = directory.join(name);
            fs::write(&path, "x").unwrap();

            sha256(&path, Duration::from_secs(10)).unwrap()
        };
        assert_eq!(sum("a\\b"), sum("ab"));
        assert_eq!(sum("ab").len(), 64);
    }

    /// Не хранит ли атрибутов файловая система каталога для временных файлов: проверять тогда нечего.
    /// В CI она обязана их хранить, иначе тест проходил бы, ничего не проверив.
    fn is_unsupported(result: io::Result<()>) -> bool {
        let not_supported = Some(Errno::NOTSUP.raw_os_error());
        match result {
            Err(error) if error.raw_os_error() == not_supported => {
                assert!(
                    env::var_os("CI").is_none(),
                    "атрибуты не проверены: {error}"
                );

                true
            }
            result => {
                result.unwrap();

                false
            }
        }
    }

    #[test]
    fn attributes_reach_a_read_only_file() {
        let directory = TempDir::new("attributes-read-only");
        let (path, copy) = (directory.join("a"), directory.join("b"));
        fs::write(&path, "x").unwrap();
        if is_unsupported(set_attribute(&path, "v")) {
            return;
        }
        set_mode(&path, 0o444).unwrap();
        fs::write(&copy, "x").unwrap();
        set_mode(&copy, 0o444).unwrap();
        let metadata = fs::metadata(&path).unwrap();
        copy_attributes(&path, &metadata, &File::open(&copy).unwrap()).unwrap();
        assert_eq!(attribute_value(&copy).unwrap(), "v");
        assert_eq!(mode(&copy).unwrap() & 0o777, 0o444);
    }

    /// ACL каталога достаётся каждому новому файлу в нём, в том числе временному файлу записи.
    #[test]
    fn saved_file_does_not_get_the_acl_of_its_directory() {
        let directory = TempDir::new("acl");
        let path = directory.join("a.txt");
        fs::write(&path, "x").unwrap();
        set_mode(&path, 0o600).unwrap();
        // Версия 2, затем записи: вид, права, номер. Права на всё получает и пользователь 12345.
        let any = u32::MAX;
        let entries = [
            (1, 7, any),
            (2, 7, 12345),
            (4, 7, any),
            (16, 7, any),
            (32, 0, any),
        ];
        let mut acl = 2u32.to_le_bytes().to_vec();
        for (kind, permissions, id) in entries {
            acl.extend(u16::to_le_bytes(kind));
            acl.extend(u16::to_le_bytes(permissions));
            acl.extend(u32::to_le_bytes(id));
        }
        let name = c"system.posix_acl_default";
        let result = rustix::fs::setxattr(&*directory, name, &acl, XattrFlags::empty());
        if is_unsupported(result.map_err(io::Error::from)) {
            return;
        }
        save::replace(&path, None, |writer| writer.write_all(b"y")).unwrap();
        let file = File::open(&path).unwrap();
        let no_attribute = io::Error::from(rustix::io::Errno::NODATA).raw_os_error();
        let error = attribute(&file, ACCESS_ACL).unwrap_err();
        assert_eq!(error.raw_os_error(), no_attribute, "{error}");
        assert_eq!(mode(&path).unwrap() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&path).unwrap(), "y");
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
        let mut missing_program = Command::new("/nonexistent/pepe");
        assert_eq!(
            replace_process(&mut missing_program).kind(),
            io::ErrorKind::NotFound
        );
        let mut script = Command::new("sh");
        script.args(["-c", "echo $$ > \"$1\"", "sh"]).arg(&file);
        panic!("{}", replace_process(&mut script));
    }

    /// О чужом процессе система не говорит ни программы, ни каталога: он на счету по имени.
    #[test]
    fn command_of_another_user_is_seen_by_its_name() {
        let processes = crate::infra::util::TempDir::new("processes");
        let project = Path::new("/проект");
        let git = "/usr/bin/git";
        let hidden = io::ErrorKind::PermissionDenied;
        let gone = io::ErrorKind::NotFound;
        type Link = Result<&'static str, io::ErrorKind>;
        let known: [(&str, Link, Link, &str); 8] = [
            ("1", Ok(git), Ok("/проект/src"), "git"),
            ("2", Ok(git), Ok("/другой"), "git"),
            ("3", Ok("/bin/sh"), Ok("/проект"), "sh"),
            ("4", Err(hidden), Err(hidden), "git"),
            ("5", Err(hidden), Err(hidden), "sshd"),
            ("6", Ok(git), Err(hidden), "git"),
            // Завершённый процесс, которого ещё не дождались.
            ("7", Err(gone), Err(gone), "git"),
            ("8", Err(hidden), Ok("/другой"), "git"),
        ];
        for (id, _, _, name) in &known {
            fs::create_dir(processes.join(id)).unwrap();
            fs::write(processes.join(id).join("comm"), format!("{name}\n")).unwrap();
            fs::write(
                processes.join(id).join("cmdline"),
                format!("{name}\0{id}\0"),
            )
            .unwrap();
        }
        let read_link = |link: &Path| {
            let id = link.parent().unwrap().file_name().unwrap();
            let (_, program, directory, _) = known.iter().find(|it| id == it.0).unwrap();
            let target = if link.ends_with("exe") {
                program
            } else {
                directory
            };

            target.map(PathBuf::from).map_err(io::Error::from)
        };
        let commands = commands_of(&processes, &read_link, "git", project).unwrap();
        let mut ids: Vec<&str> = commands.iter().map(|words| words[1].as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["1", "4", "6"]);
    }

    #[test]
    fn owner_and_extended_attributes_are_kept() {
        let directory = TempDir::new("save-attributes");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        if is_unsupported(set_attribute(&path, "v")) {
            return;
        }
        // Чужой файл может сделать только суперпользователь, без его прав проверяется свой.
        if rustix::process::geteuid().is_root() {
            std::os::unix::fs::chown(&path, Some(12345), Some(12346)).unwrap();
        }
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
        let is_superuser = rustix::process::geteuid().is_root();

        assert_eq!(super::permissions_are_enforced(), !is_superuser);
    }
}
