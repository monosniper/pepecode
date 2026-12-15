use std::path::PathBuf;

#[derive(Debug)]
pub enum PanesMsg {
    /// Показать файл; вкладки нет - открыть в левой или правой панели.
    Open {
        path: PathBuf,
        right: bool,
    },
    Close(PathBuf),
    /// Клавиши - левой или правой панели.
    Side {
        right: bool,
    },
    /// Следующая вкладка активной панели.
    Next,
}
