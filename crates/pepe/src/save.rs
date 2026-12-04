use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, BufWriter, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    thread::{self, JoinHandle},
    time::SystemTime,
};

use pepe_core::Snapshot;
use winit::event_loop::EventLoopProxy;

use crate::app::Event;

/// Время правки и размер файла на диске: по ним видно, что файл изменился вне редактора.
pub type Stamp = (Option<SystemTime>, u64);

/// Отметка файла `path` на диске; `None` - файла нет или он не читается.
pub fn stamp(path: &Path) -> Option<Stamp> {
    let file = fs::metadata(path).ok()?;

    Some((file.modified().ok(), file.len()))
}

/// Файл к записи: текст, состояние текста в редакторе и отметка, с которой редактор знает файл.
pub struct Job {
    pub snapshot: Snapshot,
    pub state: u64,
    pub known: Option<Stamp>,
}

/// Пишет файлы `jobs` в фоновом потоке: отметку каждого записанного или отвергнутого файла
/// присылает событием `Stamped`, итог всех - событием `Saved`.
pub fn spawn(jobs: Vec<Job>, proxy: EventLoopProxy<Event>) -> JoinHandle<()> {
    thread::spawn(move || {
        let saved = (jobs.into_iter())
            .map(|job| {
                let path = job.snapshot.path().to_owned();
                let saved = save(&job);
                let _ = proxy.send_event(Event::Stamped(path.clone(), stamp(&path)));

                (path, saved)
            })
            .collect();
        // Ошибка отправки означает, что цикл событий уже завершён.
        let _ = proxy.send_event(Event::Saved(saved));
    })
}

/// Пишет файл задания и возвращает записанное состояние текста. Файл на диске не тот, что
/// редактор читал или писал, - отказ: запись затёрла бы чужие изменения. Отметку вызывающий
/// обновляет, и повторное сохранение пишет.
fn save(job: &Job) -> Result<u64, String> {
    let path = job.snapshot.path();
    let now = stamp(path);
    if now.is_some() && job.known.is_some() && now != job.known {
        return Err(format!(
            "{} изменён на диске вне редактора: Ctrl+S ещё раз запишет поверх",
            path.display()
        ));
    }

    write(&job.snapshot)
        .map(|()| job.state)
        .map_err(|error| format!("не удалось сохранить {}: {error}", path.display()))
}

/// Конец имени временного файла записи.
const TEMPORARY: &str = ".pepe-save";

/// Имя `name` - временный файл записи: он живёт до переименования поверх файла.
pub fn is_temporary(name: &OsStr) -> bool {
    name.as_encoded_bytes().ends_with(TEMPORARY.as_bytes())
}

/// Пишет снимок во временный файл рядом с исходным и переименовывает его поверх исходного:
/// при сбое посреди записи исходный файл остаётся целым. Одновременно вызывать нельзя:
/// имя временного файла у процесса одно.
pub fn write(snapshot: &Snapshot) -> io::Result<()> {
    replace(snapshot.path(), |writer| snapshot.write_to(writer))
}

/// Заменяет файл `path` текстом, который пишет `fill`, так же, как `write`: через временный
/// файл рядом и переименование.
pub fn replace(path: &Path, fill: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    // Через символическую ссылку пишется сам файл, а не подменяется ссылка.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mut name = OsString::from(".");
    name.push(path.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    name.push(format!(".{}{TEMPORARY}", std::process::id()));
    let temporary = path.with_file_name(name);
    // Чужой файл с таким именем не затирается; до установки прав исходного текст доступен
    // только владельцу.
    let file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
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

        fs::rename(&temporary, &path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }

    written
}

/// Хеш FNV-1a: один и тот же при любой версии компилятора, поэтому им дополняются имена
/// файлов и каталогов на диске.
pub fn stable_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use std::{
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
    };

    use pepe_core::{Buffer, Command, Editor};

    use super::*;

    /// Каталог теста; удаляется вызывающим.
    fn directory(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("pepe-save-{}-{name}", std::process::id()));
        fs::create_dir(&directory).unwrap();

        directory
    }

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
    fn file_changed_on_disk_is_not_overwritten() {
        let directory = directory("foreign-edit");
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
        fs::remove_dir_all(&directory).unwrap();

        assert_eq!(unchanged, Ok(7));
        assert!(refused.unwrap_err().contains("изменён на диске"));
        assert_eq!(text, "чужое, длиннее");
    }

    #[test]
    fn stable_hash_is_fnv_1a() {
        assert_eq!(stable_hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(stable_hash(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn file_is_replaced_keeping_its_permissions() {
        let directory = directory("replace");
        let path = directory.join("файл.txt");
        fs::write(&path, "раз\r\nдва").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        write(&edited(&path)).unwrap();
        let written = fs::read_to_string(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let names = names(&directory);
        fs::remove_dir_all(&directory).unwrap();

        assert_eq!(written, "!раз\r\nдва");
        assert_eq!(mode, 0o640);
        assert_eq!(names, ["файл.txt"]);
    }

    #[test]
    fn symlink_is_written_through_and_a_removed_file_is_recreated() {
        let directory = directory("link");
        let (target, link) = (directory.join("цель.txt"), directory.join("ссылка.txt"));
        fs::write(&target, "текст").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        write(&edited(&link)).unwrap();
        let through = fs::read_to_string(&target).unwrap();
        let linked = fs::symlink_metadata(&link).unwrap().is_symlink();
        let snapshot = edited(&target);
        fs::remove_file(&link).unwrap();
        fs::remove_file(&target).unwrap();
        write(&snapshot).unwrap();
        let recreated = fs::read_to_string(&target).unwrap();
        fs::remove_dir_all(&directory).unwrap();

        assert_eq!((through.as_str(), linked), ("!текст", true));
        assert_eq!(recreated, "!!текст");
    }

    #[test]
    fn foreign_temporary_file_is_named_and_left_alone() {
        let directory = directory("foreign");
        let path = directory.join("файл.txt");
        let temporary = directory.join(format!(".файл.txt.{}.pepe-save", std::process::id()));
        fs::write(&path, "текст").unwrap();
        fs::write(&temporary, "чужое").unwrap();
        let error = write(&edited(&path)).unwrap_err().to_string();
        let kept = (
            fs::read_to_string(&path).unwrap(),
            fs::read_to_string(&temporary).unwrap(),
        );
        fs::remove_dir_all(&directory).unwrap();

        assert!(error.contains(".pepe-save"), "{error}");
        assert!(is_temporary(temporary.file_name().unwrap()));
        assert!(!is_temporary(path.file_name().unwrap()));
        assert_eq!(kept, ("текст".to_owned(), "чужое".to_owned()));
    }

    #[test]
    fn read_only_directory_fails_without_leftovers() {
        let directory = directory("locked");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let snapshot = edited(&path);
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o555)).unwrap();
        // Суперпользователь пишет и в закрытый каталог: тогда проверять нечего.
        if File::create(directory.join("проба")).is_ok() {
            return fs::remove_dir_all(&directory).unwrap();
        }
        let failed = write(&snapshot).is_err();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
        let kept = (fs::read_to_string(&path).unwrap(), names(&directory));
        fs::remove_dir_all(&directory).unwrap();

        assert!(failed);
        assert_eq!(kept, ("текст".to_owned(), vec!["файл.txt".to_owned()]));
    }
}
