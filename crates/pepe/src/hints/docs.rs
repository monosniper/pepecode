//! Находит докблоки в файлах чужих библиотек PHP, JavaScript и TypeScript и просит `Texts` показать
//! их оформленными. Щелчок по блоку или его значку переключает вид блока, пункт меню - вид всех
//! блоков файла; выбранное сохраняется до конца сеанса.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{TextPosition, is_outside_project};
use pepe_lib::{
    lang::{docblock::reference_at, docs::blocks, syntax::Language},
    lsp::LocationKind,
};
use pepe_ui::{
    draw::{DocBlock, TextDecorations},
    text::{UiText, t},
};

use super::Hints;
use crate::{
    exec::{ComputeView, Cx, TrackingReader, view::Project},
    nav::msg::NavMsg,
    panes::view::{ShownFiles, text_area},
    texts::{
        msg::{DocblockChange, TextsMsg},
        view::{Decorations, Text, current_text},
    },
};

/// Начала ссылок, которые открывает браузер; остальные ссылки - имена в коде.
const WEB_SCHEMES: [&str; 3] = ["http://", "https://", "file://"];

/// Языки, докблоки которых оформляются.
const DOCUMENTED: [Language; 4] = [
    Language::Php,
    Language::JavaScript,
    Language::TypeScript,
    Language::Tsx,
];

/// Докблоки файла и то, как они показаны.
#[derive(Default)]
pub(super) struct DocblocksState {
    /// Ревизия текста, по которому найдены блоки.
    revision: Option<u64>,
    blocks: Arc<Vec<DocBlock>>,
    /// Опубликованное оформление с этими же блоками.
    decorations: TextDecorations,
    /// Все блоки файла показаны исходным текстом.
    is_raw: bool,
    /// Блоки уже оформляли после открытия файла или возврата к оформленному виду.
    is_rendered: bool,
    /// Ширина области, масштаб, размер кода и ревизия текста, для которых посчитаны высоты блоков.
    layout_key: Option<(usize, u32, u32, u64)>,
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

fn docs_id(path: &Path) -> (crate::exec::ComponentId, PathBuf) {
    (crate::exec::ComponentId::Hints, path.to_owned())
}

impl Hints {
    /// Оформляются ли докблоки текста: файл лежит вне проекта, а его язык - в `DOCUMENTED`.
    fn renders_docblocks(path: &PathBuf, cx: &Cx<Self>) -> bool {
        let language = cx.read::<Text>(path).and_then(|text| text.served_as());
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();

        is_outside_project(path, &root)
            && language.is_some_and(|language| DOCUMENTED.contains(&language))
    }

    /// Находит докблоки показанных текстов. Если сменились текст, ширина области, масштаб или
    /// размер кода, просит `Texts` разложить блоки заново. Сразу после открытия файла оформляются
    /// все блоки, кроме того, где стоит курсор.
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
            let Some(docs) = self.docs.get_mut(&docs_id(&path), cx) else {
                continue;
            };
            if !has_current_blocks {
                docs.blocks = Arc::new(blocks(&snapshot));
                docs.decorations = TextDecorations {
                    docs: Arc::clone(&docs.blocks),
                    ..TextDecorations::default()
                };
                docs.revision = Some(revision);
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
        if WEB_SCHEMES.iter().any(|scheme| url.starts_with(scheme)) {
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
