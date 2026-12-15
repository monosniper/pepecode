use std::path::PathBuf;

#[derive(Debug)]
pub enum PanesMsg {
    /// Вкладка только что открытого текста - в левой или правой (`aside`) панели.
    Put {
        path: PathBuf,
        aside: bool,
        show: bool,
    },
    /// Показать вкладку, где бы она ни стояла.
    Show(PathBuf),
    /// Закрыть показанную вкладку.
    CloseShown,
    /// Клавиши - левой или правой панели.
    Side { right: bool },
    /// Следующая вкладка активной панели.
    Next,
}
