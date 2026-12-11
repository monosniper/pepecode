//! Команды известного о тексте: сдвиг вслед за правками, итоги разбора и предпросмотра,
//! токены, подсказки в коде, докблоки, масштаб картинки предпросмотра. Текст вкладки приносит
//! маршрутизатор аргументом.

use std::{ops::Range, path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Change, Inlay};

use crate::{
    lang::{
        Lang,
        syntax::ParseResult,
        text_analysis::{TextFacts, Tokens},
    },
    paint::{DocBlock, Zoom},
    viewers::preview::{self, Preview},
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
    /// Известное о тексте `buffer` едет вслед за его правками; возвращает сдвиги.
    pub(crate) fn follow(&mut self, buffer: &Buffer) -> Vec<Change> {
        self.text_facts_entry(buffer.path().to_owned())
            .follow(buffer)
    }

    /// Полученное разбором файла `path` снимается; `true` - было что снять.
    pub(crate) fn forget_syntax(&mut self, path: &std::path::Path) -> bool {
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

    /// Разбор текста `revision` файла `buffer` готов: сворачиваемое, контракты и цвета
    /// догоняют нынешний текст.
    pub(crate) fn colored(&mut self, buffer: &Buffer, revision: u64, parsed: ParseResult) {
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
        .caught_up(revision, buffer);
        let known = self.text_facts_entry(buffer.path().to_owned());
        (known.foldable, known.contracts) = (fresh.foldable, fresh.contracts);
        (known.plain, known.plain_at) = (Some(Arc::new(colors)), revision);
    }

    /// Семантические токены файла `path` от сервера.
    pub(crate) fn tokens_arrived(&mut self, path: PathBuf, tokens: Tokens) {
        self.text_facts_entry(path).tokens = Some(tokens);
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
