use pepe_lib::infra::failure::Failure;
use std::path::PathBuf;

use pepe_core::DiskEntry;

use crate::exec::{ComponentId, work::Answer};

#[derive(Debug)]
pub enum FilesMsg {
    /// Каталог прочитан; `report_errors` - его раскрыл пользователь, и об ошибке нужно сообщить.
    FolderContents {
        dir: PathBuf,
        report_errors: bool,
        answer: Answer<Result<Vec<DiskEntry>, Failure>>,
    },
    /// Поставить фокус в панель файлов, раскрыв её; если он уже там - свернуть её.
    TogglePanelFocus,
    /// Показать открытый список компонента поверх открытых позже.
    RaiseList(ComponentId),
    /// Показать в дереве каталог или файл проекта.
    Reveal(PathBuf),
    /// Раскрыть каталоги прошлого сеанса, как только они появятся в дереве.
    RestoreExpanded(Vec<PathBuf>),
    /// Файлы на диске изменены: перечитать каталоги с путями `changed_paths`, а `paths_to_select`
    /// выбрать, как только они появятся в дереве.
    Done {
        changed_paths: Vec<PathBuf>,
        paths_to_select: Vec<PathBuf>,
    },
}
