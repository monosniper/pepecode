//! Известное о тексте: копии открытых текстов и сдвиг вслед за их правками, разбор у потока
//! подсветки и его итоги, токены, предпросмотр, масштаб картинки предпросмотра. Текст вкладки
//! вне копий приносит маршрутизатор аргументом.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Buffer, Change};

use crate::{
    app::Fx,
    chrome::notice::msg::NoticeMsg,
    editor::texts::msg::{Doc, Held, TextsState},
    lang::{
        parse::{
            Parse,
            msg::ParseMsg,
            semantic_tokens::Token,
            text_analysis::{TextFacts, Tokens},
        },
        syntax::{self, Language, ParseResult, Request, follow},
    },
    paint::Zoom,
    text::{Text, t},
    viewers::{
        ViewKind,
        preview::{self, Preview},
    },
};

/// Что делать с предпросмотром нового текста.
#[derive(Debug, PartialEq)]
pub(crate) enum PreviewAsk {
    /// О нём уже спросили.
    Asked,
    /// Файл крупнее порога: вместо предпросмотра - надпись.
    TooLarge,
    /// Текст уходит на разбор.
    Parse,
}

impl Parse {
    /// Копия открытого текста: разбор.
    pub(super) fn taken(&mut self, doc: &Doc, fx: &mut Fx<Self>) {
        self.docs.insert(doc.path.clone(), Held::new(doc.clone()));
        self.changed(&doc.path, fx);
    }

    /// Текст сменился: копия - новая (разрыв или новый путь - с нуля), известное едет за
    /// правками `changes`, разбор - заново.
    pub(super) fn edited(&mut self, doc: &Doc, changes: &[Change], fx: &mut Fx<Self>) {
        follow::keep(&mut self.docs, doc, changes);
        self.changed(&doc.path, fx);
    }

    /// Повтор после сброса: копии сверяются с открытыми текстами - закрытые забыты, новые
    /// взяты, другой номер - разрыв.
    pub(super) fn resynced(&mut self, state: &TextsState, fx: &mut Fx<Self>) {
        let (gone, fresh) = follow::resync(&self.docs, state);
        for path in gone {
            self.forget_file(&path);
            fx.redraw();
        }
        for (doc, new) in fresh {
            match new {
                true => self.taken(doc, fx),
                false => self.edited(doc, &[], fx),
            }
        }
    }

    /// Включённые языки сменились: язык копий заново, разбор - тоже.
    pub(super) fn relanguage(&mut self, languages: &[bool], fx: &mut Fx<Self>) {
        let paths: Vec<PathBuf> = self.docs.keys().cloned().collect();
        for held in self.docs.values_mut() {
            held.doc.language = Language::of(&held.doc.path)
                .filter(|language| languages.get(language.module()).copied() == Some(true));
        }
        for path in paths {
            self.highlight(&path, fx);
        }
    }

    /// Текст копии `path` сменился: известное о нём едет за правками, текст - потоку
    /// подсветки.
    fn changed(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let Some(held) = self
            .docs
            .get(path)
            .filter(|_| ViewKind::of(path).edits_text())
        else {
            return;
        };
        self.text_facts
            .entry(path.to_owned())
            .or_default()
            .follow(held);
        self.highlight(path, fx);
    }

    /// Текст копии `path` - своему потоку подсветки, если язык есть, текст не больше его
    /// порога, а поток не разбирает этот файл (тогда - после ответа); без языка полученное
    /// разбором снимается.
    pub(super) fn highlight(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let Some(held) = self.docs.get(path) else {
            return;
        };
        let Some(language) = held.doc.parsed_as() else {
            self.asked.remove(path);
            if self.forget_syntax(path) && self.shows(path) {
                fx.redraw();
            }
            return;
        };
        if self.asked.contains_key(path) {
            return;
        }
        let (revision, path) = (held.doc.revision, path.to_owned());
        let request = Request {
            language,
            text: held.doc.snapshot.clone(),
        };
        self.asked.insert(path.clone(), revision);
        let stopped = Err(t(Text::HighlightStopped).into());
        let lost = ParseMsg::Highlighted(path.clone(), revision, stopped);
        let job = move || ParseMsg::Highlighted(path, revision, syntax::highlight(&request));
        fx.background("подсветка", job, lost);
    }

    /// Цвета текста `revision` файла `path` от потока подсветки: текста нет или язык выключен -
    /// отброшены; копия помнит правки после него - цвета, свёртки и знаки интерфейсов догоняют
    /// нынешний текст; текст с тех пор сменился - разбор заново.
    pub(super) fn colored(
        &mut self,
        path: PathBuf,
        revision: u64,
        colored: Result<ParseResult, String>,
        fx: &mut Fx<Self>,
    ) {
        if self.asked.get(&path) == Some(&revision) {
            self.asked.remove(&path);
        }
        let Some(held) = (self.docs.get(&path)).filter(|held| held.doc.parsed_as().is_some())
        else {
            return;
        };
        let stale = held.doc.revision != revision;
        match colored {
            Ok(parsed) if held.since(revision).is_some() => {
                let ParseResult {
                    colors,
                    folds,
                    contracts,
                } = parsed;
                let fresh = TextFacts {
                    foldable: Arc::new(folds),
                    contracts: Arc::new(contracts),
                    ..TextFacts::default()
                }
                .caught_up(revision, held);
                let known = self.text_facts.entry(path.clone()).or_default();
                (known.foldable, known.contracts) = (fresh.foldable, fresh.contracts);
                (known.plain, known.plain_at) = (Some(Arc::new(colors)), revision);
                known.follow(held);
            }
            Ok(_) => {}
            Err(error) => fx.to(NoticeMsg::Fail(error)),
        }
        if stale {
            self.highlight(&path, fx);
        }
        if self.shows(&path) {
            fx.redraw();
        }
    }

    /// Семантические токены текста `revision` файла `path` от сервера: текста нет или язык
    /// выключен - отброшены; иначе едут за правками до нынешнего текста.
    pub(super) fn tokens(
        &mut self,
        path: PathBuf,
        revision: u64,
        tokens: Vec<Token>,
        fx: &mut Fx<Self>,
    ) {
        let Some(held) = (self.docs.get(&path)).filter(|held| held.doc.parsed_as().is_some())
        else {
            return;
        };
        let tokens = Tokens {
            revision,
            lines: held.doc.snapshot.line_count(),
            tokens: tokens.into(),
        };
        let known = self.text_facts.entry(path.clone()).or_default();
        known.tokens = Some(tokens);
        known.follow(held);
        if self.shows(&path) {
            fx.redraw();
        }
    }

    /// Текст `path` показан в одной из панелей.
    fn shows(&self, path: &Path) -> bool {
        self.shown.0.as_deref() == Some(path) || self.shown.1.as_deref() == Some(path)
    }

    /// Полученное разбором файла `path` снимается; `true` - было что снять.
    fn forget_syntax(&mut self, path: &Path) -> bool {
        (self.text_facts.get_mut(path)).is_some_and(TextFacts::forget_syntax)
    }

    // Т16в: предпросмотр и его масштаб - у `Viewers` (issues И8).
    /// Предпросмотр текста `buffer` спрошен.
    pub(crate) fn ask_preview(&mut self, buffer: &Buffer) -> PreviewAsk {
        let parsed = self.text_facts_entry(buffer.path().to_owned());
        if parsed.preview_asked == Some(buffer.revision()) {
            return PreviewAsk::Asked;
        }
        parsed.preview_asked = Some(buffer.revision());
        if buffer.len_bytes() > preview::LIMIT {
            parsed.preview = Some(preview::too_large());
            return PreviewAsk::TooLarge;
        }

        PreviewAsk::Parse
    }

    /// Предпросмотр файла `path` разобран.
    pub(crate) fn previewed(&mut self, path: PathBuf, ready: Preview) {
        let known = self.text_facts_entry(path);
        known.preview = Some(preview::keep_last(known.preview.as_ref(), ready));
    }

    /// Масштаб картинки предпросмотра файла `path`.
    pub(crate) fn set_zoom(&mut self, path: &std::path::Path, zoom: Option<Zoom>) {
        if let Some(known) = self.text_facts.get_mut(path) {
            known.zoom = zoom;
        }
    }

    #[cfg(test)]
    pub(crate) fn know(&mut self, path: PathBuf) {
        self.text_facts_entry(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::with_tab;

    #[test]
    fn preview_is_asked_once_per_text() {
        let (mut app, _events) = with_tab("a.md", "# a");
        assert_eq!(
            app.parts
                .parse
                .ask_preview(app.parts.texts[&app.parts.panes[0]].buffer()),
            PreviewAsk::Parse
        );
        assert_eq!(
            app.parts
                .parse
                .ask_preview(app.parts.texts[&app.parts.panes[0]].buffer()),
            PreviewAsk::Asked
        );
    }
}
