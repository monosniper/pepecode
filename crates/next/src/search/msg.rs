use crate::exec::view::Origin;

#[derive(Debug)]
pub enum SearchMsg {
    /// Строка поиска в файле; открыта - клавиши её полю.
    Find(Origin),
    /// Строка поиска файла.
    File(Origin),
}
