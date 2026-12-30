//! Находит докблоки в файлах чужих библиотек PHP, JavaScript и TypeScript и просит `Texts` показать
//! их оформленными. Щелчок по блоку или его значку переключает вид блока, пункт меню - вид всех
//! блоков файла; выбранное сохраняется до конца сеанса. После правки прежние блоки сразу
//! сдвигаются за ней, а сам текст перечитывается в фоне.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Snapshot, TextChange, TextPosition};
use pepe_lib::{
    lang::{docblock::reference_at, docs::blocks, syntax::Language},
    lsp::LocationKind,
};
use pepe_ui::{
    draw::{DocBlock, TextDecorations},
    project_files::is_outside_project,
    text::{UiText, t},
};

use super::{Hints, msg::HintsMsg};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader,
        view::Project,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    nav::msg::NavMsg,
    panes::view::{ShownFiles, current_text, text_area},
    system::is_web_address,
    texts::{
        msg::{DocblockChange, TextsMsg},
        view::{Decorations, Journal, Text},
    },
};

/// Докблоки файла и то, как они показаны.
#[derive(Default)]
pub(super) struct DocblocksState {
    /// Ревизия текста, на местах которой стоят блоки.
    revision: Option<u64>,
    /// Блоки сдвинуты за правкой, а текст после неё ещё перечитывается.
    is_searching: bool,
    blocks: Arc<Vec<DocBlock>>,
    /// Опубликованное оформление с этими же блоками.
    decorations: TextDecorations,
    /// Все блоки файла показаны исходным текстом.
    is_raw: bool,
    /// Блоки уже оформляли после открытия файла или возврата к оформленному виду.
    is_rendered: bool,
    /// Ширина области, масштаб, размер кода и ревизия текста, для которых посчитаны высоты блоков.
    layout_key: Option<(usize, u32, u32, u32, u64)>,
}

impl ComputeView<Decorations> for DocblocksState {
    fn compute_view(
        &self,
        _: &(crate::exec::ComponentId, PathBuf),
        _: &mut TrackingReader,
    ) -> TextDecorations {
        self.decorations.clone()
    }
}

impl DocblocksState {
    fn set_blocks(&mut self, blocks: Arc<Vec<DocBlock>>) {
        self.decorations = TextDecorations {
            docs: Arc::clone(&blocks),
            ..TextDecorations::default()
        };
        self.blocks = blocks;
    }
}

/// Блоки на местах после правок `changes`. Правка внутри блока меняет его длину, а блок, край
/// которого она задела, пропадает.
fn shifted_blocks(blocks: &[DocBlock], changes: &[TextChange]) -> Vec<DocBlock> {
    let shift = |block: &DocBlock| {
        let (mut head, mut last) = (block.head, block.last);
        for change in changes {
            let (start, old_end, new_end) = (change.start, change.old_end, change.new_end);
            if last < start.line {
                continue;
            }
            let is_above = old_end.line < head || old_end.line == head && old_end.chars == 0;
            if !is_above && (start.line < head || old_end.line > last) {
                return None;
            }
            let shifted = |line: usize| line - old_end.line + new_end.line;
            if is_above {
                head = shifted(head);
            }
            last = shifted(last);
        }

        Some(DocBlock {
            head,
            last,
            ..block.clone()
        })
    };

    blocks.iter().filter_map(shift).collect()
}

fn docs_id(path: &Path) -> (crate::exec::ComponentId, PathBuf) {
    (crate::exec::ComponentId::Hints, path.to_owned())
}

impl Hints {
    /// Оформляются ли докблоки текста: файл лежит вне проекта, а в его языке есть докблоки.
    fn renders_docblocks(path: &PathBuf, cx: &Cx<Self>) -> bool {
        let language = cx.read::<Text>(path).and_then(|text| text.served_as());
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();

        is_outside_project(path, &root) && language.is_some_and(Language::has_docblocks)
    }

    /// Находит докблоки показанных текстов: в открытом файле сразу, чтобы он не менял вид на глазах, а
    /// после правки - в фоне. Если сменились текст, ширина области, масштаб, шрифты или размер кода,
    /// просит `Texts` разложить блоки заново. Сразу после открытия файла оформляются все блоки, кроме
    /// того, где стоит курсор.
    pub(super) fn layout_docs(&mut self, cx: &mut Cx<Self>) {
        let shown_files = cx
            .read::<ShownFiles>(&())
            .map(|shown_files| shown_files.paths().cloned().collect::<Vec<_>>());
        for path in shown_files.into_iter().flatten() {
            if !Self::renders_docblocks(&path, cx) {
                if self.docs.get(&docs_id(&path)).is_some() {
                    self.docs.remove(&docs_id(&path), cx);
                }
                continue;
            }
            let (Some(text), Some((_, text_place))) = (
                cx.read::<Text>(&path),
                cx.views().place(&text_area(path.clone())),
            ) else {
                continue;
            };
            let revision = text.revision();
            let snapshot = text.snapshot.clone();
            let scale = cx.style().scale;
            let layout_key = (
                text_place.rect.area().width,
                scale.ui.to_bits(),
                scale.code.to_bits(),
                cx.style().fonts_version,
                revision,
            );
            if self.docs.get(&docs_id(&path)).is_none() {
                self.docs
                    .insert(docs_id(&path), DocblocksState::default(), cx);
            }
            let docs = self.docs.get(&docs_id(&path));
            let has_current_blocks = docs.is_some_and(|docs| docs.revision == Some(revision));
            let is_laid_out = docs.is_some_and(|docs| {
                docs.is_raw || docs.is_rendered && docs.layout_key == Some(layout_key)
            });
            if has_current_blocks && is_laid_out {
                continue;
            }
            let old_revision = docs.and_then(|docs| docs.revision);
            let changes = old_revision
                .and_then(|old_revision| cx.read::<Journal>(&path)?.changes_since(old_revision));
            let Some(docs) = self.docs.get_mut(&docs_id(&path), cx) else {
                continue;
            };
            if !has_current_blocks {
                docs.revision = Some(revision);
                docs.is_searching = changes.is_some();
                match changes {
                    Some(changes) => {
                        let shifted_blocks = shifted_blocks(&docs.blocks, &changes);
                        if shifted_blocks != *docs.blocks {
                            docs.set_blocks(Arc::new(shifted_blocks));
                        }
                        Self::search_docblocks(path.clone(), snapshot, cx);
                    }
                    None => docs.set_blocks(Arc::new(blocks(&snapshot))),
                }
            }
            if is_laid_out {
                continue;
            }
            let is_first_render = !std::mem::replace(&mut docs.is_rendered, true);
            docs.layout_key = Some(layout_key);
            let blocks = Arc::clone(&docs.blocks);
            let change = DocblockChange::Render {
                start: is_first_render,
            };
            cx.send(TextsMsg::Blocks {
                path,
                revision,
                blocks,
                change,
            });
        }
    }

    /// Ищет докблоки правленого текста `path` вне потока окна.
    fn search_docblocks(path: PathBuf, snapshot: Snapshot, cx: &mut Cx<Self>) {
        let revision = snapshot.revision();
        let query = Query::new(WorkQueue::Highlight, move |_| Arc::new(blocks(&snapshot)));
        let query = query.in_slot(RequestSlot::for_file("docblocks", &path));
        cx.query(query, move |answer| {
            HintsMsg::DocblocksFound(path.clone(), revision, answer)
        });
    }

    /// Ставит докблоки, найденные в тексте `revision`. Если их уже показывает сдвиг за правкой или
    /// текст с тех пор правили снова, ничего не меняется.
    pub(super) fn docblocks_found(
        &mut self,
        path: &Path,
        revision: u64,
        answer: Answer<Arc<Vec<DocBlock>>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(blocks) | Answer::Fresh(blocks)) = answer else {
            return;
        };
        let docs = self.docs.get(&docs_id(path));
        let Some(docs) = docs.filter(|docs| docs.revision == Some(revision)) else {
            return;
        };
        let are_same = docs.blocks == blocks;
        let Some(docs) = self.docs.get_mut(&docs_id(path), cx) else {
            return;
        };
        docs.is_searching = false;
        if !are_same {
            docs.set_blocks(blocks);
            docs.layout_key = None;
            self.layout_docs(cx);
        }
    }

    /// Поиск докблоков прерван и ответа не будет: тексты прочтёт заново `layout_docs`.
    pub(super) fn forget_searched_docs(&mut self, cx: &mut Cx<Self>) {
        for id in self.docs.ids() {
            if self.docs.get(&id).is_some_and(|docs| docs.is_searching)
                && let Some(docs) = self.docs.get_mut(&id, cx)
            {
                (docs.is_searching, docs.revision) = (false, None);
            }
        }
    }

    /// Переключает вид докблока, который начинается со строки `line`, и просит `Texts` разложить
    /// блоки заново.
    pub(super) fn toggle_doc(&mut self, path: PathBuf, line: usize, cx: &mut Cx<Self>) {
        let Some(revision) = cx.read::<Text>(&path).map(|text| text.revision()) else {
            return;
        };
        let Some(docs) = self.docs.get_mut(&docs_id(&path), cx) else {
            return;
        };
        if !docs.blocks.iter().any(|block| block.head == line) {
            return;
        }
        // Сброшенный `layout_key` заставит `layout_docs` посчитать высоты остальных блоков.
        (docs.is_raw, docs.is_rendered, docs.layout_key) = (false, true, None);
        let blocks = Arc::clone(&docs.blocks);
        let change = DocblockChange::Toggle(line);
        cx.send(TextsMsg::Blocks {
            path,
            revision,
            blocks,
            change,
        });
        self.layout_docs(cx);
    }

    /// Открывает ссылку докблока, который начинается со строки `line`: адрес - в браузере, а для
    /// имени в коде ищет определение по месту этого имени в тексте блока.
    pub(super) fn open_doc_link(
        &mut self,
        path: &PathBuf,
        line: usize,
        url: String,
        cx: &mut Cx<Self>,
    ) {
        // Остальные ссылки - имена в коде.
        if is_web_address(&url) {
            return Self::browse(url, cx);
        }
        let docs = self.docs.get(&docs_id(path));
        let block = docs.and_then(|docs| docs.blocks.iter().find(|block| block.head == line));
        let name_position = cx.read::<Text>(path).zip(block).and_then(|(text, block)| {
            let lines = (line..=block.last).map(|index| text.snapshot.line(index));
            let (line_offset, column) = reference_at(lines, &url)?;

            Some(TextPosition {
                line: line + line_offset,
                column,
            })
        });
        match name_position {
            Some(name_position) => cx.send(NavMsg::FindLocations(
                LocationKind::Definition,
                Some(name_position),
            )),
            None => cx.send(NavMsg::ShowHint(t(UiText::NothingFound).into())),
        }
    }

    /// Показывает все докблоки текста с фокусом исходным текстом (`is_raw`) или оформленными, как
    /// после открытия файла.
    pub(super) fn set_docs_raw(&mut self, is_raw: bool, cx: &mut Cx<Self>) {
        let Some(path) = current_text(&cx.views()).cloned() else {
            return;
        };
        let Some(revision) = cx.read::<Text>(&path).map(|text| text.revision()) else {
            return;
        };
        let Some(docs) = self.docs.get_mut(&docs_id(&path), cx) else {
            return;
        };
        if docs.blocks.is_empty() {
            return;
        }
        (docs.is_raw, docs.is_rendered, docs.layout_key) = (is_raw, false, None);
        let blocks = Arc::clone(&docs.blocks);
        let change = DocblockChange::Raw(is_raw);
        cx.send(TextsMsg::Blocks {
            path,
            revision,
            blocks,
            change,
        });
        self.layout_docs(cx);
    }
}
