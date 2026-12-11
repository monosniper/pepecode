//! Сообщения Files.

use std::path::PathBuf;

#[derive(Debug)]
pub(crate) enum FilesMsg {
    List { path: PathBuf },
    Ask { asker: Option<crate::app::ask::Asker<Popup>> },
}
