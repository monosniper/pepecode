//! Файлы: отметка, чтение и запись, аварийные копии и каталог состояния.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use pepe_core::{Buffer, FileEncoding, Snapshot};
use pepe_lib::{
    files::disk::save,
    infra::util::{MAX_STATE_FILE_SIZE, read_regular},
    session::{
        projects::session_name,
        rescue_files::{self, RescuedFile},
    },
    viewers::kind::ContentKind,
};

use super::FileStamp;

/// Значит ли ошибка, что файла нет: нет его самого или каталога на пути к нему.
fn is_not_found(error: &io::Error) -> bool {
    use io::ErrorKind::{NotADirectory, NotFound};

    matches!(error.kind(), NotFound | NotADirectory)
}

pub(super) fn stamp(path: &Path) -> io::Result<Option<FileStamp>> {
    match fs::metadata(path) {
        Ok(file) => Ok(Some((file.modified().ok(), file.len()))),
        Err(error) if is_not_found(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn read(path: &Path, encoding: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)> {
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

pub(crate) fn rescue(state: Option<&Path>, root: &Path, text: &Snapshot) {
    let result = match state {
        Some(state) => rescue_files::write(&recovery_dir(state, root), text.path(), &text.text()),
        None => Err(io::ErrorKind::NotFound.into()),
    };
    match result {
        Ok(()) => log!("спасён {}", text.path().display()),
        Err(error) => log!("не спасён {}: {error}", text.path().display()),
    }
}

pub(crate) fn rescued(state: Option<&Path>, root: &Path) -> Vec<RescuedFile> {
    state.map_or_else(Vec::new, |state| {
        rescue_files::read(&recovery_dir(state, root))
    })
}

/// Удаляет аварийные копии `files` проекта `root`, если они не изменились.
pub(crate) fn forget_rescued(state: Option<&Path>, root: &Path, files: &[RescuedFile]) {
    if let Some(state) = state {
        rescue_files::forget_same(&recovery_dir(state, root), files);
    }
}

pub(crate) fn read_state(state: Option<&Path>, name: &Path) -> Option<Vec<u8>> {
    read_regular(&state?.join(name), MAX_STATE_FILE_SIZE).ok()
}

/// Заменяет файлы каталога состояния и создаёт каталоги на пути к ним; об ошибке сообщает журналу.
pub(crate) fn write_state(state: Option<&Path>, files: &[(PathBuf, Vec<u8>)]) {
    let Some(state) = state else {
        return;
    };
    for (name, text) in files {
        let file = state.join(name);
        let result = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| save::replace(&file, |writer| writer.write_all(text)));
        if let Err(error) = result {
            log!("не записан {}: {error}", file.display());
        }
    }
}

/// Каким закрыли окно: развёрнутым или с размером.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SavedWindow {
    Maximized,
    Size(u32, u32),
}

pub(crate) fn saved_window(state: Option<&Path>) -> Option<SavedWindow> {
    let saved = read_state(state, Path::new(WINDOW))?;
    let saved = String::from_utf8_lossy(&saved);
    if saved.trim() == "maximized" {
        return Some(SavedWindow::Maximized);
    }
    let (width, height) = saved.trim().split_once(' ')?;

    Some(SavedWindow::Size(width.parse().ok()?, height.parse().ok()?))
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
        assert_eq!(stamp(&dir.join("a")).unwrap().unwrap().1, 10);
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
        let missing = read(&dir.join("a"), None).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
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
        let written = save::write(&editor.take_snapshot(), false).unwrap();
        assert_eq!(stamp(&path).unwrap(), Some(written));
    }
}
