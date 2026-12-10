//! Переключатели поиска и замена в файле: строка замены, замена выделенного вхождения
//! с переходом к следующему, замена всех вхождений одной правкой.

use pepe_core::{Command, Cursor};

use super::PromptKind;
use crate::editor::{commands::ScrollAfter, input_field::Field};
use crate::{app::App, paint, text::Phrase};

impl App {
    /// Переключатель поиска `switch` меняет своё состояние; поиск в файле или по проекту идёт
    /// заново.
    pub(crate) fn switch(&mut self, switch: paint::SearchToggle) {
        let flags = &mut self.find.flags;
        let flag = match switch {
            paint::SearchToggle::Case => &mut flags.case,
            paint::SearchToggle::Word => &mut flags.word,
            paint::SearchToggle::Regex => &mut flags.regex,
        };
        *flag = !*flag;
        self.refresh();
    }

    /// Строка замены поиска в файле или по проекту открывается (клавиши - полю замены) или
    /// закрывается (клавиши - полю поиска).
    pub(crate) fn toggle_replace(&mut self) {
        let Some(prompt) = (self.find.prompt.as_mut())
            .filter(|prompt| matches!(prompt.ask, PromptKind::Find | PromptKind::Grep))
        else {
            return;
        };
        prompt.replace = match prompt.replace.take() {
            Some(_) => None,
            None => Some(Field::new(String::new())),
        };
        prompt.on_replace = prompt.replace.is_some();
        self.redraw();
    }

    /// Открывает поиск `ask` (в файле или по проекту) сразу со строкой замены.
    pub(crate) fn ask_replace(&mut self, ask: PromptKind) {
        self.ask(ask);
        let bare = (self.find.prompt.as_ref()).is_some_and(|prompt| prompt.replace.is_none());
        if self.find.asking(&[ask]) && bare {
            self.toggle_replace();
        }
    }

    /// Заменить все: в окне поиска по проекту - в отмеченных файлах, иначе - в показанном файле.
    pub(crate) fn replace_all(&mut self) {
        match self.find.grepping() {
            true => self.replace_project(),
            false => self.replace_in_file(),
        }
    }

    /// Искомое и шаблон замены, если найденное в файле можно заменять: открыта строка замены,
    /// а вхождения найдены в нынешнем тексте показанной вкладки.
    fn swap_query(&mut self) -> Option<(pepe_core::Query, String)> {
        let with = self.find.prompt.as_ref()?.with()?.to_owned();
        let revision = self.tabs.shown()?.buffer().revision();
        if revision != self.find.found_in || !self.editable() {
            return None;
        }

        Some((self.query()?, with))
    }

    /// Замены вхождений строки `line` показанного файла: места и тексты.
    fn swaps_in_line(
        &self,
        (query, with): (&pepe_core::Query, &str),
        line: usize,
    ) -> Vec<(Cursor, Cursor, String)> {
        let Some(editor) = self.tabs.shown() else {
            return Vec::new();
        };
        let buffer = editor.buffer();
        let text = buffer.line(line, 0..buffer.line_len(line));
        let at = |column| Cursor { line, column };

        (query.swaps(&text, with).into_iter())
            .map(|(start, end, swap)| (at(start), at(end), swap))
            .collect()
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
        let (line, start, end) = self.find.found[at];
        let mut swaps = self.swaps_in_line((&query, &with), line);
        swaps.retain(|(from, to, _)| (from.column, to.column) == (start, end));
        if self.apply(Command::Replace(swaps), ScrollAfter::Reveal) {
            self.seek();
        }
    }

    /// Заменяет все вхождения в показанном файле одной правкой: одна запись отмены.
    fn replace_in_file(&mut self) {
        let Some((query, with)) = self.swap_query() else {
            return;
        };
        let mut lines: Vec<usize> = self.find.found.iter().map(|&(line, ..)| line).collect();
        lines.dedup();
        let mut swaps: Vec<_> = (lines.into_iter())
            .flat_map(|line| self.swaps_in_line((&query, &with), line))
            .collect();
        swaps.reverse();
        let count = swaps.len();
        if self.apply(Command::Replace(swaps), ScrollAfter::Reveal) {
            self.done(Phrase::Replaced { count, files: 1 }.to_string());
            self.seek();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Вкладка с текстом `text`, открытый поиск с заменой `with` и найденное в нынешнем тексте.
    fn replacing(text: &str, find: &str, with: &str) -> crate::app::App {
        let (mut app, _events) = crate::app::tests::with_tab("swap.txt", text);
        app.ask_replace(PromptKind::Find);
        let prompt = app.find.prompt_mut().unwrap();
        prompt.field.set(find.into());
        prompt.replace.as_mut().unwrap().set(with.into());
        let query = app.query().unwrap();
        let snapshot = app.tabs[0].buffer().snapshot();
        app.find.found = Arc::new(snapshot.find(&query, || true).unwrap());
        app.find.found_in = snapshot.revision();

        app
    }

    #[test]
    fn replace_all_in_a_file_is_one_undo_step_and_uses_groups() {
        let mut app = replacing("a1 a2\nb\na3\n", r"a(\d)", "<$1>");
        app.switch(paint::SearchToggle::Regex);
        assert!(app.find.flags.regex);
        let query = app.query().unwrap();
        let snapshot = app.tabs[0].buffer().snapshot();
        app.find.found = Arc::new(snapshot.find(&query, || true).unwrap());
        app.replace_all();
        assert_eq!(crate::app::tests::text(&app), "<1> <2>\nb\n<3>\n");
        assert!(app.apply(Command::Undo, ScrollAfter::Stay));
        assert_eq!(crate::app::tests::text(&app), "a1 a2\nb\na3\n");
    }

    #[test]
    fn replace_one_swaps_only_the_selected_match() {
        let mut app = replacing("foo foo\nfoo\n", "foo", "bar");
        app.jump(1);
        app.replace_one();
        assert_eq!(crate::app::tests::text(&app), "foo bar\nfoo\n");
        // Найденное устарело с правкой: пока не найдено заново, замены нет.
        app.jump(1);
        app.replace_one();
        assert_eq!(crate::app::tests::text(&app), "foo bar\nfoo\n");
    }

    #[test]
    fn regex_switch_with_a_bad_pattern_stops_the_search() {
        let (mut app, _events) = crate::app::tests::with_tab("bad.txt", "a(b\n");
        app.ask(PromptKind::Find);
        app.switch(paint::SearchToggle::Regex);
        app.find.prompt_mut().unwrap().field.set("a(b".into());
        assert!(app.query().is_none());
        assert_eq!(app.find.bad().as_deref(), Some("знак 2: не закрыта ("));
        app.switch(paint::SearchToggle::Regex);
        assert!(app.query().is_some() && app.find.bad().is_none());
    }
}
