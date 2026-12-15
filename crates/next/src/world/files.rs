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
