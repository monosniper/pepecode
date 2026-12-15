use std::path::PathBuf;

#[derive(Debug)]
pub enum PanesMsg {
    /// Вкладка открытого текста: в панели клавиш или соседней (`aside`); уже стоящая остаётся
    /// на месте, а с `aside` из панели клавиш переезжает.
    Put {
        path: PathBuf,
        aside: bool,
        show: bool,
    },
    /// Закрыть показанную вкладку.
    CloseShown,
    /// Записать показанное в активной панели.
    SaveShown,
    /// Клавиши - левой или правой панели.
    Side { right: bool },
    /// Следующая вкладка активной панели.
    Next,
}
