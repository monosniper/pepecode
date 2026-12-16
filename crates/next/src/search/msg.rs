use std::path::PathBuf;

use crate::{exec::view::Origin, world::Pasted};

#[derive(Debug)]
pub enum SearchMsg {
    /// Строка поиска в файле; открыта - клавиши её полю.
    Find(Origin),
    /// Строка открытия файла.
    File(Origin),
    /// Закрыть открытую строку, у кого бы ни были клавиши.
    Cancel,
    /// К следующему или прошлому (`back`) найденному.
    Step { back: bool },
    /// Окошко предпросмотра файла.
    Peek(PathBuf),
    /// Предпросмотр закрыт.
    Leave,
    /// Буфер обмена прочитан для строки с этим номером.
    Pasted(u64, Pasted),
}
