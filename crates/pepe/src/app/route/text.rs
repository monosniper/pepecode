//! Маршрутизация к разбору текста: подсветка, известное о тексте, дополнение.

use std::{path::PathBuf, sync::Arc};

use lsp_types::CompletionResponse;
use pepe_core::{Command, Cursor};
use winit::keyboard::Key;

use crate::{
    app::App,
    chrome::menu::{Kind, Menu},
    editor::commands::ScrollAfter,
    lang::{
        completion::{
            Completing, Item, Pick, TypedPrefix, narrow, pick, place, server::items, shifted,
            trigger, word_end,
        },
        syntax,
        syntax::{Language, Request},
        text_analysis::{TextFacts, Tokens, highlighter, piece_colorer},
    },
    lsp,
    text::{Text, t},
    viewers::ViewKind,
};

impl App {
    /// Поставлены грамматики: поток подсветки начинается заново (прежний помнит грамматики,
    /// которых не было), вкладки подсвечиваются снова.
    pub(crate) fn restart_highlighting(&mut self) {
        (self.lang).restart_parsing(highlighter(&self.proxy), piece_colorer(&self.proxy));
        for index in 0..self.tabs.len() {
            self.highlight(index);
        }
    }

    /// Язык, которым подсвечивается вкладка `index`: он включён в настройках, а файл не больше
    /// порога.
    pub(crate) fn language(&self, index: usize) -> Option<Language> {
        let buffer = self.tabs[index].buffer();
        let language = Language::of(buffer.path())
            .filter(|language| self.chrome.settings().languages[language.module()]);

        language.filter(|language| buffer.len_bytes() <= language.limit())
    }

    /// Текст вкладки `index` новый (открыт, изменён, перечитан): он уходит в предпросмотр,
    /// потоку подсветки (цвета приходят событием `Highlighted`; файл выключенного языка и файл
    /// больше порога остаются без цветов), языковому серверу и на проверку.
    pub(crate) fn text_changed(&mut self, index: usize) {
        if !ViewKind::of(self.tabs[index].buffer().path()).edits_text() {
            return;
        }
        self.follow_text(index);
        self.ask_preview();
        self.highlight(index);
        self.sync_server(index);
        self.check_soon(index);
    }

    /// Всё известное о тексте вкладки `index` по номерам строк (цвета, токены, знаки у номеров,
    /// замечания, авторы, изменённые строки, подсказки в коде) едет вслед за правками до ответов
    /// о нём.
    pub(crate) fn follow_text(&mut self, index: usize) {
        let buffer = self.tabs[index].buffer();
        let path = buffer.path().to_owned();
        let moves = self.lang.text_facts_entry(path.clone()).follow(buffer);
        self.follow_problems(&path, &moves);
        self.show_inlays(index);
    }

    /// Предпросмотр справа (Markdown, таблица, SVG) показанной вкладки разбирается в фоне, если он
    /// включён и для нынешнего текста ещё не спрошен; у файла крупнее порога - надпись.
    /// Скрытые вкладки ждут показа.
    pub(crate) fn ask_preview(&mut self) {
        let Some(buffer) = self
            .tabs
            .get(self.tabs.active())
            .map(pepe_core::Editor::buffer)
        else {
            return;
        };
        let path = buffer.path();
        if !self.viewers.preview_shown()
            || !crate::viewers::preview::has(path)
            || !ViewKind::of(path).edits_text()
        {
            return;
        }
        let parsed = self.lang.text_facts_entry(path.to_owned());
        if parsed.preview_asked == Some(buffer.revision()) {
            return;
        }
        parsed.preview_asked = Some(buffer.revision());
        if buffer.len_bytes() > crate::viewers::preview::LIMIT {
            parsed.preview = Some(crate::viewers::preview::too_large());
            return self.redraw();
        }
        self.viewers.parse_preview(&self.proxy, buffer.snapshot());
    }

    /// Предпросмотр файла `path` разобран.
    pub(crate) fn previewed(&mut self, path: PathBuf, ready: crate::viewers::preview::Preview) {
        if self.tabs.index_of(&path).is_some() {
            let known = self.lang.text_facts_entry(path);
            known.preview = Some(crate::viewers::preview::keep_last(
                known.preview.as_ref(),
                ready,
            ));
        }
        self.redraw();
    }

    /// Текст вкладки `index` уходит потоку подсветки; без языка снимается всё полученное
    /// разбором.
    pub(crate) fn highlight(&mut self, index: usize) {
        let buffer = self.tabs[index].buffer();
        let Some(language) = self.language(index) else {
            let had = (self.lang.known_mut(buffer.path())).is_some_and(TextFacts::forget_syntax);
            if had && index == self.tabs.active() {
                self.redraw();
            }
            return;
        };
        let text = buffer.snapshot();
        if !self.lang.parse(Request { language, text }) {
            self.fail(t(Text::HighlightStopped).into());
        }
    }

    /// Цвета подсветки файла `path` для текста с номером `revision`. Ответ для текста, уже
    /// изменённого, тоже применяется со сдвигом вслед за правками: за ним идёт ответ для
    /// нынешнего.
    pub(crate) fn colored(
        &mut self,
        path: PathBuf,
        revision: u64,
        colored: Result<syntax::ParseResult, String>,
    ) {
        // Вкладку закрыли, язык выключили или файл перерос порог, пока текст разбирался.
        let Some(index) = self
            .tabs
            .index_of(&path)
            .filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        match colored {
            Ok(syntax::ParseResult {
                colors,
                folds,
                contracts,
            }) => {
                let buffer = self.tabs[index].buffer();
                let fresh = TextFacts {
                    foldable: Arc::new(folds),
                    contracts: Arc::new(contracts),
                    ..TextFacts::default()
                }
                .caught_up(revision, buffer);
                let parsed = self.lang.text_facts_entry(path.clone());
                (parsed.foldable, parsed.contracts) = (fresh.foldable, fresh.contracts);
                (parsed.plain, parsed.plain_at) = (Some(Arc::new(colors)), revision);
                self.follow_text(index);
                if index == self.tabs.active() {
                    self.redraw();
                }
            }
            Err(error) => self.fail(error),
        }
    }

    /// Семантические токены файла `file` с номером текста `revision` пришли от сервера.
    pub(crate) fn tokens_arrived(
        &mut self,
        file: PathBuf,
        revision: u64,
        tokens: Vec<crate::lang::semantic_tokens::Token>,
    ) {
        let Some(index) =
            (self.tabs.index_of(&file)).filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        let lines = self.tabs[index].buffer().line_count();
        self.lang.text_facts_entry(file.clone()).tokens = Some(Tokens {
            revision,
            lines,
            tokens: tokens.into(),
        });
        self.follow_text(index);
        if index == self.tabs.active() {
            self.redraw();
        }
    }
}

impl App {
    /// Набран текст или стёрт символ: список дополнения открывается, сужается или закрывается,
    /// а языковому серверу уходит вопрос о вариантах. `typed` - набранный текст.
    pub(crate) fn complete(&mut self, typed: Option<&str>) {
        // В предпросмотре поиска по проекту список встал бы у курсора основного редактора.
        if self.find.grepping() {
            return self.close_completion();
        }
        let open = self.chrome.menu().is_some_and(|menu| menu.completing());
        let Some(editor) = self
            .tabs
            .get(self.tabs.active())
            .filter(|editor| editor.selection().is_none() && editor.buffer().is_supported())
        else {
            return self.close_completion();
        };
        let cursor = editor.cursor();
        let typing = TypedPrefix::of(editor);
        let (before, prefix) = (&typing.before, &typing.prefix);
        let dot = self.language(self.tabs.active()) != Some(crate::lang::syntax::Language::Php);
        let triggered = typed.is_some_and(|typed| trigger(before, typed, dot));
        // Ввод без слова перед курсором и без знака обращения к члену список закрывает.
        if prefix.is_empty() && !triggered || typed.is_none() && !open {
            return self.close_completion();
        }
        let file = editor.buffer().path().to_owned();
        let asked = self.ask_completion();
        // Пока ответа нет, открытый список сужается по набранному; без сервера варианты -
        // слова файла.
        let mut items = match self.chrome.menu_mut().map(|menu| &mut menu.kind) {
            Some(Kind::Completion(completing))
                if completing.file == file && completing.line == cursor.line =>
            {
                std::mem::take(&mut completing.items)
            }
            _ => Vec::new(),
        };
        if !asked {
            items = (self.lang).near_words(&self.tabs[self.tabs.active()], prefix);
        }
        self.show_completion(file, items, typing);
    }

    /// Ответ языкового сервера о вариантах для файла `file` с номером текста `revision`.
    pub(crate) fn completed(
        &mut self,
        file: PathBuf,
        revision: u64,
        result: Option<CompletionResponse>,
    ) {
        let Some(editor) = self.tabs.shown() else {
            return;
        };
        // Ответ о тексте, который с тех пор правили, устарел: на новый текст уже спросили.
        if editor.buffer().path() != file || editor.buffer().revision() != revision {
            return;
        }
        // Открытое за это время меню другого вида ответ не затирает.
        if self.chrome.menu().is_some_and(|menu| !menu.completing()) {
            return;
        }
        let typing = TypedPrefix::of(editor);
        self.show_completion(file, items(result), typing);
    }

    /// Показывает варианты `items`, подходящие к слову перед курсором, а перед ними - фразы
    /// кода, которые сокращает это слово.
    pub(crate) fn show_completion(
        &mut self,
        file: PathBuf,
        mut items: Vec<Item>,
        typing: TypedPrefix,
    ) {
        let editor = &self.tabs[self.tabs.active()];
        let cursor = editor.cursor();
        let TypedPrefix {
            before,
            start,
            prefix,
        } = typing;
        narrow(&mut items, &prefix);
        // Фразы зависят от текста, строки и набранного: ответ сервера на тот же набор их не
        // пересчитывает.
        let key = (
            file.clone(),
            editor.buffer().revision(),
            cursor.line,
            prefix.clone(),
        );
        let found = self.lang.phrases(&self.tabs, key, &before, &prefix);
        let items: Vec<Item> = found.into_iter().chain(items).collect();
        let line = cursor.line;
        let at = self.spot(Cursor {
            line,
            column: start,
        });
        let Some(at) = at.filter(|_| !items.is_empty()) else {
            return self.fold_completion();
        };
        let completing = Completing {
            file,
            line,
            start,
            items,
            typed: prefix,
        };
        let menu = Menu::completion(at, completing, &self.chrome.settings().theme);
        self.show_menu(menu);
    }

    pub(crate) fn close_completion(&mut self) {
        if self.chrome.menu().is_some_and(Menu::completing) {
            self.close_menu();
        }
    }

    /// Клавиша при открытом списке дополнения; `plain` - без Ctrl, Alt и Super. `false` -
    /// клавиша идёт в текст как обычно: буква слова и Backspace оставляют список открытым,
    /// и он сужается по набранному, остальные его закрывают.
    pub(crate) fn completion_key(&mut self, key: &Key, plain: bool) -> bool {
        let Some(menu) = self.chrome.menu_mut() else {
            return false;
        };
        let Kind::Completion(completing) = &menu.kind else {
            return false;
        };
        let (count, picked) = (completing.items.len(), menu.picked);
        let moved = crate::editor::keys::pick(
            key,
            picked,
            (count, crate::chrome::menu::FEW),
            false,
            |_| false,
        );
        match moved.map_or_else(|| pick(key, plain), Pick::Step) {
            Pick::Step(picked) => {
                menu.picked = picked;
                menu.scroll.show(picked, crate::chrome::menu::FEW);
                self.redraw();

                true
            }
            Pick::Insert => {
                self.choose_menu(None, false);

                true
            }
            Pick::Keep => true,
            Pick::Narrow => false,
            Pick::Drop => {
                self.close_menu();

                true
            }
            Pick::Close => {
                self.close_menu();

                false
            }
        }
    }

    /// Вставляет вариант из строки `row` списка, а без неё - выбранный.
    pub(crate) fn insert_completion(&mut self, menu: Menu, row: Option<usize>) {
        let Kind::Completion(completing) = menu.kind else {
            return;
        };
        let Some(item) = completing.items.get(row.unwrap_or(menu.picked)) else {
            return;
        };
        let Some(editor) = self.tabs.shown() else {
            return;
        };
        let cursor = editor.cursor();
        if editor.buffer().path() != completing.file || cursor.line != completing.line {
            return;
        }
        // Позиции сервера - в единицах UTF-16. Правки в других местах (импорт класса) идут
        // с конца файла к началу: место каждой следующей ими не сдвигается, а заменяемое слово
        // сдвигается правками перед ним.
        let chars = |at: Cursor| lsp::cursor(editor.buffer(), at.line, at.column);
        let from = (item.from).map(|units| {
            chars(Cursor {
                line: cursor.line,
                column: units,
            })
            .column
        });
        let at = |cursor: Cursor| (cursor.line, cursor.column);
        let mut edits: Vec<(Cursor, Cursor, String)> = (item.edits.iter())
            .map(|(start, end, text)| (chars(*start), chars(*end), text.clone()))
            .collect();
        edits.sort_by_key(|(start, stop, _)| std::cmp::Reverse((at(*start), at(*stop))));
        let mut word = Cursor {
            line: cursor.line,
            column: from.unwrap_or(completing.start).min(cursor.column),
        };
        // Переменная PHP вставляется со знаком `$`, который уже набран перед словом.
        let typed = editor.buffer().line(word.line, 0..word.column);
        if from.is_none() && item.text.starts_with('$') && typed.ends_with('$') {
            word.column -= 1;
        }
        // Вариант заменяет слово целиком: и набранное начало, и хвост справа от курсора.
        let line = editor
            .buffer()
            .line(cursor.line, 0..editor.buffer().line_len(cursor.line));
        let end = Cursor {
            line: cursor.line,
            column: word_end(&line, cursor.column),
        };
        let touches = |(start, stop, _): &(Cursor, Cursor, String)| {
            at(*start) < at(end) && at(*stop) > at(word)
        };
        if edits.iter().any(touches) {
            return self.show_notice(t(Text::CompletionClash).into());
        }
        let text = match item.keyword {
            true => format!("{} ", item.text),
            false => item.text.clone(),
        };
        let mut all = edits.clone();
        all.push((word, end, text.clone()));
        all.sort_by_key(|(start, stop, _)| std::cmp::Reverse((at(*start), at(*stop))));
        // Слово сдвигают правки перед ним; правка за курсором его не сдвигает, даже вставка
        // прямо у курсора.
        for edit in &edits {
            if at(edit.1) <= at(word) {
                word = crate::lang::completion::moved(word, edit);
            }
        }
        // Отвергнутая правка (вопрос о файле, экран настроек) курсор не двигает.
        if !self.apply(Command::Replace(all), ScrollAfter::Stay) {
            return;
        }
        let at = |offset| shifted(word, &text[..crate::search::fuzzy::byte(&text, offset)]);
        let (from, to) = item.caret.unwrap_or((text.chars().count(), 0));
        self.apply_silently(place(at(from), false), ScrollAfter::Reveal);
        if to > from {
            self.apply_silently(place(at(to), true), ScrollAfter::Stay);
        }
        self.redraw();
    }
}
