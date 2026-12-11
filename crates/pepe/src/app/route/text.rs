//! Маршрутизация к разбору текста: подсветка, известное о тексте, дополнение.

use crate::chrome::notice::msg::NoticeMsg;
use std::path::PathBuf;

use crate::keymap::msg::Press;
use lsp_types::CompletionResponse;
use pepe_core::{Command, Cursor};

use crate::{
    app::{App, command},
    chrome::popup::menu::{Kind, Menu},
    editor::texts::msg::ScrollAfter,
    frame::derive,
    lang::{
        hints::completion::{
            Completing, Item, Pick, TypedPrefix,
            insert::{Insertion, insertion},
            narrow, place,
            server::items,
            shifted, trigger,
        },
        syntax::Language,
    },
    text::{Text, t},
    viewers::{ViewKind, preview::PreviewAsk},
};

impl App {
    /// Спрашивает у языкового сервера варианты дополнения в месте курсора; ответ приходит
    /// событием `Reply`. Прежний вопрос о дополнении забывается. `false` - сервер не готов
    /// ответить: не запущен или не начал работу. Индексация вопросу не мешает: PHPantom
    /// отвечает и во время полной индексации проекта, а она идёт минутами.
    pub(crate) fn ask_completion(&mut self) -> bool {
        let Some(editor) = self.parts.texts.shown() else {
            return false;
        };
        let Some(language) = crate::frame::derive::language(&self.parts, self.parts.panes.active())
        else {
            return false;
        };
        let kind = crate::lsp::msg::Kind::Complete;
        let question = crate::lsp::msg::Question::at(editor, language, kind, editor.cursor());

        self.parts.lsp.put(question, editor.buffer(), false)
    }
}

impl App {
    /// Предпросмотр справа (Markdown, таблица, SVG) показанной вкладки разбирается в фоне, если он
    /// включён и для нынешнего текста ещё не спрошен; у файла крупнее порога - надпись.
    /// Скрытые вкладки ждут показа.
    pub(crate) fn ask_preview(&mut self) {
        let Some(buffer) = self.parts.texts.shown().map(pepe_core::Editor::buffer) else {
            return;
        };
        let path = buffer.path();
        if !self.parts.viewers.preview_shown()
            || !crate::viewers::preview::has(path)
            || !ViewKind::of(path).edits_text()
        {
            return;
        }
        match self.parts.viewers.ask_preview(buffer) {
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
            self.parts.viewers.previewed(path, ready);
        }
        self.redraw();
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
            .popup
            .menu()
            .is_some_and(|menu| menu.completing());
        let Some(editor) = self
            .parts
            .texts
            .shown()
            .filter(|editor| editor.selection().is_none() && editor.buffer().is_supported())
        else {
            return self.close_completion();
        };
        let cursor = editor.cursor();
        let typing = TypedPrefix::of(editor);
        let (before, prefix) = (&typing.before, &typing.prefix);
        let dot = derive::language(&self.parts, self.parts.panes.active()) != Some(Language::Php);
        let triggered = typed.is_some_and(|typed| trigger(before, typed, dot));
        // Ввод без слова перед курсором и без знака обращения к члену список закрывает.
        if prefix.is_empty() && !triggered || typed.is_none() && !open {
            return self.close_completion();
        }
        let file = editor.buffer().path().to_owned();
        let asked = self.ask_completion();
        // Пока ответа нет, открытый список сужается по набранному; без сервера варианты -
        // слова файла.
        let mut items = self.parts.popup.take_completion_items(&file, cursor.line);
        if !asked {
            items = (self.parts.hints).near_words(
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
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        // Ответ о тексте, который с тех пор правили, устарел: на новый текст уже спросили.
        if editor.buffer().path() != file || editor.buffer().revision() != revision {
            return;
        }
        // Открытое за это время меню другого вида ответ не затирает.
        if self
            .parts
            .popup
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
        let found = self.parts.hints.phrases(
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
        let at = crate::frame::derive::spot(
            &self.parts,
            crate::app::screen(&self.surface),
            &mut self.painter,
            Cursor {
                line,
                column: start,
            },
        );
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
        let menu = Menu::completion(at, completing, &self.parts.config.settings().theme);
        self.within(|parts| &mut parts.popup, |popup, fx| popup.open(menu, fx));
    }

    pub(crate) fn close_completion(&mut self) {
        if self.parts.popup.menu().is_some_and(Menu::completing) {
            self.send(crate::chrome::popup::msg::PopupMsg::Close);
        }
    }

    /// Клавиша при открытом списке дополнения; `plain` - без Ctrl, Alt и Super. `false` -
    /// клавиша идёт в текст как обычно: буква слова и Backspace оставляют список открытым,
    /// и он сужается по набранному, остальные его закрывают.
    pub(crate) fn completion_key(&mut self, press: &Press) -> bool {
        let (act, word, modifier) = (press.act, press.typed(), press.modifier);
        let step = command!(self.popup, |popup, fx| {
            let step = popup.completion_key(act, word, modifier);
            match step {
                Some(Pick::Step(_)) => fx.redraw(),
                Some(Pick::Insert) => popup.choose(None, false, fx),
                Some(Pick::Drop | Pick::Close) => popup.close(true, fx),
                Some(Pick::Keep | Pick::Narrow) | None => {}
            }

            step
        })
        .flatten();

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
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let Some(insertion) = insertion(editor, &completing, item) else {
            return;
        };
        let Ok(Insertion { all, word, text }) = insertion else {
            return self.send(NoticeMsg::Show(t(Text::CompletionClash).into()));
        };
        // Отвергнутая правка (вопрос о файле, экран настроек) курсор не двигает.
        if !self.edit_at(Command::Replace(all), ScrollAfter::Stay) {
            return;
        }
        let at = |offset| shifted(word, &text[..crate::search::fuzzy::byte(&text, offset)]);
        let (from, to) = item.caret.unwrap_or((text.chars().count(), 0));
        self.edit_shown(place(at(from), false), ScrollAfter::Reveal);
        if to > from {
            self.edit_shown(place(at(to), true), ScrollAfter::Stay);
        }
        self.redraw();
    }
}
