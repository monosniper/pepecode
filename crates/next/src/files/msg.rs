use std::path::PathBuf;

use pepe_core::Entry;

use crate::exec::work::Answer;

#[derive(Debug)]
pub enum FilesMsg {
    /// Каталог прочитан; `loud` - его раскрыл пользователь: отказ - в строку статуса.
    Listed {
        dir: PathBuf,
        loud: bool,
        answer: Answer<Result<Vec<Entry>, String>>,
    },
    /// Клавиши - панели файлов; спрятанная показывается, а та, у которой они были, прячется.
    Panel,
    /// Показать в дереве каталог или файл проекта.
    Show(PathBuf),
    /// Каталоги прошлого сеанса раскрываются, как только появятся в дереве.
    Resume(Vec<PathBuf>),
    /// На диске сделано: каталоги с путями `changed` перечитать, `chosen` выбрать, как только они
    /// появятся в дереве.
    Done {
        changed: Vec<PathBuf>,
        chosen: Vec<PathBuf>,
    },
}
