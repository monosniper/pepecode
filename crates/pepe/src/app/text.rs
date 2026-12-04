//! Текст вкладки после изменения: разбор для предпросмотра и подсветки, языковой сервер,
//! проверка, и сведение цветов грамматики и семантических токенов.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    App, Event,
    view::{self, ViewKind},
};
use crate::syntax::{self, Request};

impl App {
    /// Текст вкладки `index` новый (открыт, изменён, перечитан): он уходит в предпросмотр,
    /// потоку подсветки (цвета приходят событием `Colored`; файл выключенного языка и файл
    /// больше порога остаются без цветов), языковому серверу и на проверку.
    pub(super) fn text_changed(&mut self, index: usize) {
        if !ViewKind::of(self.tabs[index].buffer().path()).edits_text() {
            return;
        }
        self.ask_preview();
        self.highlight(index);
        self.tell_server(index);
        self.check_soon(index);
    }

    /// Предпросмотр справа (Markdown, таблица) показанной вкладки разбирается в фоне, если он
    /// включён и для нынешнего текста ещё не спрошен. Скрытые вкладки ждут показа.
    pub(super) fn ask_preview(&mut self) {
        let Some(buffer) = (self.tabs.get(self.active)).map(pepe_core::Editor::buffer) else {
            return;
        };
        let path = buffer.path();
        if !self.preview_shown || !crate::preview::has(path) || !ViewKind::of(path).edits_text() {
            return;
        }
        let parsed = self.parsed.entry(path.to_owned()).or_default();
        if parsed.preview_asked == Some(buffer.revision()) {
            return;
        }
        parsed.preview_asked = Some(buffer.revision());
        let proxy = self.proxy.map(|(path, ready)| Event::Preview(path, ready));
        let queue = self
            .preview_queue
            .get_or_insert_with(|| crate::preview::worker(proxy));
        let _ = queue.send(buffer.snapshot());
    }

    /// Предпросмотр файла `path` разобран.
    pub(super) fn previewed(&mut self, path: PathBuf, ready: crate::preview::Preview) {
        if self.tab_of(&path).is_some() {
            self.parsed.entry(path).or_default().preview = Some(ready);
        }
        self.redraw();
    }

    /// Текст вкладки `index` уходит потоку подсветки; без языка снимается всё полученное
    /// разбором.
    fn highlight(&mut self, index: usize) {
        let buffer = self.tabs[index].buffer();
        let Some(language) = self.language(index) else {
            let had = (self.parsed.get_mut(buffer.path())).is_some_and(view::Parsed::forget_syntax);
            if had && index == self.active {
                self.redraw();
            }
            return;
        };
        let text = buffer.snapshot();
        let sent = (self.syntax.as_ref()).map(|syntax| syntax.send(Request { language, text }));
        if sent.is_some_and(|sent| sent.is_err()) {
            // Поток завершён паникой: она уже в логе. Новые просьбы не шлются, а прежние цвета
            // и знаки снимаются: без него они разошлись бы с текстом.
            self.syntax = None;
            self.parsed.values_mut().for_each(|parsed| {
                parsed.forget_syntax();
            });
            self.say("поток подсветки синтаксиса остановился: подробности в логе".into());
        }
    }

    /// Цвета подсветки файла `path`. Ответ для текста, уже изменённого, тоже применяется: он
    /// ближе к тексту, чем прежние цвета, а за ним идёт ответ для нынешнего.
    pub(super) fn colored(&mut self, path: PathBuf, colored: Result<syntax::Parsed, String>) {
        // Вкладку закрыли, язык выключили или файл перерос порог, пока текст разбирался.
        let Some(index) = self
            .tab_of(&path)
            .filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        match colored {
            Ok(syntax::Parsed {
                colors,
                folds,
                contracts,
                heirs,
            }) => {
                let parsed = self.parsed.entry(path.clone()).or_default();
                parsed.heirs = heirs;
                parsed.foldable = Arc::new(folds);
                parsed.contracts = Arc::new(contracts);
                parsed.plain = Some(Arc::new(colors));
                self.resolve(&path);
                self.retint(&path, index);
            }
            Err(error) => self.say(error),
        }
    }

    /// Семантические токены файла `file` в состоянии текста `revision` пришли от сервера.
    pub(super) fn tokens_arrived(
        &mut self,
        file: PathBuf,
        revision: u64,
        tokens: Vec<crate::semantic::Token>,
    ) {
        let Some(index) = (self.tab_of(&file)).filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        let lines = self.tabs[index].buffer().line_count();
        self.parsed.entry(file.clone()).or_default().tokens = Some(view::Tokens {
            revision,
            lines,
            tokens,
        });
        self.retint(&file, index);
    }

    /// Цвета вкладки `index`: подсветка грамматики, а поверх неё семантические токены. Пока
    /// ответ о новом тексте не пришёл, остаются прежние токены, если строк столько же: иначе
    /// цвета сервера мигали бы на каждую букву.
    pub(super) fn retint(&mut self, path: &Path, index: usize) {
        let Some(parsed) = self.parsed.get_mut(path) else {
            return;
        };
        let Some(plain) = &parsed.plain else {
            return;
        };
        let buffer = self.tabs[index].buffer();
        let fresh = (parsed.tokens.as_ref()).filter(|known| {
            known.revision == buffer.revision() || known.lines == buffer.line_count()
        });
        let colors = match fresh {
            Some(known) => Arc::new(crate::semantic::overlay(plain, &known.tokens, |line| {
                buffer.line(line, 0..buffer.line_len(line))
            })),
            None => Arc::clone(plain),
        };
        parsed.colors = Some(Arc::clone(&colors));
        if index == self.active {
            self.redraw();
        }
    }
}
