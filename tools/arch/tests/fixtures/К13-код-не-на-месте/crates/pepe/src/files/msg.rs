//! Сообщения Files.

use std::path::PathBuf;

#[derive(Debug)]
pub(crate) enum FilesMsg {
    List { path: PathBuf },
    Find(super::places::TypeKey),
}
