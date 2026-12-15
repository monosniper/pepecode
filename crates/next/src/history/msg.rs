#[derive(Debug)]
pub enum HistoryMsg {
    /// Шаг назад (`back`) или вперёд от показанного места.
    Step { back: bool },
}
