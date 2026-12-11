//! Известное о тексте для подсказок: докблоки и их вид, подсказки в коде и о каких строках
//! спрошено; подсказки в коде едут вслед за правками до нового ответа.

use std::{ops::Range, path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Inlay};

use crate::{
    editor::texts::msg::Held,
    lang::{
        hints::{Hints, docs::Docs, inlays::Inlays},
        syntax::follow,
    },
    paint::DocBlock,
};

/// Что известно о тексте файла для подсказок.
#[derive(Debug, Default)]
pub(crate) struct Known {
    /// Докблоки файла чужой библиотеки и их вид.
    pub(crate) docs: Docs,
    /// Подсказки в коде от сервера.
    pub(crate) inlays: Inlays,
    /// Номер текста, к которому относятся места подсказок в коде; `None` - текста ещё не было.
    at: Option<u64>,
}

impl Known {
    /// Подсказки в коде едут вслед за правками копии `held`: место внутри заменённого
    /// встаёт в конец вставленного.
    pub(crate) fn follow(&mut self, held: &Held) {
        let moves = follow::since(&mut self.at, held);
        if moves.is_empty() {
            return;
        }
        self.inlays.list.retain_mut(|inlay| {
            let ((line, column), kept) =
                follow::moved((inlay.at.line, inlay.at.column), &moves, |at| at.chars);
            inlay.at = pepe_core::Cursor { line, column };

            kept
        });
    }
}

impl Hints {
    /// Что известно о тексте файла `path`.
    pub(crate) fn known(&self, path: &std::path::Path) -> Option<&Known> {
        self.known.get(path)
    }

    /// Запись о тексте файла `path`; записи нет - она заводится.
    fn known_entry(&mut self, path: PathBuf) -> &mut Known {
        self.known.entry(path).or_default()
    }

    /// Подсказки в коде включены или выключены: известные забываются.
    pub(crate) fn forget_inlays(&mut self) {
        for known in self.known.values_mut() {
            known.inlays = Inlays::default();
        }
    }

    /// О подсказках строк `seen` текста `revision` файла `file` уже спросили.
    pub(crate) fn inlays_covered(
        &self,
        file: &std::path::Path,
        revision: u64,
        seen: &Range<usize>,
    ) -> bool {
        (self.known(file)).is_some_and(|known| {
            (known.inlays.asked.as_ref()).is_some_and(|(at, lines)| {
                *at == revision && lines.start <= seen.start && seen.end <= lines.end
            })
        })
    }

    /// О подсказках строк `lines` текста `revision` файла `file` спросили сервер.
    pub(crate) fn inlays_asked(&mut self, file: PathBuf, revision: u64, lines: Range<usize>) {
        self.known_entry(file).inlays.asked = Some((revision, lines));
    }

    /// Подсказки строк `lines` файла `file`: прежние в них заменяются пришедшими `fresh`.
    pub(crate) fn inlays_arrived(
        &mut self,
        file: PathBuf,
        lines: &Range<usize>,
        fresh: Vec<Inlay>,
    ) {
        let list = &mut self.known_entry(file).inlays.list;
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
        let docs = &mut self.known_entry(buffer.path().to_owned()).docs;
        if docs.revision != Some(revision) {
            docs.blocks = Arc::new(crate::lang::hints::docs::blocks(buffer));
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
        let docs = &mut self.known.get_mut(path)?.docs;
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
        let docs = &mut self.known.get_mut(path)?.docs;
        (docs.raw, docs.started, docs.laid) = (raw, false, None);

        Some(docs.blocks.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::with_tab;
    use pepe_core::Cursor;

    #[test]
    fn arrived_inlays_replace_only_their_lines_and_stay_sorted() {
        let (mut app, _events) = with_tab("a.rs", "a\nb\nc\n");
        let path = app.parts.panes[0].to_owned();
        let at = |line| Inlay {
            at: Cursor { line, column: 0 },
            label: format!("{line}").into(),
        };
        app.parts
            .hints
            .inlays_arrived(path.clone(), &(0..3), vec![at(2), at(0), at(5)]);
        app.parts.hints.inlays_asked(path.clone(), 1, 0..3);
        assert!(app.parts.hints.inlays_covered(&path, 1, &(1..2)));
        assert!(!app.parts.hints.inlays_covered(&path, 2, &(1..2)));
        app.parts
            .hints
            .inlays_arrived(path.clone(), &(1..3), vec![at(1)]);
        let lines: Vec<usize> = (app.parts.hints.known(&path).unwrap().inlays.list.iter())
            .map(|inlay| inlay.at.line)
            .collect();
        assert_eq!(lines, [0, 1]);
    }
}
