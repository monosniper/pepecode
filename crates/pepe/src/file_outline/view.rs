use std::{path::PathBuf, sync::Arc};

use pepe_lib::hints::breadcrumbs::Symbol;
use pepe_ui::text::UiText;

use crate::{
    exec::{ComponentId, SinglePublisher, ViewReader, ViewType, view::AreaKey},
    files::view::panel_list_area,
    highlighting::view::ParsedTree,
    texts::view::Text,
};

/// Структура файла в панели файлов.
pub const OUTLINE_PANEL: AreaKey = panel_list_area(ComponentId::FileOutline);

/// Символы текста `revision` по порядку, вложенные - сразу за внешним; места - в символах.
#[derive(Clone, Debug)]
pub struct FileSymbolsView {
    pub revision: u64,
    pub symbols: Arc<Vec<Symbol>>,
}

/// Списки сравниваются по указателю, а не по содержимому.
impl PartialEq for FileSymbolsView {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision && Arc::ptr_eq(&self.symbols, &other.symbols)
    }
}

/// Символы файла активной панели: из ответа языкового сервера, а без него - объявления из дерева
/// разбора. Разбирают его, только пока структуру показывают; `None` - символов ещё нет.
pub struct FileSymbols;

impl ViewType for FileSymbols {
    type Publisher = SinglePublisher<super::FileOutline>;
    type Id = PathBuf;
    type Value = Option<FileSymbolsView>;
}

/// Символы файла `path`; без них - причина для пользователя.
pub fn file_symbols<'a>(
    path: Option<&PathBuf>,
    views: &ViewReader<'a>,
) -> Result<&'a FileSymbolsView, UiText> {
    let text = path.and_then(|path| Some((path, views.read::<Text>(path)?)));
    let Some((path, text)) = text else {
        return Err(UiText::NoFileOutline);
    };
    if let Some(Some(symbols)) = views.read::<FileSymbols>(path) {
        return match symbols.symbols.is_empty() {
            true => Err(UiText::NoSymbolsInFile),
            false => Ok(symbols),
        };
    }
    let has_grammar = text
        .parsed_as()
        .is_some_and(|language| language.grammar_name().is_some());
    let is_parsed_without_tree = views
        .read::<ParsedTree>(path)
        .is_some_and(|tree| tree.0.is_none());

    Err(match has_grammar && !is_parsed_without_tree {
        true => UiText::ParsingFile,
        false => UiText::NoFileOutline,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_differ_by_revision_and_by_list() {
        let view = |revision, symbols: &Arc<Vec<Symbol>>| FileSymbolsView {
            revision,
            symbols: symbols.clone(),
        };
        let (list, other_list) = (Arc::default(), Arc::default());
        assert_eq!(view(1, &list), view(1, &list));
        assert_ne!(view(1, &list), view(2, &list));
        assert_ne!(view(1, &list), view(1, &other_list));
    }
}
