//! Маршрутизация к поиску в файле и замене найденного.

use std::sync::Arc;

use pepe_core::{Command, Cursor, Query};
use pepe_ui::keys::Mods;
use winit::keyboard::{Key, NamedKey};

use crate::{
    app::{App, Event, SearchEvent},
    chrome::status::BackgroundWork,
    editor::commands::ScrollAfter,
    keymap::pressed::Pressed,
    paint,
    search::prompt::{PromptKind, find_in_file::next},
    text::Phrase,
};

impl App {
    /// Искомое строки ввода с переключателями; ошибка в выражении запоминается для показа.
    pub(crate) fn query(&mut self) -> Option<Query> {
        let text = (self.parts.prompt.line()).map(|line| line.field.text.clone());
        self.parts.search.query(text.as_deref())
    }

    /// Ищет текст строки ввода в показанном файле в фоновом потоке; вхождения приходят
    /// событием `Found`, и выделяется ближайшее.
    pub(crate) fn seek(&mut self) {
        self.parts.search.select_found(true);
        self.search_file();
    }

    /// Текст показанного файла изменился при открытой строке поиска в файле: вхождения ищутся
    /// заново, курсор и выделение остаются.
    pub(crate) fn find_edited(&mut self) {
        if self.parts.prompt.asking(&[PromptKind::Find]) {
            self.parts.search.select_found(false);
            self.search_file();
        }
    }

    pub(crate) fn search_file(&mut self) {
        if self.parts.prompt.line().is_none()
            || self.parts.texts.at(self.parts.panes.shown()).is_none()
        {
            return;
        }
        let (id, searched) = self.parts.search.next_search();
        let (Some(query), Some(editor)) =
            (self.query(), self.parts.texts.at(self.parts.panes.shown()))
        else {
            self.parts.search.clear_found();
            return;
        };
        let snapshot = editor.buffer().snapshot();
        let proxy = self.proxy.clone();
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
        if self.parts.prompt.keys_in_text(text) {
            self.redraw();
        }
    }

    /// Нажатие `pressed` в тексте при открытой строке поиска в файле: F3 и Shift+F3 - к следующему
    /// и предыдущему найденному, Esc закрывает строку, если нет подсказки параметров (лишние
    /// курсоры Esc снимает раньше). `true` - клавиша взята.
    pub(crate) fn find_key(&mut self, pressed: &Pressed) -> bool {
        if !self.parts.prompt.asking(&[PromptKind::Find]) {
            return false;
        }
        match pressed.logical {
            Key::Named(NamedKey::F3) => {
                self.jump(if pressed.mods.has(Mods::SHIFT) { -1 } else { 1 })
            }
            Key::Named(NamedKey::Escape) if !self.signature_shown() => self.dismiss(),
            _ => return false,
        }

        true
    }

    /// Вхождения поиска `id` в тексте номер `revision` показанного файла. Ответ на устаревший
    /// запрос и ответ, пришедший после закрытия строки поиска, отбрасываются.
    pub(crate) fn found(&mut self, id: u64, revision: u64, found: Vec<(usize, usize, usize)>) {
        let finding = self.parts.prompt.asking(&[PromptKind::Find]);
        if !finding {
            return;
        }
        if let Some(select) = self.parts.search.found_arrived(id, revision, found) {
            if select {
                self.jump(0);
            }
            self.redraw();
        }
    }

    /// Выделяет вхождение: ближайшее от курсора (`step` 0), следующее (1) или предыдущее (-1),
    /// по кругу.
    pub(crate) fn jump(&mut self, step: isize) {
        let (Some(editor), false) = (
            self.parts.texts.at(self.parts.panes.shown()),
            self.parts.search.found().is_empty(),
        ) else {
            return;
        };
        let at = (editor.selection()).map_or(editor.cursor(), |(start, _)| start);
        let found = self.parts.search.found();
        let index = next(&found, (at.line, at.column), step);
        let (line, start, end) = found[index];
        let at = |column| Cursor { line, column };
        self.reach(at(start), Some(at(end)), false);
    }

    /// Alt+Enter в строке поиска: курсоры с выделением на все найденные, главный - на
    /// ближайшем от курсора; строка поиска закрывается.
    pub(crate) fn select_found(&mut self) {
        let (Some(editor), false) = (
            self.parts.texts.at(self.parts.panes.shown()),
            self.parts.search.found().is_empty(),
        ) else {
            return;
        };
        let found = Arc::clone(&self.parts.search.found());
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
        match self.parts.mouse.hovered_target() {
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
        let start = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .and_then(|editor| editor.selection());
        let at = start.and_then(|(start, _)| {
            let at = (start.line, start.column);

            (self
                .parts
                .search
                .found()
                .binary_search_by_key(&at, |&(line, column, _)| (line, column)))
            .ok()
        });

        (at, self.parts.search.found().len())
    }
}

impl App {
    /// Переключатель поиска `switch` меняет своё состояние; поиск в файле или по проекту идёт
    /// заново.
    pub(crate) fn switch(&mut self, switch: paint::SearchToggle) {
        self.parts.search.switch(switch);
        self.refresh();
    }

    /// Строка замены поиска в файле или по проекту открывается (клавиши - полю замены) или
    /// закрывается (клавиши - полю поиска).
    pub(crate) fn toggle_replace(&mut self) {
        if self.parts.prompt.toggle_replace() {
            self.redraw();
        }
    }

    /// Открывает поиск `ask` (в файле или по проекту) сразу со строкой замены.
    pub(crate) fn ask_replace(&mut self, ask: PromptKind) {
        self.ask(ask);
        let bare = self
            .parts
            .prompt
            .line()
            .is_some_and(|prompt| prompt.replace.is_none());
        if self.parts.prompt.asking(&[ask]) && bare {
            self.toggle_replace();
        }
    }

    /// Заменить все: в окне поиска по проекту - в отмеченных файлах, иначе - в показанном файле.
    pub(crate) fn replace_all(&mut self) {
        match self.parts.prompt.grepping() {
            true => self.replace_project(),
            false => self.replace_in_file(),
        }
    }

    /// Искомое и шаблон замены, если найденное в файле можно заменять: открыта строка замены,
    /// а вхождения найдены в нынешнем тексте показанной вкладки.
    pub(crate) fn swap_query(&mut self) -> Option<(pepe_core::Query, String)> {
        let with = self.parts.prompt.line()?.with()?.to_owned();
        let revision = self
            .parts
            .texts
            .at(self.parts.panes.shown())?
            .buffer()
            .revision();
        if revision != self.parts.search.found_in() || !self.editable() {
            return None;
        }

        Some((self.query()?, with))
    }

    /// Заменяет выделенное вхождение и ищет заново: выделится следующее. Без выделенного
    /// вхождения выделяет ближайшее.
    pub(crate) fn replace_one(&mut self) {
        let Some(at) = self.counter().0 else {
            return self.jump(0);
        };
        let Some((query, with)) = self.swap_query() else {
            return;
        };
        let (line, start, end) = self.parts.search.found()[at];
        let mut swaps =
            self.parts
                .texts
                .swaps_in_line(self.parts.panes.shown(), (&query, &with), line);
        swaps.retain(|(from, to, _)| (from.column, to.column) == (start, end));
        if self.apply(Command::Replace(swaps), ScrollAfter::Reveal) {
            self.seek();
        }
    }

    /// Заменяет все вхождения в показанном файле одной правкой: одна запись отмены.
    pub(crate) fn replace_in_file(&mut self) {
        let Some((query, with)) = self.swap_query() else {
            return;
        };
        let mut lines: Vec<usize> = self
            .parts
            .search
            .found()
            .iter()
            .map(|&(line, ..)| line)
            .collect();
        lines.dedup();
        let mut swaps: Vec<_> = (lines.into_iter())
            .flat_map(|line| {
                self.parts
                    .texts
                    .swaps_in_line(self.parts.panes.shown(), (&query, &with), line)
            })
            .collect();
        swaps.reverse();
        let count = swaps.len();
        if self.apply(Command::Replace(swaps), ScrollAfter::Reveal) {
            self.done(Phrase::Replaced { count, files: 1 }.to_string());
            self.seek();
        }
    }
}
