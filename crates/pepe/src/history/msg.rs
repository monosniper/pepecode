/// Сколько мест помнит история.
pub(crate) const MAX_LOCATIONS: usize = 100;

#[derive(Debug)]
pub enum HistoryMsg {
    /// Шагнуть назад (`back`) или вперёд от текущего места.
    Step { back: bool },
}
