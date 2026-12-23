//! Страница: оформленный Markdown на всю вкладку, только чтение. Её файл пишет сам редактор в свой
//! каталог состояния и узнаёт по каталогу, в котором он лежит.

use std::{path::Path, sync::Arc};

use crate::{
    infra::{panics::guarded, util::read_text},
    markdown::{self, Block},
    text::{UiText, t},
};

/// Каталог страниц в каталоге состояния.
pub const PAGES_DIR: &str = ".pepe-pages";

pub fn is_markdown_page(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|directory| directory == PAGES_DIR)
}

/// Читает и разбирает страницу. Вызывать не из UI-потока.
pub fn open(path: &Path) -> Result<Arc<Vec<Block>>, String> {
    let text = read_text(path).map_err(|error| error.to_string())?;

    guarded(t(UiText::DecoderFailed), || {
        Ok(Arc::new(markdown::blocks(&text)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_is_known_by_its_folder() {
        assert!(is_markdown_page(Path::new(
            "/state/.pepe-pages/Список изменений"
        )));
        assert!(!is_markdown_page(Path::new(
            "/state/pages/Список изменений"
        )));
        assert!(!is_markdown_page(Path::new("/state/.pepe-pages")));
        assert!(!is_markdown_page(Path::new("/")));
    }
}
