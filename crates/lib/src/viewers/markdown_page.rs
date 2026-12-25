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

/// Своя ли это страница редактора, а не файл пользователя.
pub fn is_own_page(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|directory| directory == PAGES_DIR)
}

pub fn is_markdown_page(path: &Path) -> bool {
    is_own_page(path) && GitPage::of(path).is_none()
}

/// Вкладка git: её содержимое - не файл страницы, а то, что читает из репозитория `Diffs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitPage {
    Comparison,
    History,
}

impl GitPage {
    const ALL: [GitPage; 2] = [GitPage::Comparison, GitPage::History];

    /// Имя файла страницы: по нему вкладку узнают.
    pub fn file_name(self) -> &'static str {
        match self {
            GitPage::Comparison => "comparison.git",
            GitPage::History => "history.git",
        }
    }

    /// Заголовок вкладки.
    pub fn title(self) -> UiText {
        match self {
            GitPage::Comparison => UiText::ComparisonTab,
            GitPage::History => UiText::HistoryTab,
        }
    }

    pub fn of(path: &Path) -> Option<GitPage> {
        let name = path.file_name().filter(|_| is_own_page(path))?;

        (Self::ALL.into_iter()).find(|page| name == page.file_name())
    }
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
        let comparison = Path::new("/state/.pepe-pages/comparison.git");
        assert_eq!(GitPage::of(comparison), Some(GitPage::Comparison));
        assert!(is_own_page(comparison) && !is_markdown_page(comparison));
        assert_eq!(GitPage::of(Path::new("/project/comparison.git")), None);
    }
}
