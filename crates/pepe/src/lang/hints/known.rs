//! Известное о тексте для подсказок: докблоки и их вид, подсказки в коде и о каких строках
//! спрошено; подсказки в коде едут вслед за правками до нового ответа. Вопросы о подсказках в
//! коде видимых строк и ответы на них, раскладка докблоков перед кадром и смена их вида.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use lsp_types::InlayHint;
use pepe_core::{Cursor, Inlay, Snapshot};

use crate::app::{Cx, Fx};
use crate::editor::texts::msg::{Held, Shape, TextsMsg};
use crate::lang::{
    hints::{Asked, Hints, docs::Docs, inlays::Inlays, inlays::inlay},
    syntax::{Language, follow},
};
use crate::lsp::msg::Kind;
use crate::paint::DocBlock;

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
    /// встаёт в конец вставленного. `true` - подсказки были и сдвинулись.
    pub(crate) fn follow(&mut self, held: &Held) -> bool {
        let moves = follow::since(&mut self.at, held);
        if moves.is_empty() || self.inlays.list.is_empty() {
            return false;
        }
        self.inlays.list.retain_mut(|inlay| {
            let ((line, column), kept) =
                follow::moved((inlay.at.line, inlay.at.column), &moves, |at| at.chars);
            inlay.at = pepe_core::Cursor { line, column };

            kept
        });

        true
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

    /// О подсказках строк `seen` текста `revision` файла `file` уже спросили.
    fn inlays_covered(&self, file: &std::path::Path, revision: u64, seen: &Range<usize>) -> bool {
        (self.known(file)).is_some_and(|known| {
            (known.inlays.asked.as_ref()).is_some_and(|(at, lines)| {
                *at == revision && lines.start <= seen.start && seen.end <= lines.end
            })
        })
    }

    /// О подсказках строк `lines` текста `revision` файла `file` спросили сервер.
    fn inlays_asked(&mut self, file: PathBuf, revision: u64, lines: Range<usize>) {
        self.known_entry(file).inlays.asked = Some((revision, lines));
    }

    /// Подсказки строк `lines` файла `file`: прежние в них заменяются пришедшими `fresh`.
    /// `true` - список файла сменился.
    fn inlays_arrived(&mut self, file: PathBuf, lines: &Range<usize>, fresh: Vec<Inlay>) -> bool {
        let list = &mut self.known_entry(file).inlays.list;
        let before = list.clone();
        list.retain(|inlay| !lines.contains(&inlay.at.line));
        list.extend(
            fresh
                .into_iter()
                .filter(|inlay| lines.contains(&inlay.at.line)),
        );
        list.sort_by_key(|inlay| inlay.at);

        *list != before
    }

    /// Докблоки текста `text` файла `path` найдены по нему, `room` - ширина области и масштаб,
    /// `zoom` - размер кода. Блоки, высоты которых пора посчитать, и `true` - первая раскладка
    /// после открытия; `None` - считать нечего.
    fn lay(
        &mut self,
        path: &Path,
        text: &Snapshot,
        room: (usize, f32),
        zoom: u32,
    ) -> Option<(bool, Arc<Vec<DocBlock>>)> {
        let revision = text.revision();
        let docs = &mut self.known_entry(path.to_owned()).docs;
        if docs.revision != Some(revision) {
            docs.blocks = Arc::new(crate::lang::hints::docs::blocks(text));
            docs.revision = Some(revision);
        }
        let key = (room.0, room.1.to_bits(), zoom, revision);
        if docs.raw || (docs.started && docs.laid == Some(key)) {
            return None;
        }
        let start = !std::mem::replace(&mut docs.started, true);
        docs.laid = Some(key);

        Some((start, docs.blocks.clone()))
    }

    /// Щелчок по докблоку с первой строкой `line` файла `path`: блоки файла, если такой блок
    /// есть; файл больше не весь текстом.
    fn toggled(&mut self, path: &Path, line: usize) -> Option<Arc<Vec<DocBlock>>> {
        let docs = &mut self.known.get_mut(path)?.docs;
        docs.blocks.iter().find(|block| block.head == line)?;
        // Высоты остальных блоков не пересчитаны.
        (docs.raw, docs.started, docs.laid) = (false, true, None);

        Some(docs.blocks.clone())
    }

    /// Докблоки файла `path` - исходным текстом при `raw`, иначе оформленными; блоки файла, если
    /// они есть.
    fn raw(&mut self, path: &Path, raw: bool) -> Option<Arc<Vec<DocBlock>>> {
        let docs = &mut self.known.get_mut(path)?.docs;
        if docs.blocks.is_empty() {
            return None;
        }
        (docs.raw, docs.started, docs.laid) = (raw, false, None);

        Some(docs.blocks.clone())
    }
}

impl Hints {
    /// Курсор или видимые строки сменились (C11 шаг 16): подсказки в коде включены - о видимых
    /// строках показанного текста и текста другой панели с запасом в страницу, если о них для
    /// нынешнего текста не спрошено и вопрос о файле не ждёт ответа, - вопрос серверам.
    pub(super) fn ask_inlays(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(caret) = self.caret.clone().filter(|_| cx.settings.inlays) else {
            return;
        };
        let shown =
            (self.shown.as_ref() == Some(&caret.path)).then_some((caret.path, caret.visible));
        let other = self.other.clone().zip(caret.other_visible);
        for (path, seen) in shown.into_iter().chain(other) {
            let Some(held) = self.docs.get(&path) else {
                continue;
            };
            let (revision, count) = (held.doc.revision, held.doc.snapshot.line_count());
            let waits = (self.asked.asks()).any(|asked| *asked == Asked::Inlays(path.clone()));
            if waits || self.inlays_covered(&path, revision, &seen) {
                continue;
            }
            let page = seen.len().max(1);
            let lines = seen.start.saturating_sub(page)..(seen.end + page).min(count);
            let kind = (Kind::Inlays(lines.clone()), Cursor { line: 0, column: 0 });
            if self.ask_about(&path, kind, false, fx) {
                self.inlays_asked(path, revision, lines);
            }
        }
    }

    /// Ответ о подсказках строк `lines` текста `revision` файла `file` (C11 шаг 17): о копии
    /// той же ревизии и при включённых подсказках - их подсказки сменяют прежние в этих
    /// строках; список файла сменился - его редактору.
    pub(super) fn inlays_answered(
        &mut self,
        (file, revision, lines): (PathBuf, u64, Range<usize>),
        hints: Vec<InlayHint>,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let Some(held) = self.docs.get(&file) else {
            return;
        };
        if held.doc.revision != revision || !cx.settings.inlays {
            return;
        }
        let text = held.doc.snapshot.clone();
        let fresh = (hints.into_iter())
            .filter_map(|hint| inlay(&text, hint))
            .collect();
        self.inlays_asked(file.clone(), revision, lines.clone());
        if self.inlays_arrived(file.clone(), &lines, fresh) {
            let list = self.known(&file).map(|known| known.inlays.list.clone());
            let list = list.unwrap_or_default();
            fx.to(TextsMsg::Inlays {
                path: file,
                revision,
                list,
            });
        }
    }

    /// Подсказки в коде включены или выключены (C11 шаг 19): известные забыты, редакторы
    /// текстов с подсказками - без них; включённые спросятся на следующем `Caret`.
    pub(super) fn inlays_switched(&mut self, fx: &mut Fx<Self>) {
        for (path, known) in self.known.iter_mut() {
            let shown = !known.inlays.list.is_empty();
            known.inlays = Inlays::default();
            let Some(held) = self.docs.get(path).filter(|_| shown) else {
                continue;
            };
            fx.to(TextsMsg::Inlays {
                path: path.clone(),
                revision: held.doc.revision,
                list: Vec::new(),
            });
        }
    }

    /// Оформляются ли докблоки текста `path`: файл чужой библиотеки на языке с докблоками.
    fn documented(&self, path: &Path, cx: &Cx) -> bool {
        let root = cx.root.as_deref().unwrap_or(Path::new(""));
        let language = (self.docs.get(path)).and_then(|held| held.doc.parsed_as());
        let documented = [
            Language::Php,
            Language::JavaScript,
            Language::TypeScript,
            Language::Tsx,
        ];

        pepe_core::is_outside_project(path, root)
            && language.is_some_and(|language| documented.contains(&language))
    }

    /// Кадр (C11 шаг 21): докблоки показанного текста и текста другой панели найдены по копии;
    /// высоты пора посчитать (ширина области, масштаб или размер кода сменились, текст новый) -
    /// `Texts` раскладывает их; после открытия оформляются все, кроме блока под курсором.
    pub(super) fn lay_docs(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        let (own, other) = cx.geometry.pane;
        let panes = [(self.shown.clone(), Some(own)), (self.other.clone(), other)];
        let zoom = cx.settings.code_zoom().to_bits();
        for (path, pane) in panes {
            eprintln!(
                "DBG lay {:?} {:?} root {:?} docs {:?}",
                path,
                pane.map(|p| p.right() - p.left),
                cx.root,
                path.as_ref().map(|p| self.docs.contains_key(p))
            );
            let (Some(path), Some(pane)) = (path, pane) else {
                continue;
            };
            let Some(held) = self.docs.get(&path).filter(|_| self.documented(&path, cx)) else {
                continue;
            };
            let (text, revision) = (held.doc.snapshot.clone(), held.doc.revision);
            let room = (
                (pane.right() - pane.left) as usize,
                cx.geometry.scale as f32,
            );
            if let Some((start, blocks)) = self.lay(&path, &text, room, zoom) {
                let shape = Shape::Lay { start };
                fx.to(TextsMsg::Blocks {
                    path,
                    revision,
                    blocks,
                    shape,
                });
            }
        }
    }

    /// Щелчок по докблоку показанного текста с первой строкой `line` или его знаку (C11 шаг 23):
    /// блок есть - `Texts` переключает его вид.
    pub(super) fn toggle_doc(&mut self, line: usize, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.clone() else {
            return;
        };
        let Some(revision) = self.docs.get(&path).map(|held| held.doc.revision) else {
            return;
        };
        if let Some(blocks) = self.toggled(&path, line) {
            let shape = Shape::Toggle(line);
            fx.to(TextsMsg::Blocks {
                path,
                revision,
                blocks,
                shape,
            });
        }
    }

    /// Все докблоки показанного текста исходным текстом при `raw`, иначе оформленными (C11 шаг
    /// 24): блоки есть - `Texts` меняет их вид. `true` - кадр нужен.
    pub(super) fn docs_raw(&mut self, raw: bool, fx: &mut Fx<Self>) -> bool {
        let Some(path) = self.shown.clone() else {
            return false;
        };
        let Some(revision) = self.docs.get(&path).map(|held| held.doc.revision) else {
            return false;
        };
        let Some(blocks) = self.raw(&path, raw) else {
            return false;
        };
        let shape = Shape::Raw(raw);
        fx.to(TextsMsg::Blocks {
            path,
            revision,
            blocks,
            shape,
        });

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrived_inlays_replace_only_their_lines_and_stay_sorted() {
        let mut hints = Hints::default();
        let path = PathBuf::from("/p/a.rs");
        let at = |line| Inlay {
            at: Cursor { line, column: 0 },
            label: format!("{line}").into(),
        };
        assert!(hints.inlays_arrived(path.clone(), &(0..3), vec![at(2), at(0), at(5)]));
        hints.inlays_asked(path.clone(), 1, 0..3);
        assert!(hints.inlays_covered(&path, 1, &(1..2)));
        assert!(!hints.inlays_covered(&path, 2, &(1..2)));
        assert!(hints.inlays_arrived(path.clone(), &(1..3), vec![at(1)]));
        assert!(!hints.inlays_arrived(path.clone(), &(1..3), vec![at(1)]));
        let lines: Vec<usize> = (hints.known(&path).unwrap().inlays.list.iter())
            .map(|inlay| inlay.at.line)
            .collect();
        assert_eq!(lines, [0, 1]);
    }
}
