//! Сообщения Files.

use std::path::PathBuf;

#[derive(Debug)]
pub(crate) enum FilesMsg {
    List { path: PathBuf },
}
