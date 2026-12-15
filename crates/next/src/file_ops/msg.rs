use std::path::PathBuf;

#[derive(Debug)]
pub enum FileOpsEvent {
    /// Файл или папка переехали.
    Moved { old: PathBuf, new: PathBuf },
}
