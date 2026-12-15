//! Запись файлов на диск: временный файл рядом с исходным,
//! отметка файла на диске, отказ затереть чужую правку и записать знак, которого нет в кодировке
//! файла; запись значений в файл настроек.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

use pepe_core::Snapshot;

use crate::config::settings;
use crate::text::Phrase;

/// Время правки и размер файла на диске: по ним видно, что файл изменился вне редактора.
pub type Stamp = (Option<SystemTime>, u64);

/// Отметка файла `path` на диске; `None` - файла нет или он не читается.
pub fn stamp(path: &Path) -> Option<Stamp> {
    let file = fs::metadata(path).ok()?;

    Some((file.modified().ok(), file.len()))
}

/// Почему файл не записан.
#[derive(Debug, PartialEq)]
pub enum SaveError {
    /// Файл на диске изменён вне редактора: запись затёрла бы чужое.
    Changed,
    /// Знака нет в кодировке файла: запись потеряла бы его.
    Unencodable(char),
    Failed(String),
}

/// Файл к записи: текст, состояние текста в редакторе и отметка, с которой редактор знает файл.
pub struct Job {
    pub snapshot: Snapshot,
    pub state: u64,
    pub known: Option<Stamp>,
}

/// Пишет значения `values` в файл настроек `path` (`None` удаляет строки ключа); возвращает
/// новый текст файла.
pub fn write_settings(path: &Path, values: &[(String, Option<String>)]) -> Result<String, String> {
    let read = crate::infra::util::read_regular(path, crate::infra::util::STATE);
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

/// Пишет файл задания и возвращает записанное состояние текста. Файл на диске не тот, что
/// редактор читал или писал, или в кодировке файла нет знака текста - отказ: запись затёрла
/// бы чужие изменения или потеряла бы знак; что делать, спрашивает вызывающий.
pub fn save(job: &Job) -> Result<u64, SaveError> {
    let path = job.snapshot.path();
    let now = stamp(path);
    if now.is_some() && job.known.is_some() && now != job.known {
        return Err(SaveError::Changed);
    }
    if let Some(sign) = job.snapshot.unencodable() {
        return Err(SaveError::Unencodable(sign));
    }

    write(&job.snapshot).map(|_| job.state).map_err(|error| {
        SaveError::Failed(
            Phrase::NotSaved {
                path: &path.display(),
                error: &error,
            }
            .to_string(),
        )
    })
}

/// Номер записи в имени временного файла.
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// Конец имени временного файла записи.
const TEMPORARY: &str = ".pepe-save";

/// Имя `name` - временный файл записи: он живёт до переименования поверх файла.
pub fn is_temporary(name: &OsStr) -> bool {
    name.as_encoded_bytes().ends_with(TEMPORARY.as_bytes())
}

/// Пишет снимок во временный файл рядом с исходным и переименовывает его поверх исходного:
/// при сбое посреди записи исходный файл остаётся целым. Итог - отметка записанного.
pub fn write(snapshot: &Snapshot) -> io::Result<Stamp> {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);

    replace_numbered(snapshot.path(), serial, |writer| snapshot.write_to(writer))
}

/// Заменяет файл `path` текстом, который пишет `fill`, так же, как `write`: через временный
/// файл рядом и переименование.
pub fn replace(path: &Path, fill: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    // Своё имя у каждой записи: одновременные записи одного файла не делят временный файл.
    replace_numbered(path, SERIAL.fetch_add(1, Ordering::Relaxed), fill).map(drop)
}

/// `replace` с номером записи `serial` в имени временного файла.
fn replace_numbered(
    path: &Path,
    serial: u64,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<Stamp> {
    // Через символическую ссылку пишется сам файл, а не подменяется ссылка; у висячей ссылки
    // создаётся её цель.
    let path = fs::canonicalize(path).unwrap_or_else(|_| match fs::read_link(path) {
        Ok(target) => path.parent().unwrap_or(Path::new("")).join(target),
        Err(_) => path.to_owned(),
    });
    let mut name = OsString::from(".");
    name.push(path.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    name.push(format!(".{}.{serial}{TEMPORARY}", std::process::id()));
    let temporary = path.with_file_name(name);
    // Чужой файл с таким именем не затирается; до установки прав исходного текст доступен
    // только владельцу.
    let file = crate::platform::owner_only(File::options().write(true).create_new(true))
        .open(&temporary)
        .map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", temporary.display()))
        })?;
    let written = (|| {
        if let Ok(metadata) = fs::metadata(&path) {
            file.set_permissions(metadata.permissions())?;
        }
        let mut writer = BufWriter::new(&file);
        fill(&mut writer)?;
        writer.flush()?;
        file.sync_all()?;
        let written = file.metadata()?;
        fs::rename(&temporary, &path)?;

        Ok((written.modified().ok(), written.len()))
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }

    written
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

        editor.snapshot()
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
        assert!(read.keymap.changed(pepe_ui::keys::Act::EditDuplicate));
        let reset = [("key.edit.duplicate".to_owned(), None)];
        let written = write_settings(&path, &reset).unwrap();
        assert!(!written.contains("key.edit.duplicate ="));
        assert_eq!(settings::parse(&written).0.theme_name, "forest");
    }

    #[test]
    fn file_changed_on_disk_is_not_overwritten() {
        let directory = crate::infra::util::TempDir::new("save-foreign-edit");
        let path = directory.join("файл.txt");
        fs::write(&path, "раз").unwrap();
        let job = |known| Job {
            snapshot: edited(&path),
            state: 7,
            known,
        };
        let known = stamp(&path);
        let unchanged = save(&job(known));
        fs::write(&path, "чужое, длиннее").unwrap();
        let refused = save(&job(known));
        let text = fs::read_to_string(&path).unwrap();

        assert_eq!(unchanged, Ok(7));
        assert_eq!(refused, Err(SaveError::Changed));
        assert_eq!(text, "чужое, длиннее");
    }

    #[test]
    fn file_is_replaced_keeping_its_permissions() {
        let directory = crate::infra::util::TempDir::new("save-replace");
        let path = directory.join("файл.txt");
        fs::write(&path, "раз\r\nдва").unwrap();
        crate::platform::set_mode(&path, 0o640).unwrap();
        write(&edited(&path)).unwrap();
        let written = fs::read_to_string(&path).unwrap();
        let mode = crate::platform::mode(&path).unwrap() & 0o777;
        let names = names(&directory);

        assert_eq!(written, "!раз\r\nдва");
        assert_eq!(mode, 0o640);
        assert_eq!(names, ["файл.txt"]);
    }

    #[test]
    fn symlink_is_written_through_and_a_removed_file_is_recreated() {
        let directory = crate::infra::util::TempDir::new("save-link");
        let (target, link) = (directory.join("цель.txt"), directory.join("ссылка.txt"));
        fs::write(&target, "текст").unwrap();
        crate::platform::symlink(&target, &link).unwrap();
        write(&edited(&link)).unwrap();
        let through = fs::read_to_string(&target).unwrap();
        let linked = fs::symlink_metadata(&link).unwrap().is_symlink();
        let snapshot = edited(&target);
        fs::remove_file(&link).unwrap();
        fs::remove_file(&target).unwrap();
        write(&snapshot).unwrap();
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
    fn foreign_temporary_file_is_not_overwritten() {
        let directory = crate::infra::util::TempDir::new("save-foreign");
        let path = directory.join("файл.txt");
        let temporary = directory.join(format!(".файл.txt.{}.7.pepe-save", std::process::id()));
        fs::write(&path, "текст").unwrap();
        fs::write(&temporary, "чужое").unwrap();
        let refused = replace_numbered(&path, 7, |writer| writer.write_all(b"new"));
        let kept = (
            fs::read_to_string(&path).unwrap(),
            fs::read_to_string(&temporary).unwrap(),
        );

        assert_eq!(
            refused.map_err(|error| error.kind()),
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
                crate::infra::guard::spawn("тест записи", move || {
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
        let failed = write(&snapshot).is_err();
        crate::platform::set_mode(&directory, 0o755).unwrap();
        let kept = (fs::read_to_string(&path).unwrap(), names(&directory));

        assert!(failed);
        assert_eq!(kept, ("текст".to_owned(), vec!["файл.txt".to_owned()]));
    }
}
