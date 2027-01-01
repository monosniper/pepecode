//! Реализация для систем, кроме Linux: зависимые от системы функции не поддерживаются и возвращают
//! ошибку или пустое значение.

use std::{
    ffi::{OsStr, OsString, c_void},
    fs::{File, Metadata, OpenOptions},
    io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use super::{FileChange, SaveDialog, WatchScope};
use crate::{
    infra::{failure::Failure, proxy::Proxy},
    text::{Phrase, UiText, t},
};

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        Failure::from(UiText::Unsupported),
    )
}

/// Менеджер пакетов; здесь ставить программы средствами системы нечем.
pub fn package_manager() -> Option<&'static str> {
    None
}

pub fn package_of(_: &str) -> Option<&'static str> {
    None
}

pub fn install_command(_: &str) -> Option<String> {
    None
}

pub fn package_installer(_: &str) -> Option<Vec<OsString>> {
    None
}

/// Хранилища секретов нет, и поставить его нельзя.
pub mod secrets {
    use crate::{infra::failure::Failure, text::UiText};

    pub const PROGRAM: Option<&str> = None;

    pub fn is_available() -> bool {
        false
    }

    pub fn read(_: &str) -> Result<Option<String>, Failure> {
        Ok(None)
    }

    pub fn save(_: &str, _: &str) -> Result<(), Failure> {
        Err(UiText::Unsupported.into())
    }

    pub fn remove(_: &str) -> Result<(), Failure> {
        Err(UiText::Unsupported.into())
    }
}

/// Командной оболочки нет: свои проверки и команды форматирования не запускаются.
pub mod shell {
    use std::{
        ffi::{OsStr, OsString},
        path::Path,
    };

    use crate::{infra::failure::Failure, platform::ScriptSample, text::UiText};

    pub const CHECK_SAMPLE: Option<ScriptSample> = None;

    pub fn is_shell(_: &str) -> bool {
        false
    }

    pub fn nested_command(_: &[String]) -> Option<&str> {
        None
    }

    pub fn with_paths(command: &str, _: &str, _: &[&Path]) -> OsString {
        command.into()
    }

    pub fn command(_: &OsStr) -> Result<Vec<OsString>, Failure> {
        Err(UiText::Unsupported.into())
    }

    pub fn is_failure(_: i32) -> bool {
        false
    }

    /// Слово без изменений: оно только показывается.
    pub fn quoted(word: &str) -> String {
        word.to_owned()
    }

    pub fn quoted_path(path: &Path) -> OsString {
        path.as_os_str().to_owned()
    }

    pub fn copied_path(path: &Path) -> String {
        pepe_core::visible_path(path).into_text()
    }

    pub fn quoted_home(home: &Path) -> String {
        home.to_string_lossy().into_owned()
    }

    pub fn build_directory_command(_: &Path, _: impl FnOnce(&str) -> String) -> Option<String> {
        None
    }

    pub fn unpack_archive_command(_: &Path, _: &str, _: &str) -> Option<String> {
        None
    }
}

/// Буфер обмена, в котором ничего не лежит.
pub struct SystemClipboard;

impl SystemClipboard {
    /// # Safety
    ///
    /// Требований к `display` нет: он не используется.
    pub unsafe fn new(_: *mut c_void) -> Self {
        SystemClipboard
    }

    pub fn store(&self, _: String) {}

    pub fn load(&self) -> Result<Option<String>, Failure> {
        Err(UiText::Unsupported.into())
    }
}

/// Конец имени файла динамической библиотеки.
pub const LIBRARY_EXTENSION: &str = std::env::consts::DLL_EXTENSION;

/// Файл, который всегда пуст и принимает любую запись.
pub const NULL_FILE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

pub const ERROR_OUTPUT_FILE: Option<&str> = None;

/// Каталогов настроек, данных и состояния здесь нет, поэтому в образце настроек и в справке команды
/// стоит только имя.
pub const SHOWN_CONFIG: &str = "pepe";
pub const SHOWN_DATA: &str = "pepe";
pub const SHOWN_STATE: &str = "pepe";

/// Имя системы, по которому выбирается готовая сборка языкового сервера; для этой системы сборок
/// нет.
pub const SYSTEM: Option<&str> = None;

/// Показывает системное окно сохранения и ждёт ответа, поэтому вызывать её из UI-потока нельзя.
/// `None` - пользователь отказался.
pub fn choose_save_path(dialog: &SaveDialog) -> Result<Option<PathBuf>, Failure> {
    let mut window = rfd::FileDialog::new()
        .set_title(t(UiText::SaveDialogTitle))
        .set_file_name(&dialog.name);
    if let Some(folder) = &dialog.folder {
        window = window.set_directory(folder);
    }

    Ok(window.save_file())
}

/// Показывает системное окно выбора директории и ждёт ответа, поэтому вызывать её из UI-потока
/// нельзя. `None` - пользователь отказался.
pub fn choose_folder() -> Result<Option<PathBuf>, Failure> {
    let window = rfd::FileDialog::new().set_title(t(UiText::OpenFolder));

    Ok(window.pick_folder())
}

/// Показывает системное окно выбора файла программы `program` и ждёт ответа, поэтому вызывать её из
/// UI-потока нельзя. `None` - пользователь отказался.
pub fn choose_program(program: &str) -> Result<Option<PathBuf>, Failure> {
    let window =
        rfd::FileDialog::new().set_title(Phrase::ChooseProgram(program.into()).to_string());

    Ok(window.pick_file())
}

/// Слежка за каталогами.
#[derive(Debug)]
pub struct Watcher;

impl Watcher {
    pub fn start(_: Proxy<Result<(Vec<FileChange>, bool), Failure>>) -> io::Result<Self> {
        Err(unsupported())
    }

    pub fn watch(&mut self, _: &Path, _: WatchScope) -> io::Result<()> {
        Err(unsupported())
    }

    pub fn rename(&mut self, _: &Path, _: &Path) {}

    pub fn unwatch(&mut self, _: &Path) {}

    pub fn clear(&mut self) {}
}

pub fn home() -> Option<PathBuf> {
    None
}

pub fn state() -> Option<PathBuf> {
    None
}

pub fn cache() -> Option<PathBuf> {
    None
}

pub fn config() -> Option<PathBuf> {
    None
}

pub fn data_home() -> Option<PathBuf> {
    None
}

pub fn data() -> Option<PathBuf> {
    None
}

pub fn user_programs() -> Option<PathBuf> {
    None
}

pub fn program_directories(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".cargo/bin")]
}

/// Возвращает команду без изменений: понижать приоритет здесь нечем.
pub fn low_priority(command: &[impl AsRef<OsStr>]) -> Vec<OsString> {
    command
        .iter()
        .map(|word| word.as_ref().to_owned())
        .collect()
}

pub fn own_group(command: &mut Command) -> &mut Command {
    command
}

pub fn terminate_group(_: u32) -> io::Result<()> {
    Err(unsupported())
}

pub fn kill_group(_: u32) -> io::Result<()> {
    Err(unsupported())
}

pub fn is_process_alive(_: u32) -> bool {
    true
}

pub fn replace_process(_: &mut Command) -> io::Error {
    unsupported()
}

pub fn running_programs() -> Vec<PathBuf> {
    Vec::new()
}

pub fn running_commands(_: &str, _: &Path) -> Option<Vec<Vec<String>>> {
    None
}

pub fn free_space(_: &Path) -> io::Result<u64> {
    Err(unsupported())
}

/// Между проверкой места и переименованием его могут занять: системного запрета здесь нет.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match to.symlink_metadata() {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(_) => std::fs::rename(from, to),
    }
}

pub fn is_same_file(_: &std::fs::Metadata, _: &std::fs::Metadata) -> bool {
    false
}

pub fn sync_volume(_: &Path) -> io::Result<()> {
    Ok(())
}

pub fn file_number(_: &std::fs::File) -> Option<(u64, u64)> {
    None
}

pub fn is_executable(path: &Path) -> bool {
    path.is_file()
}

pub fn local_time(_: Duration) -> Result<String, Failure> {
    Err(t(UiText::Unsupported).into())
}

pub fn sha256(_: &Path, _: Duration) -> Result<String, Failure> {
    Err(UiText::Unsupported.into())
}

pub fn mode(_: &Path) -> io::Result<u32> {
    Err(unsupported())
}

#[cfg(feature = "tests")]
pub fn permissions_are_enforced() -> bool {
    false
}

pub fn set_mode(_: &Path, _: u32) -> io::Result<()> {
    Err(unsupported())
}

#[cfg(feature = "tests")]
pub fn fifo(_: &Path) -> io::Result<()> {
    Err(unsupported())
}

#[cfg(feature = "tests")]
pub fn set_attribute(_: &Path, _: &str) -> io::Result<()> {
    Err(unsupported())
}

#[cfg(feature = "tests")]
pub fn attribute_value(_: &Path) -> io::Result<String> {
    Err(unsupported())
}

#[cfg(feature = "tests")]
pub fn socket(_: &Path) -> io::Result<()> {
    Err(unsupported())
}

pub fn is_read_only(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.permissions().readonly())
}

pub fn create_private_dir(_: &Path) -> io::Result<()> {
    Err(unsupported())
}

pub fn ensure_private_dir(_: &Path) -> io::Result<()> {
    Err(unsupported())
}

pub fn has_other_names(_: &Metadata) -> bool {
    false
}

pub fn copy_attributes(_: &Path, metadata: &Metadata, file: &File) -> io::Result<()> {
    file.set_permissions(metadata.permissions())
}

pub fn open_in_place(path: &Path, _: &Metadata, _: bool) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(path)
}

pub fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

pub fn non_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

pub fn symlink(_: impl AsRef<Path>, _: impl AsRef<Path>) -> io::Result<()> {
    Err(unsupported())
}

/// Байты пути в кодировке стандартной библиотеки.
pub fn bytes(path: &OsStr) -> &[u8] {
    path.as_encoded_bytes()
}

/// Путь из байтов UTF-8; `None` - из этих байтов путь не сложить.
pub fn os_str(bytes: &[u8]) -> Option<&OsStr> {
    std::str::from_utf8(bytes).ok().map(OsStr::new)
}

pub fn os_string(bytes: Vec<u8>) -> OsString {
    String::from_utf8_lossy(&bytes).into_owned().into()
}
