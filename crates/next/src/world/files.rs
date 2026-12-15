//! Файлы: отметка, чтение, запись, спасённое.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use pepe_core::{Buffer, Encoding, Snapshot};
use pepe_lib::{
    infra::util::{WHOLE, regular},
    session::{projects::session_name, rescue_files},
};

use super::DiskStamp;

/// Файла нет: нет его самого или каталога на пути к нему.
fn absent(error: &io::Error) -> bool {
    use io::ErrorKind::{NotADirectory, NotFound};

    matches!(error.kind(), NotFound | NotADirectory)
}

pub(super) fn stamp(path: &Path) -> io::Result<Option<DiskStamp>> {
    match fs::metadata(path) {
        Ok(file) => Ok(Some((file.modified().ok(), file.len()))),
        Err(error) if absent(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn read(path: &Path, wanted: Option<Encoding>) -> io::Result<(Buffer, DiskStamp)> {
    let stamp = stamp(path)?.ok_or(io::ErrorKind::NotFound)?;
    regular(path, WHOLE)?;

    Ok((Buffer::open_in(path, wanted)?, stamp))
}

/// Каталог восстановления проекта `root` в каталоге состояния `state`.
fn recovery(state: &Path, root: &Path) -> PathBuf {
    state.join("recovery").join(session_name(root))
}

pub(super) fn rescue(state: Option<&Path>, root: &Path, text: &Snapshot) {
    let saved = match state {
        Some(state) => rescue_files::write(&recovery(state, root), text.path(), &text.text()),
        None => Err(io::ErrorKind::NotFound.into()),
    };
    match saved {
        Ok(()) => log!("спасён {}", text.path().display()),
        Err(error) => log!("не спасён {}: {error}", text.path().display()),
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::{Command, Editor};
    use pepe_lib::{files::disk::save, infra::util::TempDir, platform::set_mode};

    use super::*;

    #[test]
    fn absent_file_is_not_the_same_as_an_unknown_one() {
        let dir = TempDir::new("stamps");
        fs::write(dir.join("a"), "текст").unwrap();
        assert_eq!(stamp(&dir.join("a")).unwrap().unwrap().1, 10);
        assert_eq!(stamp(&dir.join("b")).unwrap(), None);
        assert_eq!(stamp(&dir.join("a/b")).unwrap(), None, "на пути файл");
        let closed = dir.join("closed");
        fs::create_dir(&closed).unwrap();
        fs::write(closed.join("a"), "").unwrap();
        set_mode(&closed, 0).unwrap();
        let unknown = (stamp(&closed.join("a")), stamp(&closed.join("b")));
        set_mode(&closed, 0o700).unwrap();
        for unknown in [unknown.0, unknown.1] {
            let error = unknown.unwrap_err();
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
        let written = save::write(&editor.snapshot()).unwrap();
        assert_eq!(stamp(&path).unwrap(), Some(written));
    }
}
