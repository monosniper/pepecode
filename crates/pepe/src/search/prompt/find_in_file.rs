//! Поиск в файле: искомое с переключателями (ошибка в выражении - вместо поиска), вхождения
//! набранного, шаг по ним, счётчик и кнопки окошка; нажатия на кнопки поиска - `findbar_click`.

use crate::app::SearchEvent;
use std::sync::Arc;

use pepe_core::{Command, Cursor, Query};
use winit::keyboard::{Key, NamedKey};

use super::PromptKind;
use crate::paint;
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
    editor::commands::ScrollAfter,
};

impl App {
    /// Искомое строки ввода с переключателями. Ошибка в выражении запоминается для показа,
    /// и искать нечего; пустую строку искать незачем.
    pub(crate) fn query(&mut self) -> Option<Query> {
        let text = &self.find.prompt.as_ref()?.field.text;
        self.find.bad = None;
        if text.is_empty() {
            return None;
        }
        Query::new(text, self.find.flags)
            .map_err(|bad| self.find.bad = Some(bad))
            .ok()
    }

    /// Ищет текст строки ввода в показанном файле в фоновом потоке; вхождения приходят
    /// событием `Found`, и выделяется ближайшее.
    pub(super) fn seek(&mut self) {
        self.find.select = true;
        self.search_file();
    }

    /// Текст показанного файла изменился при открытой строке поиска в файле: вхождения ищутся
    /// заново, курсор и выделение остаются.
    pub(crate) fn find_edited(&mut self) {
        if self.find.asking(&[PromptKind::Find]) {
            self.find.select = false;
            self.search_file();
        }
    }

    fn search_file(&mut self) {
        if self.find.prompt.is_none() || self.tabs.shown().is_none() {
            return;
        }
        let id = self.find.searched.next();
        let (Some(query), Some(editor)) = (self.query(), self.tabs.shown()) else {
            self.find.found = Arc::default();
            return;
        };
        let snapshot = editor.buffer().snapshot();
        let (proxy, searched) = (self.proxy.clone(), self.find.searched.clone());
        self.begin(BackgroundWork::Searching);
        // Поток на каждую букву; поиск, сменённый следующей буквой, бросается, но отвечает:
        // ответ снимает подпись поиска.
        proxy.spawn(move || {
            let wanted = || searched.is_current(id);
            let found = snapshot.find(&query, wanted).unwrap_or_default();
            Event::Search(SearchEvent::Found(id, snapshot.revision(), found))
        });
    }

    /// Клавиши при открытой строке поиска в файле: у текста редактора (`text`) или у её поля.
    /// Строка и подсветка найденного остаются.
    pub(crate) fn find_keys(&mut self, text: bool) {
        let Some(prompt) =
            (self.find.prompt.as_mut()).filter(|prompt| prompt.ask == PromptKind::Find)
        else {
            return;
        };
        if prompt.in_text != text {
            prompt.in_text = text;
            self.redraw();
        }
    }

    /// Клавиша `key` в тексте при открытой строке поиска в файле: F3 и Shift+F3 - к следующему
    /// и предыдущему найденному, Esc закрывает строку, если нет подсказки параметров (лишние
    /// курсоры Esc снимает раньше). `true` - клавиша взята.
    pub(crate) fn find_key(&mut self, key: &Key) -> bool {
        if !self.find.asking(&[PromptKind::Find]) {
            return false;
        }
        match key {
            Key::Named(NamedKey::F3) => {
                let back = self.mouse.modifiers().shift_key();
                self.jump(if back { -1 } else { 1 });
            }
            Key::Named(NamedKey::Escape) if !self.signature_shown() => self.dismiss(),
            _ => return false,
        }

        true
    }

    /// Вхождения поиска `id` в тексте номер `revision` показанного файла. Ответ на устаревший
    /// запрос и ответ, пришедший после закрытия строки поиска, отбрасываются.
    pub(crate) fn found(&mut self, id: u64, revision: u64, found: Vec<(usize, usize, usize)>) {
        let finding = self.find.asking(&[PromptKind::Find]);
        if self.find.searched.is_current(id) && finding {
            self.find.found = Arc::new(found);
            self.find.found_in = revision;
            if self.find.select {
                self.jump(0);
            }
            self.redraw();
        }
    }

    /// Выделяет вхождение: ближайшее от курсора (`step` 0), следующее (1) или предыдущее (-1),
    /// по кругу.
    pub(super) fn jump(&mut self, step: isize) {
        let (Some(editor), false) = (self.tabs.shown(), self.find.found.is_empty()) else {
            return;
        };
        let at = (editor.selection()).map_or(editor.cursor(), |(start, _)| start);
        let index = next(&self.find.found, (at.line, at.column), step);
        let (line, start, end) = self.find.found[index];
        let at = |column| Cursor { line, column };
        self.reach(at(start), Some(at(end)), false);
    }

    /// Alt+Enter в строке поиска: курсоры с выделением на все найденные, главный - на
    /// ближайшем от курсора; строка поиска закрывается.
    pub(super) fn select_found(&mut self) {
        let (Some(editor), false) = (self.tabs.shown(), self.find.found.is_empty()) else {
            return;
        };
        let found = Arc::clone(&self.find.found);
        let at = (editor.selection()).map_or(editor.cursor(), |(start, _)| start);
        let main = next(&found, (at.line, at.column), 0);
        let spot = |&(line, start, end): &(usize, usize, usize)| {
            (
                Cursor {
                    line,
                    column: start,
                },
                Cursor { line, column: end },
            )
        };
        let mut spots: Vec<_> = (found.iter().enumerate())
            .filter(|&(index, _)| index != main)
            .map(|(_, place)| spot(place))
            .collect();
        spots.push(spot(&found[main]));
        self.dismiss();
        self.apply_silently(Command::Carets(spots), ScrollAfter::Reveal);
    }

    /// Нажатие на кнопку поиска: в окошке поиска по файлу - к предыдущему и следующему
    /// найденному, закрытие, строка замены и замена; переключатели и замена с флажками файлов -
    /// и в окне поиска по проекту. `true` - нажатие досталось кнопке.
    pub(crate) fn findbar_click(&mut self) -> bool {
        use paint::FindButton;
        match self.mouse.hovered_target() {
            paint::Target::Find(FindButton::Previous) => self.jump(-1),
            paint::Target::Find(FindButton::Next) => self.jump(1),
            paint::Target::Find(FindButton::Close) => self.dismiss(),
            paint::Target::Find(FindButton::Expand) => self.toggle_replace(),
            paint::Target::Find(FindButton::Replace) => self.replace_one(),
            paint::Target::Find(FindButton::ReplaceAll) => self.replace_all(),
            paint::Target::Switch(switch) => self.switch(switch),
            paint::Target::Check(row) => self.check_file(row),
            _ => return false,
        }

        true
    }

    /// Номер выделенного вхождения (от нуля) и число вхождений, для окошка поиска.
    pub(crate) fn counter(&self) -> (Option<usize>, usize) {
        let start = self.tabs.shown().and_then(|editor| editor.selection());
        let at = start.and_then(|(start, _)| {
            let at = (start.line, start.column);

            (self
                .find
                .found
                .binary_search_by_key(&at, |&(line, column, _)| (line, column)))
            .ok()
        });

        (at, self.find.found.len())
    }
}

/// Номер вхождения для курсора в месте `at` (строка, столбец): ближайшее не раньше него
/// (`step` 0), следующее за ним (1) или предыдущее (-1), по кругу. `found` не пуст.
pub(super) fn next(found: &[(usize, usize, usize)], at: (usize, usize), step: isize) -> usize {
    let count = found.len();
    let ahead = found.partition_point(|&(line, start, _)| (line, start) < at);
    let on = found
        .get(ahead)
        .is_some_and(|&(line, start, _)| (line, start) == at);
    match step {
        1 if on => (ahead + 1) % count,
        -1 => (ahead + count - 1) % count,
        _ => ahead % count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_in_file_returns_back_to_where_it_started() {
        let (mut app, _events) = crate::app::tests::with_tab("found.txt", "a\nb\nfoo\nfoo\n");
        app.ask(PromptKind::Find);
        app.find.found = Arc::new(vec![(2, 0, 3), (3, 0, 3)]);
        app.jump(0);
        app.jump(1);
        app.dismiss();
        assert_eq!(app.tabs[0].cursor().line, 3);
        app.go_back_or_forward(true);
        assert_eq!(app.tabs[0].cursor().line, 0);
    }

    #[test]
    fn alt_enter_puts_a_caret_on_every_match_and_closes_the_search() {
        let (mut app, _events) = crate::app::tests::with_tab("every.txt", "foo\nx foo\nfoo");
        app.apply_silently(
            Command::Place {
                cursor: Cursor { line: 1, column: 0 },
                select: false,
            },
            ScrollAfter::Stay,
        );
        app.ask(PromptKind::Find);
        app.find.found = Arc::new(vec![(0, 0, 3), (1, 2, 5), (2, 0, 3)]);
        app.select_found();
        assert!(app.find.prompt().is_none());
        let editor = &app.tabs[0];
        assert_eq!(editor.caret_count(), 3);
        assert_eq!(editor.selected_text().as_deref(), Some("foo\nfoo\nfoo"));
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 5 });
    }

    #[test]
    fn search_steps_over_matches_in_a_circle() {
        let found = [(1, 4, 6), (1, 9, 11), (5, 0, 2)];

        // Ближайшее не раньше курсора; с конца файла - первое.
        assert_eq!(next(&found, (0, 0), 0), 0);
        assert_eq!(next(&found, (1, 4), 0), 0);
        assert_eq!(next(&found, (1, 5), 0), 1);
        assert_eq!(next(&found, (9, 0), 0), 0);
        // Следующее и предыдущее от выделенного вхождения.
        assert_eq!(next(&found, (1, 4), 1), 1);
        assert_eq!(next(&found, (5, 0), 1), 0);
        assert_eq!(next(&found, (1, 4), -1), 2);
        assert_eq!(next(&found, (5, 0), -1), 1);
        // Курсор между вхождениями.
        assert_eq!(next(&found, (3, 0), 1), 2);
        assert_eq!(next(&found, (3, 0), -1), 1);
    }
}
