//! Поиск: по проекту, нечёткий поиск по имени, строка ввода.

use crate::app::{App, SearchEvent};
pub(crate) mod finders;
pub(crate) mod fuzzy;
pub(crate) mod project_search;
pub(crate) mod prompt;
mod state;

pub(crate) use state::Finder;

impl App {
    /// Событие поиска: найденное в файле, файлы проекта, найденное по проекту, итог замены.
    pub(crate) fn on_search(&mut self, event: SearchEvent) {
        match event {
            SearchEvent::Found(id, revision, found) => self.found(id, revision, found),
            SearchEvent::FilesRanked(id, files) => self.ranked(id, files),
            SearchEvent::ProjectSearchDone(id, found) => self.search_done(id, found),
            SearchEvent::Replaced(replaced) => self.replaced(replaced),
            SearchEvent::Files(root, files, cut) => self.files(&root, files, cut),
        }
    }
}
