//! Запись файлов на диск: временный файл рядом с исходным,
//! отметка файла на диске, отказ записать поверх файла только для чтения; запись значений в файл
//! настроек.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

use pepe_core::Snapshot;

use crate::config::settings;
use crate::text::{Phrase, UiText, t};

/// Время правки и размер файла на диске: по ним видно, что файл изменился вне редактора.
pub type FileStamp = (Option<SystemTime>, u64);

/// Отметка файла `path` на диске; `None` - файла нет или он не читается.
pub fn stamp(path: &Path) -> Option<FileStamp> {
    let file = fs::metadata(path).ok()?;

    Some((file.modified().ok(), file.len()))
}

/// Пишет значения `values` в файл настроек `path` (`None` удаляет строки ключа); возвращает
/// новый текст файла.
pub fn write_settings(path: &Path, values: &[(String, Option<String>)]) -> Result<String, String> {
    let read = crate::infra::util::read_regular(path, crate::infra::util::MAX_STATE_FILE_SIZE);
    let text = match read.and_then(|bytes| String::from_utf8(bytes).map_err(io::Error::other)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(settings::TEMPLATE.to_owned()),
        read => read,
    };
    let written = text.and_then(|text| {
        let text = values.iter().fold(text, |text, (key, value)| match value {
            Some(value) => settings::set(&text, key, value),
            None => settings::unset(&text, key),
        });
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        replace(path, |writer| writer.write_all(text.as_bytes()))?;

        Ok(text)
    });

    written.map_err(|error| Phrase::SettingsNotWritten(&error).to_string())
}

/// Номер записи в имени временного файла.
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// Конец имени временного файла записи.
const TEMPORARY: &str = ".pepe-save";

/// Имя `name` - временный файл записи: он живёт до переименования поверх файла.
pub fn is_temporary(name: &OsStr) -> bool {
    name.as_encoded_bytes().ends_with(TEMPORARY.as_bytes())
}

/// Почему файл не записан.
#[derive(Debug)]
pub enum WriteError {
    /// Файл только для чтения.
    ReadOnly,
    Io(io::Error),
}

impl From<io::Error> for WriteError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<WriteError> for io::Error {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::ReadOnly => {
                io::Error::new(io::ErrorKind::PermissionDenied, t(UiText::FileIsReadOnly))
            }
            WriteError::Io(error) => error,
        }
    }
}

/// Пишет снимок во временный файл рядом с исходным и переименовывает его поверх исходного:
/// при сбое посреди записи исходный файл остаётся целым. Файл только для чтения заменяется лишь
/// с `overwrite_read_only`, права у него остаются прежние. Итог - отметка записанного.
pub fn write(snapshot: &Snapshot, overwrite_read_only: bool) -> Result<FileStamp, WriteError> {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);

    replace_numbered(snapshot.path(), serial, overwrite_read_only, |writer| {
        snapshot.write_to(writer)
    })
}

/// Заменяет файл `path` текстом, который пишет `fill`, так же, как `write`: через временный
/// файл рядом и переименование. Файл только для чтения не заменяется.
pub fn replace(path: &Path, fill: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    // Своё имя у каждой записи: одновременные записи одного файла не делят временный файл.
    replace_numbered(path, SERIAL.fetch_add(1, Ordering::Relaxed), false, fill)?;

    Ok(())
}

/// Сколько ссылок подряд проходится до файла, как в Linux.
const MAX_LINKS: usize = 40;

/// Файл, в который пишут по имени `path`: через символические ссылки пишется сам файл, а не
/// подменяется ссылка; у цепочки, которая кончается ничем, создаётся её последняя цель.
fn link_target(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_owned();
    for _ in 0..MAX_LINKS {
        if let Ok(real) = fs::canonicalize(&path) {
            return Ok(real);
        }
        match fs::read_link(&path) {
            Ok(target) => path = path.parent().unwrap_or(Path::new("")).join(target),
            Err(_) => return Ok(path),
        }
    }

    fs::canonicalize(&path)
}

/// `replace` с номером записи `serial` в имени временного файла.
fn replace_numbered(
    path: &Path,
    serial: u64,
    overwrite_read_only: bool,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<FileStamp, WriteError> {
    let path = link_target(path)?;
    if !overwrite_read_only && crate::platform::is_read_only(&path) {
        return Err(WriteError::ReadOnly);
    }
    let mut name = OsString::from(".");
    name.push(
        path.file_name()
            .ok_or(io::Error::from(io::ErrorKind::InvalidInput))?,
    );
    name.push(format!(".{}.{serial}{TEMPORARY}", std::process::id()));
    let temporary = path.with_file_name(name);
    // Чужой файл с таким именем не затирается; до установки прав исходного текст доступен
    // только владельцу.
    let file = crate::infra::util::create_private(&temporary).map_err(|error| {
        io::Error::new(error.kind(), format!("{}: {error}", temporary.display()))
    })?;
    let written: io::Result<FileStamp> = (|| {
        if let Ok(metadata) = fs::metadata(&path) {
            file.set_permissions(metadata.permissions())?;
        }
        let mut writer = BufWriter::new(&file);
        fill(&mut writer)?;
        writer.flush()?;
        file.sync_all()?;
        let written = file.metadata()?;
        fs::rename(&temporary, &path)?;
        // Имя файла попадает на диск вместе с каталогом. Не всякая файловая система это умеет:
        // файл уже заменён, и отказ его не отменяет.
        if let Some(directory) = path.parent()
            && let Err(error) = File::open(directory).and_then(|directory| directory.sync_all())
        {
            crate::log!(
                "каталог {} не сброшен на диск: {error}",
                directory.display()
            );
        }

        Ok((written.modified().ok(), written.len()))
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }

    Ok(written?)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use pepe_core::{Buffer, Command, Editor};

    use super::*;

    /// Снимок файла `path` с добавленным в начало восклицательным знаком.
    fn edited(path: &Path) -> Snapshot {
        let mut editor = Editor::new(Buffer::open(path).unwrap());
        editor.apply(Command::Type("!".into()));

        editor.take_snapshot()
    }

    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();

        names
    }

    #[test]
    fn settings_are_written_over_the_template() {
        let dir = crate::infra::util::TempDir::new("tune");
        let path = dir.join("settings.conf");
        let values = [
            ("theme".to_owned(), Some("forest".to_owned())),
            ("key.edit.duplicate".to_owned(), Some("Alt+D".to_owned())),
        ];
        let written = write_settings(&path, &values).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
        let (read, problems) = settings::parse(&written);
        assert_eq!((read.theme_name.as_str(), problems), ("forest", Vec::new()));
        assert!(
            read.keymap
                .is_changed(pepe_ui::keys::KeyAction::EditDuplicate)
        );
        let reset = [("key.edit.duplicate".to_owned(), None)];
        let written = write_settings(&path, &reset).unwrap();
        assert!(!written.contains("key.edit.duplicate ="));
        assert_eq!(settings::parse(&written).0.theme_name, "forest");
    }

    #[test]
    fn symlink_is_written_through_and_a_removed_file_is_recreated() {
        let directory = crate::infra::util::TempDir::new("save-link");
        let (target, link) = (directory.join("цель.txt"), directory.join("ссылка.txt"));
        fs::write(&target, "текст").unwrap();
        crate::platform::symlink(&target, &link).unwrap();
        write(&edited(&link), false).unwrap();
        let through = fs::read_to_string(&target).unwrap();
        let linked = fs::symlink_metadata(&link).unwrap().is_symlink();
        let snapshot = edited(&target);
        fs::remove_file(&link).unwrap();
        fs::remove_file(&target).unwrap();
        write(&snapshot, false).unwrap();
        let recreated = fs::read_to_string(&target).unwrap();

        assert_eq!((through.as_str(), linked), ("!текст", true));
        assert_eq!(recreated, "!!текст");
    }

    #[test]
    fn dangling_symlink_gets_its_target_written() {
        let directory = crate::infra::util::TempDir::new("save-dangling");
        let link = directory.join("ссылка.txt");
        crate::platform::symlink("цель.txt", &link).unwrap();
        replace(&link, |output| output.write_all("текст".as_bytes())).unwrap();
        let target = fs::read_to_string(directory.join("цель.txt")).unwrap();
        let linked = fs::symlink_metadata(&link).unwrap().is_symlink();

        assert_eq!((target.as_str(), linked), ("текст", true));
    }

    #[test]
    fn chain_of_dangling_symlinks_gets_its_last_target_written() {
        let directory = crate::infra::util::TempDir::new("save-chain");
        let link = |name: &str| directory.join(name);
        crate::platform::symlink("б", link("а")).unwrap();
        crate::platform::symlink("папка/../в", link("б")).unwrap();
        fs::create_dir(link("папка")).unwrap();
        replace(&link("а"), |output| output.write_all("текст".as_bytes())).unwrap();
        let linked = |name| fs::symlink_metadata(link(name)).unwrap().is_symlink();
        assert_eq!((linked("а"), linked("б"), linked("в")), (true, true, false));
        assert_eq!(fs::read_to_string(link("в")).unwrap(), "текст");
        // Ссылки по кругу не ведут ни к какому файлу и остаются ссылками.
        crate::platform::symlink("к", link("г")).unwrap();
        crate::platform::symlink("г", link("к")).unwrap();
        assert!(replace(&link("г"), |output| output.write_all(b"x")).is_err());
        assert_eq!((linked("г"), linked("к")), (true, true));
    }

    #[test]
    fn foreign_temporary_file_is_not_overwritten() {
        let directory = crate::infra::util::TempDir::new("save-foreign");
        let path = directory.join("файл.txt");
        let temporary = directory.join(format!(".файл.txt.{}.7.pepe-save", std::process::id()));
        fs::write(&path, "текст").unwrap();
        fs::write(&temporary, "чужое").unwrap();
        let refused = replace_numbered(&path, 7, false, |writer| writer.write_all(b"new"));
        let kept = (
            fs::read_to_string(&path).unwrap(),
            fs::read_to_string(&temporary).unwrap(),
        );

        assert_eq!(
            refused.map_err(|error| io::Error::from(error).kind()),
            Err(io::ErrorKind::AlreadyExists)
        );
        assert!(is_temporary(temporary.file_name().unwrap()));
        assert_eq!(kept, ("текст".to_owned(), "чужое".to_owned()));
    }

    #[test]
    fn writes_of_one_file_do_not_share_a_temporary_file() {
        let directory = crate::infra::util::TempDir::new("save-shared");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let writers: Vec<_> = (0..4)
            .map(|_| {
                let path = path.clone();
                crate::infra::panics::spawn("тест записи", move || {
                    (0..20).all(|_| replace(&path, |writer| writer.write_all(b"new")).is_ok())
                })
            })
            .collect();
        let written = writers.into_iter().all(|writer| writer.join().unwrap());
        let kept = fs::read_to_string(&path).unwrap();
        let left = fs::read_dir(&directory).unwrap().count();

        assert!(written);
        assert!(!is_temporary(path.file_name().unwrap()));
        assert_eq!(kept, "new");
        assert_eq!(left, 1);
    }

    #[test]
    fn read_only_file_is_replaced_only_when_asked_and_keeps_its_mode() {
        let directory = crate::infra::util::TempDir::new("save-read-only");
        let path = directory.join("файл.txt");
        let link = directory.join("ссылка.txt");
        fs::write(&path, "текст").unwrap();
        crate::platform::symlink(&path, &link).unwrap();
        let snapshot = edited(&link);
        crate::platform::set_mode(&path, 0o400).unwrap();
        assert!(matches!(write(&snapshot, false), Err(WriteError::ReadOnly)));
        let refused = replace(&link, |writer| writer.write_all(b"new")).unwrap_err();
        assert_eq!(refused.to_string(), t(UiText::FileIsReadOnly));
        assert_eq!(fs::read_to_string(&path).unwrap(), "текст");
        write(&snapshot, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "!текст");
        assert_eq!(crate::platform::mode(&path).unwrap() & 0o777, 0o400);
        assert_eq!(names(&directory), ["ссылка.txt", "файл.txt"]);
    }

    #[test]
    fn read_only_directory_fails_without_leftovers() {
        let directory = crate::infra::util::TempDir::new("save-locked");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let snapshot = edited(&path);
        crate::platform::set_mode(&directory, 0o555).unwrap();
        // Суперпользователь пишет и в закрытый каталог: тогда проверять нечего.
        if File::create(directory.join("проба")).is_ok() {
            return;
        }
        let failed = write(&snapshot, false).is_err();
        crate::platform::set_mode(&directory, 0o755).unwrap();
        let kept = (fs::read_to_string(&path).unwrap(), names(&directory));

        assert!(failed);
        assert_eq!(kept, ("текст".to_owned(), vec!["файл.txt".to_owned()]));
    }
}
