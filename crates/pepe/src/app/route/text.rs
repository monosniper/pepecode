//! Маршрутизация к разбору текста: подсветка, известное о тексте, дополнение.

use std::path::PathBuf;

use lsp_types::CompletionResponse;
use pepe_core::{Command, Cursor};
use winit::keyboard::Key;

use crate::{
    app::{App, command},
    chrome::menu::{Kind, Menu},
    editor::commands::ScrollAfter,
    lang::{
        completion::{
            Completing, Item, Pick, TypedPrefix,
            insert::{Insertion, insertion},
            narrow, place,
            server::items,
            shifted, trigger,
        },
        facts::PreviewAsk,
        syntax,
        syntax::{Language, Request},
        text_analysis::{Tokens, highlighter, piece_colorer},
    },
    text::{Text, t},
    viewers::ViewKind,
};

impl App {
    /// Поставлены грамматики: поток подсветки начинается заново (прежний помнит грамматики,
    /// которых не было), вкладки подсвечиваются снова.
    pub(crate) fn restart_highlighting(&mut self) {
        (self.parts.lang).restart_parsing(highlighter(&self.proxy), piece_colorer(&self.proxy));
        for index in 0..self.parts.panes.len() {
            self.highlight(index);
        }
    }

    /// Язык, которым подсвечивается вкладка `index`: он включён в настройках, а файл не больше
    /// порога.
    pub(crate) fn language(&self, index: usize) -> Option<Language> {
        let buffer = self.parts.texts[&self.parts.panes[index]].buffer();
        let language = Language::of(buffer.path())
            .filter(|language| self.parts.chrome.settings().languages[language.module()]);

        language.filter(|language| buffer.len_bytes() <= language.limit())
    }

    /// Текст вкладки `index` новый (открыт, изменён, перечитан): он уходит в предпросмотр,
    /// потоку подсветки (цвета приходят событием `Highlighted`; файл выключенного языка и файл
    /// больше порога остаются без цветов), языковому серверу и на проверку.
    pub(crate) fn text_changed(&mut self, index: usize) {
        if !ViewKind::of(self.parts.texts[&self.parts.panes[index]].buffer().path()).edits_text() {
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
        let buffer = self.parts.texts[&self.parts.panes[index]].buffer();
        let path = buffer.path().to_owned();
        let moves = self.parts.lang.follow(buffer);
        self.follow_problems(&path, &moves);
        self.show_inlays(index);
    }

    /// Предпросмотр справа (Markdown, таблица, SVG) показанной вкладки разбирается в фоне, если он
    /// включён и для нынешнего текста ещё не спрошен; у файла крупнее порога - надпись.
    /// Скрытые вкладки ждут показа.
    pub(crate) fn ask_preview(&mut self) {
        let Some(buffer) = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .map(pepe_core::Editor::buffer)
        else {
            return;
        };
        let path = buffer.path();
        if !self.parts.viewers.preview_shown()
            || !crate::viewers::preview::has(path)
            || !ViewKind::of(path).edits_text()
        {
            return;
        }
        match self.parts.lang.ask_preview(buffer) {
            PreviewAsk::Asked => {}
            PreviewAsk::TooLarge => self.redraw(),
            PreviewAsk::Parse => self
                .parts
                .viewers
                .parse_preview(&self.proxy, buffer.snapshot()),
        }
    }

    /// Предпросмотр файла `path` разобран.
    pub(crate) fn previewed(&mut self, path: PathBuf, ready: crate::viewers::preview::Preview) {
        if self.parts.panes.index_of(&path).is_some() {
            self.parts.lang.previewed(path, ready);
        }
        self.redraw();
    }

    /// Текст вкладки `index` уходит потоку подсветки; без языка снимается всё полученное
    /// разбором.
    pub(crate) fn highlight(&mut self, index: usize) {
        let buffer = self.parts.texts[&self.parts.panes[index]].buffer();
        let Some(language) = self.language(index) else {
            let had = self.parts.lang.forget_syntax(buffer.path());
            if had && index == self.parts.panes.active() {
                self.redraw();
            }
            return;
        };
        let text = buffer.snapshot();
        if !self.parts.lang.parse(Request { language, text }) {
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
            .parts
            .panes
            .index_of(&path)
            .filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        match colored {
            Ok(parsed) => {
                self.parts.lang.colored(
                    self.parts.texts[&self.parts.panes[index]].buffer(),
                    revision,
                    parsed,
                );
                self.follow_text(index);
                if index == self.parts.panes.active() {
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
            (self.parts.panes.index_of(&file)).filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        let lines = self.parts.texts[&self.parts.panes[index]]
            .buffer()
            .line_count();
        let tokens = Tokens {
            revision,
            lines,
            tokens: tokens.into(),
        };
        self.parts.lang.tokens_arrived(file, tokens);
        self.follow_text(index);
        if index == self.parts.panes.active() {
            self.redraw();
        }
    }
}

impl App {
    /// Набран текст или стёрт символ: список дополнения открывается, сужается или закрывается,
    /// а языковому серверу уходит вопрос о вариантах. `typed` - набранный текст.
    pub(crate) fn complete(&mut self, typed: Option<&str>) {
        // В предпросмотре поиска по проекту список встал бы у курсора основного редактора.
        if self.parts.prompt.grepping() {
            return self.close_completion();
        }
        let open = self
            .parts
            .chrome
            .menu()
            .is_some_and(|menu| menu.completing());
        let Some(editor) = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .filter(|editor| editor.selection().is_none() && editor.buffer().is_supported())
        else {
            return self.close_completion();
        };
        let cursor = editor.cursor();
        let typing = TypedPrefix::of(editor);
        let (before, prefix) = (&typing.before, &typing.prefix);
        let dot =
            self.language(self.parts.panes.active()) != Some(crate::lang::syntax::Language::Php);
        let triggered = typed.is_some_and(|typed| trigger(before, typed, dot));
        // Ввод без слова перед курсором и без знака обращения к члену список закрывает.
        if prefix.is_empty() && !triggered || typed.is_none() && !open {
            return self.close_completion();
        }
        let file = editor.buffer().path().to_owned();
        let asked = self.ask_completion();
        // Пока ответа нет, открытый список сужается по набранному; без сервера варианты -
        // слова файла.
        let mut items = self.parts.chrome.take_completion_items(&file, cursor.line);
        if !asked {
            items = (self.parts.lang).near_words(
                &self.parts.texts[&self.parts.panes[self.parts.panes.active()]],
                prefix,
            );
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
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return;
        };
        // Ответ о тексте, который с тех пор правили, устарел: на новый текст уже спросили.
        if editor.buffer().path() != file || editor.buffer().revision() != revision {
            return;
        }
        // Открытое за это время меню другого вида ответ не затирает.
        if self
            .parts
            .chrome
            .menu()
            .is_some_and(|menu| !menu.completing())
        {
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
        let editor = &self.parts.texts[&self.parts.panes[self.parts.panes.active()]];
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
        let found = self.parts.lang.phrases(
            (
                &self.parts.texts.ordered(self.parts.panes.tabs()),
                self.parts.panes.active(),
            ),
            key,
            &before,
            &prefix,
        );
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
        let menu = Menu::completion(at, completing, &self.parts.chrome.settings().theme);
        self.show_menu(menu);
    }

    pub(crate) fn close_completion(&mut self) {
        if self.parts.chrome.menu().is_some_and(Menu::completing) {
            self.close_menu();
        }
    }

    /// Клавиша при открытом списке дополнения; `plain` - без Ctrl, Alt и Super. `false` -
    /// клавиша идёт в текст как обычно: буква слова и Backspace оставляют список открытым,
    /// и он сужается по набранному, остальные его закрывают.
    pub(crate) fn completion_key(&mut self, key: &Key, plain: bool) -> bool {
        let step = command!(self.chrome, |chrome, _| chrome.completion_key(key, plain)).flatten();
        match step {
            Some(Pick::Step(_)) => self.redraw(),
            Some(Pick::Insert) => self.choose_menu(None, false),
            Some(Pick::Drop | Pick::Close) => self.close_menu(),
            Some(Pick::Keep | Pick::Narrow) | None => {}
        }

        !matches!(step, None | Some(Pick::Narrow | Pick::Close))
    }

    /// Вставляет вариант из строки `row` списка, а без неё - выбранный.
    pub(crate) fn insert_completion(&mut self, menu: Menu, row: Option<usize>) {
        let Kind::Completion(completing) = menu.kind else {
            return;
        };
        let Some(item) = completing.items.get(row.unwrap_or(menu.picked)) else {
            return;
        };
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return;
        };
        let Some(insertion) = insertion(editor, &completing, item) else {
            return;
        };
        let Ok(Insertion { all, word, text }) = insertion else {
            return self.show_notice(t(Text::CompletionClash).into());
        };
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
