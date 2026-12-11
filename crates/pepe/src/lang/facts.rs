//! Известное о тексте: копии открытых текстов и сдвиг вслед за их правками, разбор у потока
//! подсветки и его итоги, токены, подсказки в коде, докблоки, предпросмотр, масштаб картинки
//! предпросмотра. Текст вкладки вне копий приносит маршрутизатор аргументом.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Buffer, Change, Inlay};

use crate::{
    app::{Cx, Fx},
    chrome::notice::msg::NoticeMsg,
    editor::texts::msg::{Doc, Held, TextsState},
    lang::{
        Lang, LangMsg,
        semantic_tokens::Token,
        syntax::{self, Language, ParseResult, Request},
        text_analysis::{TextFacts, Tokens},
    },
    paint::{DocBlock, Zoom},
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

impl Lang {
    /// Копия открытого текста: разбор, проверка.
    pub(super) fn taken(&mut self, doc: &Doc, cx: &Cx, fx: &mut Fx<Self>) {
        self.docs.insert(doc.path.clone(), Held::new(doc.clone()));
        self.changed(&doc.path, cx, fx);
    }

    /// Текст сменился: копия - новая (разрыв или новый путь - с нуля), известное едет за
    /// правками `changes`, разбор и проверка - заново.
    pub(super) fn edited(&mut self, doc: &Doc, changes: &[Change], cx: &Cx, fx: &mut Fx<Self>) {
        match self.docs.get_mut(&doc.path) {
            Some(held) => held.edited(doc, changes),
            None => {
                self.docs.insert(doc.path.clone(), Held::new(doc.clone()));
            }
        }
        self.changed(&doc.path, cx, fx);
    }

    /// Повтор после сброса: копии сверяются с открытыми текстами - закрытые забыты, новые
    /// взяты, другой номер - разрыв.
    pub(super) fn resynced(&mut self, state: &TextsState, cx: &Cx, fx: &mut Fx<Self>) {
        let gone: Vec<PathBuf> = (self.docs.keys())
            .filter(|path| !state.has(path))
            .cloned()
            .collect();
        for path in gone {
            self.problems_closed(&path);
            self.forget_file(&path);
            fx.redraw();
        }
        for doc in state.docs.iter() {
            match self.docs.get(&doc.path) {
                None => self.taken(doc, cx, fx),
                Some(held) if held.doc.revision != doc.revision => self.edited(doc, &[], cx, fx),
                Some(_) => {
                    self.docs
                        .entry(doc.path.clone())
                        .and_modify(|held| held.mark(doc.dirty));
                }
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
    /// подсветки, проверка - когда набор затихнет.
    fn changed(&mut self, path: &Path, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(held) = self
            .docs
            .get(path)
            .filter(|_| ViewKind::of(path).edits_text())
        else {
            return;
        };
        let known = self.text_facts.entry(path.to_owned()).or_default();
        let inlays = !known.inlays.list.is_empty();
        let moves = known.follow(held);
        let supported = held.doc.supported;
        let problems = (self.problems.served.values()).any(|files| files.contains_key(path))
            || self.checks.checked.contains_key(path);
        if problems && !moves.is_empty() {
            let path = path.to_owned();
            // мост: Т10
            fx.legacy("замечания едут", move |app| {
                app.follow_problems(&path, &moves)
            });
        }
        if inlays {
            let path = path.to_owned();
            // мост: Т9в
            fx.legacy("подсказки в коде едут", move |app| {
                if let Some(index) = app.parts.panes.index_of(&path) {
                    app.show_inlays(index);
                }
            });
        }
        self.highlight(path, fx);
        if supported {
            self.check_soon(&cx.settings.checks, path, cx.now);
        }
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
        let lost = LangMsg::Highlighted(path.clone(), revision, stopped);
        let job = move || LangMsg::Highlighted(path, revision, syntax::highlight(&request));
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

    /// О подсказках строк `seen` текста `revision` файла `file` уже спросили.
    pub(crate) fn inlays_covered(
        &self,
        file: &std::path::Path,
        revision: u64,
        seen: &Range<usize>,
    ) -> bool {
        (self.text_facts(file)).is_some_and(|known| {
            (known.inlays.asked.as_ref()).is_some_and(|(at, lines)| {
                *at == revision && lines.start <= seen.start && seen.end <= lines.end
            })
        })
    }

    /// О подсказках строк `lines` текста `revision` файла `file` спросили сервер.
    pub(crate) fn inlays_asked(&mut self, file: PathBuf, revision: u64, lines: Range<usize>) {
        self.text_facts_entry(file).inlays.asked = Some((revision, lines));
    }

    /// Подсказки строк `lines` файла `file`: прежние в них заменяются пришедшими `fresh`.
    pub(crate) fn inlays_arrived(
        &mut self,
        file: PathBuf,
        lines: &Range<usize>,
        fresh: Vec<Inlay>,
    ) {
        let list = &mut self.text_facts_entry(file).inlays.list;
        list.retain(|inlay| !lines.contains(&inlay.at.line));
        list.extend(
            fresh
                .into_iter()
                .filter(|inlay| lines.contains(&inlay.at.line)),
        );
        list.sort_by_key(|inlay| inlay.at);
    }

    /// Перед кадром: докблоки текста `buffer` найдены по нему, `room` - ширина области и
    /// масштаб, `zoom` - размер кода. Блоки, высоты которых пора посчитать, и `true` - первая
    /// раскладка после открытия; `None` - считать нечего.
    pub(crate) fn lay_docs(
        &mut self,
        buffer: &Buffer,
        room: (usize, f32),
        zoom: u32,
    ) -> Option<(bool, Arc<Vec<DocBlock>>)> {
        let revision = buffer.revision();
        let docs = &mut self.text_facts_entry(buffer.path().to_owned()).docs;
        if docs.revision != Some(revision) {
            docs.blocks = Arc::new(crate::lang::docs::blocks(buffer));
            docs.revision = Some(revision);
        }
        docs.room = Some(room);
        let key = (room.0, room.1.to_bits(), zoom, revision);
        if docs.raw || (docs.started && docs.laid == Some(key)) {
            return None;
        }
        let start = !std::mem::replace(&mut docs.started, true);
        docs.laid = Some(key);

        Some((start, docs.blocks.clone()))
    }

    /// Щелчок по докблоку с первой строкой `line` файла `path`: блок и место прошлого кадра
    /// (ширина, масштаб); файл больше не весь текстом.
    pub(crate) fn toggle_doc(
        &mut self,
        path: &std::path::Path,
        line: usize,
    ) -> Option<(DocBlock, (usize, f32))> {
        let docs = &mut self.text_facts.get_mut(path)?.docs;
        let block = docs
            .blocks
            .iter()
            .find(|block| block.head == line)
            .cloned()?;
        let room = docs.room?;
        // Высоты остальных блоков не пересчитаны.
        (docs.raw, docs.started, docs.laid) = (false, true, None);

        Some((block, room))
    }

    /// Докблоки файла `path` - исходным текстом при `raw`, иначе оформленными; блоки файла.
    pub(crate) fn docs_raw(
        &mut self,
        path: &std::path::Path,
        raw: bool,
    ) -> Option<Arc<Vec<DocBlock>>> {
        let docs = &mut self.text_facts.get_mut(path)?.docs;
        (docs.raw, docs.started, docs.laid) = (raw, false, None);

        Some(docs.blocks.clone())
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
    use pepe_core::Cursor;

    #[test]
    fn preview_is_asked_once_per_text() {
        let (mut app, _events) = with_tab("a.md", "# a");
        assert_eq!(
            app.parts
                .lang
                .ask_preview(app.parts.texts[&app.parts.panes[0]].buffer()),
            PreviewAsk::Parse
        );
        assert_eq!(
            app.parts
                .lang
                .ask_preview(app.parts.texts[&app.parts.panes[0]].buffer()),
            PreviewAsk::Asked
        );
    }

    #[test]
    fn arrived_inlays_replace_only_their_lines_and_stay_sorted() {
        let (mut app, _events) = with_tab("a.rs", "a\nb\nc\n");
        let path = app.parts.panes[0].to_owned();
        let at = |line| Inlay {
            at: Cursor { line, column: 0 },
            label: format!("{line}").into(),
        };
        app.parts
            .lang
            .inlays_arrived(path.clone(), &(0..3), vec![at(2), at(0), at(5)]);
        app.parts.lang.inlays_asked(path.clone(), 1, 0..3);
        assert!(app.parts.lang.inlays_covered(&path, 1, &(1..2)));
        assert!(!app.parts.lang.inlays_covered(&path, 2, &(1..2)));
        app.parts
            .lang
            .inlays_arrived(path.clone(), &(1..3), vec![at(1)]);
        let lines: Vec<usize> = (app.parts.lang.text_facts(&path).unwrap().inlays.list.iter())
            .map(|inlay| inlay.at.line)
            .collect();
        assert_eq!(lines, [0, 1]);
    }
}
