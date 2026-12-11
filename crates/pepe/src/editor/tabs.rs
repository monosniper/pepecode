//! Вкладки: место новой вкладки среди вкладок прошлого сеанса, файл настроек по образцу.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Место новой вкладки `path`: вкладка сеанса `order` встаёт перед первой открытой вкладкой
/// сеанса, стоящей в нём дальше неё; остальные - в конец.
pub(crate) fn slot<'a>(
    order: &[PathBuf],
    tabs: impl Iterator<Item = &'a Path>,
    path: &Path,
) -> usize {
    let rank = |path: &Path| order.iter().position(|known| known == path);
    let own = rank(path);
    let mut count = 0;
    for tab in tabs {
        if own.is_some_and(|own| rank(tab).is_some_and(|other| other > own)) {
            return count;
        }
        count += 1;
    }

    count
}

/// Создаёт файл с текстом `text`, если его нет; существующий не трогает.
pub(crate) fn create(path: &Path, text: &str) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(text.as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_tabs_take_their_places_whatever_order_they_are_read_in() {
        let order: Vec<PathBuf> = ["/a", "/b", "/c"].map(PathBuf::from).into();
        let at =
            |tabs: &[&str], path: &str| slot(&order, tabs.iter().map(Path::new), Path::new(path));
        assert_eq!(at(&[], "/c"), 0);
        assert_eq!(at(&["/c"], "/a"), 0);
        assert_eq!(at(&["/a", "/c"], "/b"), 1);
        // Файл не из сеанса встаёт в конец, вкладки не из сеанса не мешают.
        assert_eq!(at(&["/a", "/c"], "/x"), 2);
        assert_eq!(at(&["/x", "/c"], "/b"), 1);
    }
}
