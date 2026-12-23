//! Поиск символа в файле активной панели: дерево символов, которое набранное сужает до подходящих
//! и тех, в которых они лежат.

use std::path::PathBuf;

use pepe_lib::{
    hints::breadcrumbs::{SymbolMatch, innermost_symbol, matching_symbols},
    nav::symbols::symbol_icon,
};
use pepe_ui::{
    draw::parts::FoundSymbolRow,
    text::{UiText, t},
};

use super::{
    Search,
    line::{SearchLine, SearchMode},
};
use crate::{
    exec::{Cx, ViewReader, view::OpenCause},
    file_outline::{
        msg::FileOutlineMsg,
        view::{FileSymbolsView, file_symbols},
    },
    panes::view::ShownFiles,
    status::msg::StatusMsg,
    texts::view::Caret,
    widget::list::{List, Rows},
};

#[derive(Default)]
pub(super) struct FileSymbolSearch {
    path: Option<PathBuf>,
    symbols: Option<FileSymbolsView>,
    pub(super) rows: Vec<SymbolMatch>,
    pub(super) list: List,
    pub(super) version: u64,
}

impl FileSymbolSearch {
    pub(super) fn row(&self, row: usize) -> FoundSymbolRow<'_> {
        let SymbolMatch { index, letters } = &self.rows[row];
        let symbols = self.symbols.as_ref().map_or(&[][..], |it| &it.symbols);
        let symbol = &symbols[*index];
        let (icon, class) = symbol_icon(symbol.kind);

        FoundSymbolRow {
            icon,
            class,
            name: &symbol.name,
            letters,
            container: "",
            place: "",
            depth: symbol.depth,
        }
    }

    /// Что стоит на месте пустого списка.
    pub(super) fn empty_text(&self, views: &ViewReader) -> &'static str {
        t(file_symbols(self.path.as_ref(), views)
            .err()
            .unwrap_or(UiText::NothingFound))
    }
}

impl Search {
    fn file_symbols(&self) -> Option<(&SearchLine, &FileSymbolSearch)> {
        let line = self.line.get(&())?;
        match &line.mode {
            SearchMode::FileSymbol(symbols) => Some((line, symbols)),
            _ => None,
        }
    }

    /// Открывает окошко символов файла, а открытое закрывает. Если символов у файла нет, вместо
    /// окошка причина стоит в строке статуса.
    pub(super) fn open_file_symbols(&mut self, cause: OpenCause, cx: &mut Cx<Self>) {
        if self.file_symbols().is_some() {
            return self.close(cx);
        }
        let path = cx
            .read::<ShownFiles>(&())
            .and_then(|it| it.active())
            .cloned();
        match file_symbols(path.as_ref(), &cx.views()) {
            Ok(_) | Err(UiText::ParsingFile) => {}
            Err(reason) => return cx.send(StatusMsg::Show(t(reason).into())),
        }
        let symbols = FileSymbolSearch {
            path,
            ..FileSymbolSearch::default()
        };
        self.open(
            cause,
            (String::new(), None),
            SearchMode::FileSymbol(symbols),
            cx,
        );
        self.list_file_symbols(cx);
    }

    /// Символы файла пришли или сменились: составляет список заново.
    pub(super) fn file_symbols_changed(&mut self, cx: &mut Cx<Self>) {
        let is_changed = self.file_symbols().is_some_and(|(_, search)| {
            search.symbols.as_ref() != file_symbols(search.path.as_ref(), &cx.views()).ok()
        });
        if is_changed {
            self.list_file_symbols(cx);
        }
    }

    /// Составляет список по набранному: выбран символ, подходящий лучше всех, а пока ничего не
    /// набрано - символ под курсором.
    pub(super) fn list_file_symbols(&mut self, cx: &mut Cx<Self>) {
        let (page, now) = (
            super::paint::visible_name_rows(cx.style(), &cx.views()),
            cx.now,
        );
        let Some((line, search)) = self.file_symbols() else {
            return;
        };
        let typed = line.query_field.text().trim();
        let symbols = file_symbols(search.path.as_ref(), &cx.views())
            .ok()
            .cloned();
        let all = symbols.as_ref().map_or(&[][..], |it| &it.symbols);
        let (rows, best_row) = matching_symbols(all, typed);
        let caret = search.path.as_ref().and_then(|path| cx.read::<Caret>(path));
        let at_caret = caret.and_then(|caret| innermost_symbol(all, caret.position));
        let selected = match typed.is_empty() {
            true => at_caret.unwrap_or(0),
            false => best_row,
        };
        let count = rows.len();
        if let Some(line) = self.line.get_mut(&(), cx)
            && let SearchMode::FileSymbol(search) = &mut line.mode
        {
            (search.rows, search.symbols) = (rows, symbols);
            search.list = List::default();
            search
                .list
                .select(selected, Rows::Even { count, page }, now);
            search.version += 1;
        }
    }

    /// Закрывает окошко и ставит курсор на имя выбранного символа; если список пуст, ничего не
    /// делает.
    pub(super) fn open_file_symbol(&mut self, aside: bool, cx: &mut Cx<Self>) {
        let selected = self.file_symbols().and_then(|(_, search)| {
            let row = search.rows.get(search.list.selected())?;
            let view = search.symbols.as_ref()?;

            Some(FileOutlineMsg::GoTo {
                path: search.path.clone()?,
                revision: view.revision,
                at: view.symbols[row.index].name_start,
                aside,
            })
        });
        if let Some(msg) = selected {
            self.close(cx);
            cx.send(msg);
        }
    }
}
