/// Сколько мест помнит история.
pub(crate) const MAX_LOCATIONS: usize = 100;

#[derive(Debug)]
pub enum HistoryMsg {
    /// Шаг назад (`back`) или вперёд от показанного места.
    Step { back: bool },
}
