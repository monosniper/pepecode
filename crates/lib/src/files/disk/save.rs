//! Запись файлов на диск через временный файл рядом с исходным, отметка файла для обнаружения чужих
//! изменений, запись значений в файл настроек.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

use pepe_core::Snapshot;

use crate::config::settings;
use crate::text::{Phrase, UiText, t};

/// Время правки и размер файла на диске. По ним видно, что файл изменила другая программа.
pub type FileStamp = (Option<SystemTime>, u64);

/// Отметка файла `path` на диске; `None` - файла нет или он не читается.
pub fn stamp(path: &Path) -> Option<FileStamp> {
    let metadata = fs::metadata(path).ok()?;

    Some((metadata.modified().ok(), metadata.len()))
}

/// Записывает значения `values` в файл настроек `path` (`None` удаляет строки ключа) и возвращает
/// новый текст файла.
pub fn write_settings(path: &Path, values: &[(String, Option<String>)]) -> Result<String, String> {
    let file_bytes =
        crate::infra::util::read_regular(path, crate::infra::util::MAX_STATE_FILE_SIZE);
    let text = match file_bytes.and_then(|bytes| String::from_utf8(bytes).map_err(io::Error::other))
    {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(settings::TEMPLATE.to_owned()),
        result => result,
    };
    let result = text.and_then(|text| {
        let text = values.iter().fold(text, |text, (key, value)| match value {
            Some(value) => settings::set(&text, key, value),
            None => settings::unset(&text, key),
        });
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        replace(path, |writer| writer.write_all(text.as_bytes()))?;

        Ok(text)
    });

    result.map_err(|error| Phrase::SettingsNotWritten(&error).to_string())
}

/// Номер записи в имени временного файла.
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// Конец имени временного файла записи.
const TEMPORARY: &str = ".pepe-save";

/// Принадлежит ли имя `name` временному файлу записи: такой файл живёт до переименования поверх
/// исходного.
pub fn is_temporary(name: &OsStr) -> bool {
    name.as_encoded_bytes().ends_with(TEMPORARY.as_bytes())
}

/// Почему файл не записан.
#[derive(Debug)]
pub enum WriteError {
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

/// Пишет снимок во временный файл рядом с исходным и переименовывает его поверх исходного: при сбое
/// посреди записи исходный файл остаётся целым. Файл только для чтения заменяется лишь с
/// `overwrite_read_only`; права, владелец и расширенные атрибуты сохраняются. Файл с жёсткими
/// ссылками и файл, чьи атрибуты новому не передать, переписывается на месте. Возвращает отметку
/// записанного файла.
pub fn write(snapshot: &Snapshot, overwrite_read_only: bool) -> Result<FileStamp, WriteError> {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);

    replace_numbered(snapshot.path(), serial, overwrite_read_only, |writer| {
        snapshot.write_to(writer)
    })
}

/// Заменяет файл `path` текстом, который пишет `fill`, - так же, как `write`, через временный файл
/// рядом. Файл только для чтения не заменяется.
pub fn replace(path: &Path, fill: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    // У каждой записи своё имя временного файла, поэтому одновременные записи одного файла друг
    // другу не мешают.
    replace_numbered(path, SERIAL.fetch_add(1, Ordering::Relaxed), false, fill)?;

    Ok(())
}

/// Сколько ссылок подряд можно пройти на пути к файлу; столько же допускает Linux.
const MAX_LINKS: usize = 40;

/// Файл, в который нужно писать по пути `path`. Символические ссылки раскрываются, чтобы запись не
/// подменила саму ссылку. Если цепочка ссылок ведёт к несуществующему файлу, создаётся он.
fn link_target(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_owned();
    for _ in 0..MAX_LINKS {
        if let Ok(real_path) = fs::canonicalize(&path) {
            return Ok(real_path);
        }
        match fs::read_link(&path) {
            Ok(target) => path = path.parent().unwrap_or(Path::new("")).join(target),
            Err(_) => return Ok(path),
        }
    }

    fs::canonicalize(&path)
}

/// То же, что `replace`, но с заданным номером записи `serial` в имени временного файла.
fn replace_numbered(
    path: &Path,
    serial: u64,
    overwrite_read_only: bool,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<FileStamp, WriteError> {
    let target = link_target(path)?;
    if !overwrite_read_only && crate::platform::is_read_only(&target) {
        return Err(WriteError::ReadOnly);
    }
    let mut name = OsString::from(".");
    name.push(
        target
            .file_name()
            .ok_or(io::Error::from(io::ErrorKind::InvalidInput))?,
    );
    name.push(format!(".{}.{serial}{TEMPORARY}", std::process::id()));
    let temporary = target.with_file_name(name);
    // Чужой файл с таким именем не затирается. Пока права исходного файла не установлены, текст
    // доступен только владельцу.
    let file = crate::infra::util::create_private(&temporary).map_err(|error| {
        io::Error::new(error.kind(), format!("{}: {error}", temporary.display()))
    })?;
    let result: io::Result<FileStamp> = (|| {
        let mut writer = BufWriter::new(&file);
        fill(&mut writer)?;
        writer.flush()?;
        if let Ok(metadata) = fs::metadata(&target)
            && (crate::platform::has_other_names(&metadata)
                || crate::platform::copy_attributes(&target, &metadata, &file).is_err())
        {
            let in_place = crate::platform::open_in_place(&target, &metadata, overwrite_read_only);
            if let Ok(target_file) = in_place {
                file.sync_all()?;
                rewrite(&target_file, &fs::read(&temporary)?)?;
                let _ = fs::remove_file(&temporary);
                let new_metadata = target_file.metadata()?;

                return Ok((new_metadata.modified().ok(), new_metadata.len()));
            }
            // Сам файл не открыть, но каталог может разрешать замену.
            file.set_permissions(metadata.permissions())?;
        }
        file.sync_all()?;
        let new_metadata = file.metadata()?;
        fs::rename(&temporary, &target)?;
        // Каталог сбрасывается на диск, чтобы сохранилось новое имя файла. Не всякая файловая
        // система это умеет, но файл уже заменён, поэтому ошибка только пишется в журнал.
        if let Some(directory) = target.parent()
            && let Err(error) = File::open(directory).and_then(|directory| directory.sync_all())
        {
            crate::log!(
                "каталог {} не сброшен на диск: {error}",
                directory.display()
            );
        }

        Ok((new_metadata.modified().ok(), new_metadata.len()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }

    Ok(result?)
}

/// Заменяет содержимое открытого файла `file` на `text`. При ошибке возвращает прежнее содержимое.
fn rewrite(mut file: &File, text: &[u8]) -> io::Result<()> {
    let mut old_text = Vec::new();
    file.read_to_end(&mut old_text)?;
    let mut put = |text: &[u8]| {
        file.seek(SeekFrom::Start(0))?;
        file.write_all(text)?;
        file.set_len(text.len() as u64)?;

        file.sync_all()
    };

    put(text).inspect_err(|_| {
        if let Err(error) = put(&old_text) {
            crate::log!("прежнее содержимое файла не возвращено: {error}");
        }
    })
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
        let new_text = write_settings(&path, &values).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), new_text);
        let (settings, problems) = settings::parse(&new_text);
        assert_eq!(
            (settings.theme_name.as_str(), problems),
            ("forest", Vec::new())
        );
        assert!(
            settings
                .keymap
                .is_changed(pepe_ui::keys::KeyAction::EditDuplicate)
        );
        let reset_values = [("key.edit.duplicate".to_owned(), None)];
        let new_text = write_settings(&path, &reset_values).unwrap();
        assert!(!new_text.contains("key.edit.duplicate ="));
        assert_eq!(settings::parse(&new_text).0.theme_name, "forest");
    }

    #[test]
    fn symlink_is_written_through_and_a_removed_file_is_recreated() {
        let directory = crate::infra::util::TempDir::new("save-link");
        let (target, link) = (directory.join("цель.txt"), directory.join("ссылка.txt"));
        fs::write(&target, "текст").unwrap();
        crate::platform::symlink(&target, &link).unwrap();
        write(&edited(&link), false).unwrap();
        let target_text = fs::read_to_string(&target).unwrap();
        let is_link = fs::symlink_metadata(&link).unwrap().is_symlink();
        let snapshot = edited(&target);
        fs::remove_file(&link).unwrap();
        fs::remove_file(&target).unwrap();
        write(&snapshot, false).unwrap();
        let recreated = fs::read_to_string(&target).unwrap();

        assert_eq!((target_text.as_str(), is_link), ("!текст", true));
        assert_eq!(recreated, "!!текст");
    }

    #[test]
    fn dangling_symlink_gets_its_target_written() {
        let directory = crate::infra::util::TempDir::new("save-dangling");
        let link = directory.join("ссылка.txt");
        crate::platform::symlink("цель.txt", &link).unwrap();
        replace(&link, |output| output.write_all("текст".as_bytes())).unwrap();
        let target_text = fs::read_to_string(directory.join("цель.txt")).unwrap();
        let is_link = fs::symlink_metadata(&link).unwrap().is_symlink();

        assert_eq!((target_text.as_str(), is_link), ("текст", true));
    }

    #[test]
    fn chain_of_dangling_symlinks_gets_its_last_target_written() {
        let directory = crate::infra::util::TempDir::new("save-chain");
        let link = |name: &str| directory.join(name);
        crate::platform::symlink("б", link("а")).unwrap();
        crate::platform::symlink("папка/../в", link("б")).unwrap();
        fs::create_dir(link("папка")).unwrap();
        replace(&link("а"), |output| output.write_all("текст".as_bytes())).unwrap();
        let is_link = |name| fs::symlink_metadata(link(name)).unwrap().is_symlink();
        assert_eq!(
            (is_link("а"), is_link("б"), is_link("в")),
            (true, true, false)
        );
        assert_eq!(fs::read_to_string(link("в")).unwrap(), "текст");
        // Ссылки, замкнутые в круг, не ведут к файлу и остаются ссылками.
        crate::platform::symlink("к", link("г")).unwrap();
        crate::platform::symlink("г", link("к")).unwrap();
        assert!(replace(&link("г"), |output| output.write_all(b"x")).is_err());
        assert_eq!((is_link("г"), is_link("к")), (true, true));
    }

    #[test]
    fn foreign_temporary_file_is_not_overwritten() {
        let directory = crate::infra::util::TempDir::new("save-foreign");
        let path = directory.join("файл.txt");
        let temporary = directory.join(format!(".файл.txt.{}.7.pepe-save", std::process::id()));
        fs::write(&path, "текст").unwrap();
        fs::write(&temporary, "чужое").unwrap();
        let result = replace_numbered(&path, 7, false, |writer| writer.write_all(b"new"));
        let texts = (
            fs::read_to_string(&path).unwrap(),
            fs::read_to_string(&temporary).unwrap(),
        );

        assert_eq!(
            result.map_err(|error| io::Error::from(error).kind()),
            Err(io::ErrorKind::AlreadyExists)
        );
        assert!(is_temporary(temporary.file_name().unwrap()));
        assert_eq!(texts, ("текст".to_owned(), "чужое".to_owned()));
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
        let all_written = writers.into_iter().all(|writer| writer.join().unwrap());
        let text = fs::read_to_string(&path).unwrap();
        let file_count = fs::read_dir(&directory).unwrap().count();

        assert!(all_written);
        assert!(!is_temporary(path.file_name().unwrap()));
        assert_eq!(text, "new");
        assert_eq!(file_count, 1);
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
        let error = replace(&link, |writer| writer.write_all(b"new")).unwrap_err();
        assert_eq!(error.to_string(), t(UiText::FileIsReadOnly));
        assert_eq!(fs::read_to_string(&path).unwrap(), "текст");
        write(&snapshot, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "!текст");
        assert_eq!(crate::platform::mode(&path).unwrap() & 0o777, 0o400);
        assert_eq!(names(&directory), ["ссылка.txt", "файл.txt"]);
    }

    #[test]
    fn hard_links_stay_together() {
        let directory = crate::infra::util::TempDir::new("save-hard-link");
        let (path, twin) = (directory.join("а.txt"), directory.join("б.txt"));
        fs::write(&path, "длинный прежний текст").unwrap();
        fs::hard_link(&path, &twin).unwrap();
        crate::platform::set_mode(&path, 0o400).unwrap();
        let snapshot = edited(&path);
        assert!(matches!(write(&snapshot, false), Err(WriteError::ReadOnly)));
        let new_stamp = write(&snapshot, true).unwrap();
        assert_eq!(fs::read_to_string(&twin).unwrap(), "!длинный прежний текст");
        assert_eq!(stamp(&path), Some(new_stamp));
        assert_eq!(crate::platform::mode(&twin).unwrap() & 0o777, 0o400);
        crate::platform::set_mode(&path, 0o600).unwrap();
        replace(&path, |writer| writer.write_all(b"new")).unwrap();
        assert_eq!(fs::read_to_string(&twin).unwrap(), "new");
        assert_eq!(names(&directory), ["а.txt", "б.txt"]);
    }

    /// Предел размера файла изображает полный диск.
    #[test]
    fn text_that_does_not_fit_in_place_leaves_the_old_one() {
        let name = "files::disk::save::tests::text_that_does_not_fit_in_place_leaves_the_old_one";
        if !crate::infra::util::is_rerun("trap '' XFSZ; ulimit -f 16; exec", name) {
            return;
        }
        let directory = crate::infra::util::TempDir::new("save-in-place-full");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let file = (File::options().read(true).write(true).open(&path)).unwrap();
        assert!(rewrite(&file, &[b'x'; 1 << 20]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "текст");
    }

    #[test]
    fn read_only_directory_fails_without_leftovers() {
        let directory = crate::infra::util::TempDir::new("save-locked");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let snapshot = edited(&path);
        crate::platform::set_mode(&directory, 0o555).unwrap();
        // Суперпользователь может писать и в закрытый каталог, проверять тогда нечего.
        if File::create(directory.join("проба")).is_ok() {
            return;
        }
        let is_failed = write(&snapshot, false).is_err();
        crate::platform::set_mode(&directory, 0o755).unwrap();
        let text_and_names = (fs::read_to_string(&path).unwrap(), names(&directory));

        assert!(is_failed);
        assert_eq!(
            text_and_names,
            ("текст".to_owned(), vec!["файл.txt".to_owned()])
        );
    }
}
