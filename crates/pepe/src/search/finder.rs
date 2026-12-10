//! Строка ввода и поиск в файле: искомое с переключателями, номер поиска, найденное.

use std::sync::Arc;

use pepe_core::Query;

use crate::infra::work_queue::Latest;
use crate::search::{Finder, prompt::Prompt};

impl Finder {
    /// Искомое строки ввода с переключателями. Ошибка в выражении запоминается для показа,
    /// и искать нечего; пустую строку искать незачем.
    pub(crate) fn query(&mut self) -> Option<Query> {
        let text = &self.prompt.as_ref()?.field.text;
        self.bad = None;
        if text.is_empty() {
            return None;
        }
        Query::new(text, self.flags)
            .map_err(|bad| self.bad = Some(bad))
            .ok()
    }

    /// Ответ поиска в файле выделит ближайшее вхождение (`select`) или оставит выделение.
    pub(crate) fn select_found(&mut self, select: bool) {
        self.select = select;
    }

    /// Новый поиск в файле: его номер и общий номер последнего, по которому поток бросает
    /// устаревший.
    pub(crate) fn next_search(&mut self) -> (u64, Latest) {
        (self.searched.next(), self.searched.clone())
    }

    /// Найденное в файле гаснет.
    pub(crate) fn clear_found(&mut self) {
        self.found = Arc::default();
    }

    /// Вхождения поиска `id` в тексте номер `revision`: ответ на устаревший запрос
    /// отбрасывается. `Some(select)` - вхождения приняты, выделить ли ближайшее.
    pub(crate) fn found_arrived(
        &mut self,
        id: u64,
        revision: u64,
        found: Vec<(usize, usize, usize)>,
    ) -> Option<bool> {
        if !self.searched.is_current(id) {
            return None;
        }
        (self.found, self.found_in) = (Arc::new(found), revision);

        Some(self.select)
    }

    /// Номер текста, в котором найдено показанное.
    pub(crate) fn found_in(&self) -> u64 {
        self.found_in
    }

    /// Переключатель поиска `switch` меняет своё состояние.
    pub(crate) fn switch(&mut self, switch: crate::paint::SearchToggle) {
        let flags = &mut self.flags;
        let flag = match switch {
            crate::paint::SearchToggle::Case => &mut flags.case,
            crate::paint::SearchToggle::Word => &mut flags.word,
            crate::paint::SearchToggle::Regex => &mut flags.regex,
        };
        *flag = !*flag;
    }

    /// Открывает строку ввода `prompt` вместо открытой; прежняя - в ответе.
    pub(crate) fn replace_prompt(&mut self, prompt: Prompt) -> Option<Prompt> {
        self.prompt.replace(prompt)
    }

    /// Список найденного `hits` с выбором на первой строке; `listing` - в панели файлов.
    pub(crate) fn offer_hits(&mut self, hits: Vec<crate::search::prompt::Hit>, listing: bool) {
        (self.hits, self.hit, self.listing) = (hits, 0, listing);
        self.hits_scroll.reset();
    }

    /// Прочитан список файлов проекта; `true` - он не тот, что был.
    pub(crate) fn set_files(&mut self, files: Vec<String>) -> bool {
        let changed = *self.files != files;
        self.files = Arc::new(files);

        changed
    }

    /// Новое ранжирование файлов проекта: его номер и файлы.
    pub(crate) fn next_rank(&mut self) -> (u64, Arc<Vec<String>>) {
        self.ranked += 1;

        (self.ranked, Arc::clone(&self.files))
    }

    /// Ранжирование `id` - последнее.
    pub(crate) fn rank_current(&self, id: u64) -> bool {
        id == self.ranked
    }

    /// Список найденного прокручивается к выбранной строке среди `page` видимых.
    pub(crate) fn reveal_hit(&mut self, page: usize) {
        self.hits_scroll.show(self.hit, page);
    }

    /// Закрывает строку ввода и отдаёт её.
    pub(crate) fn take_prompt(&mut self) -> Option<Prompt> {
        self.prompt.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_of_a_replaced_search_is_dropped() {
        let mut find = Finder::default();
        let (first, _) = find.next_search();
        let (second, _) = find.next_search();
        assert!(find.found_arrived(first, 1, vec![(0, 0, 1)]).is_none());
        assert!(find.found().is_empty());
        assert_eq!(find.found_arrived(second, 1, vec![(0, 0, 1)]), Some(false));
        assert_eq!((find.found().len(), find.found_in()), (1, 1));
    }
}
