#[derive(Debug)]
pub enum HistoryMsg {
    /// Шагнуть назад (`back`) или вперёд от текущего места.
    Step { back: bool },
}
