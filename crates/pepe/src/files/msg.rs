use std::path::PathBuf;

use pepe_core::DiskEntry;

use crate::exec::work::Answer;

#[derive(Debug)]
pub enum FilesMsg {
    /// Каталог прочитан; `report_errors` - его раскрыл пользователь: отказ - в строку статуса.
    FolderContents {
        dir: PathBuf,
        report_errors: bool,
        answer: Answer<Result<Vec<DiskEntry>, String>>,
    },
    /// Клавиши - панели файлов; спрятанная показывается, а та, у которой они были, прячется.
    TogglePanelFocus,
    /// Показать в дереве каталог или файл проекта.
    Reveal(PathBuf),
    /// Каталоги прошлого сеанса раскрываются, как только появятся в дереве.
    RestoreExpanded(Vec<PathBuf>),
    /// На диске сделано: каталоги с путями `changed` перечитать, `paths_to_select` выбрать, как только они
    /// появятся в дереве.
    Done {
        changed: Vec<PathBuf>,
        paths_to_select: Vec<PathBuf>,
    },
}
