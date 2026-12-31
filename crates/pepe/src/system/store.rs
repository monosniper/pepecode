//! Файлы: отметка, чтение и запись, аварийные копии и каталог состояния.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use pepe_core::{Buffer, EditHistory, FileEncoding, Snapshot, visible_path};
use pepe_lib::{
    files::disk::save,
    infra::{
        failure::Failure,
        util::{MAX_STATE_FILE_SIZE, read_regular},
    },
    session::{
        projects::session_name,
        rescue_files::{self, RescuedFiles, WindowCopies},
    },
    viewers::{kind::ContentKind, markdown_page::PAGES_DIR},
};
use pepe_ui::text::{Phrase, UiText, shown};

pub(crate) use pepe_lib::files::disk::save::stamp;

use super::FileStamp;

pub(crate) fn read(path: &Path, encoding: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)> {
    let stamp = stamp(path)?.ok_or(io::ErrorKind::NotFound)?;

    Ok((ContentKind::read(path, encoding)?, stamp))
}

/// Имя каталога восстановления окна без проекта: у сеансов проектов имя начинается с `%`.
const NO_PROJECT_DIR: &str = "no-project";

/// Каталог восстановления проекта `root`; пустой корень - окно без проекта.
fn recovery_dir(state: &Path, root: &Path) -> PathBuf {
    let name = match root.as_os_str().is_empty() {
        true => NO_PROJECT_DIR.into(),
        false => session_name(root),
    };

    state.join("recovery").join(name)
}

/// Пишет аварийную копию текста; `true` - записана.
pub(crate) fn rescue(
    state: Option<&Path>,
    copies: &Mutex<WindowCopies>,
    root: &Path,
    (text, history): (&Snapshot, Option<&EditHistory>),
) -> bool {
    let result = match state {
        Some(state) => lock(copies).write(&recovery_dir(state, root), text, history),
        None => Err(io::ErrorKind::NotFound.into()),
    };
    match &result {
        Ok(()) => log!("спасён {}", text.path().display()),
        Err(error) => log!("не спасён {}: {error}", text.path().display()),
    }

    result.is_ok()
}

pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Каталог резервных копий файлов, которые пишутся на месте.
pub(crate) fn backups_dir(state: Option<&Path>) -> Option<PathBuf> {
    state.map(|state| state.join("backups"))
}

/// Оставшиеся после сбоя аварийные копии проекта `root` и все резервные: их файлы могут лежать и вне
/// проектов.
pub(crate) fn rescued_files(state: Option<&Path>, root: &Path) -> RescuedFiles {
    let Some(state) = state else {
        return RescuedFiles::default();
    };
    let backups_dir = backups_dir(Some(state)).unwrap_or_default();
    let backups = rescue_files::read(&backups_dir, rescue_files::decode_file);
    let mut rescued_files =
        rescue_files::read(&recovery_dir(state, root), rescue_files::decode_utf8);
    rescued_files.files.splice(0..0, backups.files);
    rescued_files
        .files
        .sort_by(|left, right| left.path.cmp(&right.path));
    rescued_files.unreadable.extend(backups.unreadable);

    rescued_files
}

/// Файл каталога состояния; `None` - нет каталога или файла. Об ошибке чтения сообщает и журналу.
pub(crate) fn read_state(state: Option<&Path>, name: &Path) -> Result<Option<Vec<u8>>, Failure> {
    let Some(state) = state else {
        return Ok(None);
    };
    let file = state.join(name);
    match read_regular(&file, MAX_STATE_FILE_SIZE) {
        Ok(content) => Ok(Some(content)),
        Err(error) if save::is_not_found(&error) => Ok(None),
        Err(error) => {
            log!("не прочитан {}: {error}", file.display());

            Err(Phrase::NotRead(shown(visible_path(&file))).into())
        }
    }
}

/// Заменяет файл каталога состояния на то, что `change` делает из прежнего содержимого. Прочесть и
/// записать его другому окну мешает замок на соседнем файле. Файл, который не прочитан, остаётся
/// прежним. Возвращает, записан ли он.
pub(crate) fn update_state(
    state: Option<&Path>,
    name: &Path,
    change: &dyn Fn(&[u8]) -> Vec<u8>,
) -> bool {
    let Some(directory) = state else {
        return true;
    };
    let lock_path = directory.join(name).with_extension("lock");
    let lock_file = fs::create_dir_all(directory).and_then(|()| {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)?;
        file.lock()?;

        Ok(file)
    });
    if let Err(error) = &lock_file {
        log!("не заперт {}: {error}", lock_path.display());
    }
    let is_written = read_state(state, name).is_ok_and(|content| {
        let new_content = change(&content.unwrap_or_default());

        write_state(state, &[(name.to_owned(), new_content)])
    });
    if let Ok(file) = lock_file {
        // Замок снимается сразу: файл мог унаследовать запускаемый процесс.
        let _ = file.unlock();
    }

    is_written
}

/// Заменяет файлы каталога состояния и создаёт каталоги на пути к ним; об ошибке сообщает журналу.
/// Возвращает, записаны ли все.
pub(crate) fn write_state(state: Option<&Path>, files: &[(PathBuf, Vec<u8>)]) -> bool {
    let Some(state) = state else {
        return true;
    };
    let mut are_written = true;
    for (name, text) in files {
        let file = state.join(name);
        let result = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| {
                save::replace(&file, backups_dir(Some(state)).as_deref(), |writer| {
                    writer.write_all(text)
                })
            });
        if let Err(error) = result {
            log!("не записан {}: {error}", file.display());
            are_written = false;
        }
    }

    are_written
}

/// Каким закрыли окно: развёрнутым или с размером.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SavedWindow {
    Maximized,
    Size(u32, u32),
}

pub(crate) fn saved_window(state: Option<&Path>) -> Option<SavedWindow> {
    let window_bytes = read_state(state, Path::new(WINDOW)).ok()??;
    let window_text = String::from_utf8_lossy(&window_bytes);
    if window_text.trim() == "maximized" {
        return Some(SavedWindow::Maximized);
    }
    let (width, height) = window_text.trim().split_once(' ')?;

    Some(SavedWindow::Size(width.parse().ok()?, height.parse().ok()?))
}

/// Пишет Markdown `text` файлом страницы `name` каталога состояния и возвращает его путь.
pub(crate) fn write_markdown_page(
    state: Option<&Path>,
    name: &str,
    text: &str,
) -> Result<PathBuf, Failure> {
    let directory = state.ok_or(UiText::NoHome)?.join(PAGES_DIR);
    let path = directory.join(name);
    let backups = backups_dir(state);
    fs::create_dir_all(&directory)
        .and_then(|()| {
            save::replace(&path, backups.as_deref(), |writer| {
                writer.write_all(text.as_bytes())
            })
        })
        .map_err(|error| Failure::from(error).of(Phrase::OfFile(shown(visible_path(&path)))))?;

    Ok(path)
}

/// Имя файла, в котором хранится размер окна.
pub(crate) const WINDOW: &str = "window";

#[cfg(test)]
mod tests {
    use pepe_core::{Command, Editor};
    use pepe_lib::{infra::util::TempDir, platform::set_mode};

    use super::*;

    #[test]
    fn absent_file_is_not_the_same_as_an_unknown_one() {
        if !pepe_lib::platform::permissions_are_enforced() {
            return;
        }
        let dir = TempDir::new("stamps");
        fs::write(dir.join("a"), "текст").unwrap();
        assert_eq!(stamp(&dir.join("a")).unwrap().unwrap().len, 10);
        assert_eq!(stamp(&dir.join("b")).unwrap(), None);
        assert_eq!(stamp(&dir.join("a/b")).unwrap(), None, "на пути файл");
        let closed = dir.join("closed");
        fs::create_dir(&closed).unwrap();
        fs::write(closed.join("a"), "").unwrap();
        set_mode(&closed, 0).unwrap();
        let stamps = (stamp(&closed.join("a")), stamp(&closed.join("b")));
        set_mode(&closed, 0o700).unwrap();
        for stamp in [stamps.0, stamps.1] {
            let error = stamp.unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        }
    }

    #[test]
    fn only_a_regular_file_is_read() {
        let dir = TempDir::new("reads");
        let missing_error = read(&dir.join("a"), None).unwrap_err();
        assert_eq!(missing_error.kind(), io::ErrorKind::NotFound);
        assert!(read(&dir, None).is_err());
        assert!(read(Path::new("/dev/null"), None).is_err());
    }

    #[test]
    fn stamp_of_the_write_is_the_stamp_of_the_file() {
        let dir = TempDir::new("written");
        let path = dir.join("a");
        fs::write(&path, "раз").unwrap();
        let mut editor = Editor::new(read(&path, None).unwrap().0);
        editor.apply(Command::Type("!".into()));
        let written = save::write(&editor.take_snapshot(), false, None, None).unwrap();
        assert_eq!(stamp(&path).unwrap(), Some(written));
    }

    /// Два окна сразу дописывают список: ни одна правка не теряется.
    #[test]
    fn simultaneous_updates_of_a_state_file_are_all_kept() {
        let state = TempDir::new("state-lock");
        let name = Path::new("recent");
        std::thread::scope(|scope| {
            for window in 0..4 {
                let state = &state;
                scope.spawn(move || {
                    for number in 0..10 {
                        update_state(Some(state), name, &|content| {
                            [content, format!("{window}-{number}\n").as_bytes()].concat()
                        });
                    }
                });
            }
        });
        let content = read_state(Some(&state), name).unwrap().unwrap();
        let mut lines: Vec<_> = content.split(|&byte| byte == b'\n').collect();
        lines.sort();
        lines.dedup();
        assert_eq!(lines.len(), 4 * 10 + 1);
    }

    /// Нет файла - пустое содержимое, а нечитаемый файл - ошибка, и правка его не трогает.
    #[test]
    fn unreadable_state_file_is_an_error_and_stays() {
        let state = TempDir::new("state-broken");
        assert_eq!(read_state(Some(&state), Path::new("нет")), Ok(None));
        assert_eq!(read_state(None, Path::new("нет")), Ok(None));
        let directory = state.join("recent");
        fs::create_dir(&directory).unwrap();
        let error = read_state(Some(&state), Path::new("recent")).unwrap_err();
        assert!(error.to_string().contains("recent"), "{error}");
        update_state(Some(&state), Path::new("recent"), &|_| b"/p\n".to_vec());
        assert!(directory.is_dir());
    }
}
