//! Докблоки в файлах чужих библиотек PHP, JavaScript и TypeScript показываются оформленными:
//! блоки находятся по тексту, `Texts` раскладывает их по ширине своей области; щелчок по блоку
//! или его знаку переключает вид блока, пункт меню - всего файла. Вид помнится до конца сеанса.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Cursor, is_outside_project};
use pepe_lib::{
    lang::{
        hints::{docblock::reference_at, docs::blocks},
        syntax::Language,
    },
    lsp::PlacesKind,
};
use pepe_ui::{
    draw::{DocBlock, TextDecorations},
    text::{UiText as Words, t},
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

/// Адреса ссылок, которые открывает браузер; остальные - имена кода.
const WEB_SCHEMES: [&str; 3] = ["http://", "https://", "file://"];

/// Языки, докблоки которых оформляются.
const DOCUMENTED: [Language; 4] = [
    Language::Php,
    Language::JavaScript,
    Language::TypeScript,
    Language::Tsx,
];

/// Докблоки файла и их вид.
#[derive(Default)]
pub(super) struct DocblocksState {
    /// Номер текста, по которому найдены блоки.
    revision: Option<u64>,
    blocks: Arc<Vec<DocBlock>>,
    /// Оформление с блоками: опубликованное сравнивается по кускам.
    decor: TextDecorations,
    /// Весь файл показан исходным текстом.
    raw: bool,
    /// Блоки оформлены после открытия или возврата к оформленному виду.
    started: bool,
    /// Ширина области, масштаб, размер кода и номер текста, при которых посчитаны высоты блоков.
    layout_key: Option<(usize, u32, u32, u64)>,
}

impl ComputeView<Decorations> for DocblocksState {
    fn compute_view(
        &self,
        _: &(crate::exec::ComponentId, PathBuf),
        _: &mut TrackingReader,
    ) -> TextDecorations {
        self.decor.clone()
    }
}

fn id(path: &Path) -> (crate::exec::ComponentId, PathBuf) {
    (crate::exec::ComponentId::Hints, path.to_owned())
}

impl Hints {
    /// Оформляются ли докблоки текста: файл вне проекта на языке с докблоками.
    fn documented(path: &PathBuf, cx: &Cx<Self>) -> bool {
        let language = cx.read::<Text>(path).and_then(|text| text.parsed_as());
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();

        is_outside_project(path, &root) && language.is_some_and(|it| DOCUMENTED.contains(&it))
    }

    /// Докблоки показанных текстов найдены по нынешнему тексту; высоты пора посчитать (ширина
    /// области, масштаб или размер кода сменились, текст новый) - `Texts` раскладывает их; после
    /// открытия оформляются все, кроме блока под курсором.
    pub(super) fn lay_docs(&mut self, cx: &mut Cx<Self>) {
        let shown = cx.read::<ShownFiles>(&()).map(|shown| shown.shown.clone());
        for path in shown.into_iter().flatten().flatten() {
            if !Self::documented(&path, cx) {
                if self.docs.get(&id(&path)).is_some() {
                    self.docs.remove(&id(&path), cx);
                }
                continue;
            }
            let (Some(text), Some((_, place))) = (
                cx.read::<Text>(&path),
                cx.views().place(&text_area(path.clone())),
            ) else {
                continue;
            };
            let revision = text.revision();
            let snapshot = text.snapshot.clone();
            let scale = cx.look().scale;
            let key = (
                place.rect.area().width,
                scale.ui.to_bits(),
                scale.code.to_bits(),
                revision,
            );
            if self.docs.get(&id(&path)).is_none() {
                self.docs.insert(id(&path), DocblocksState::default(), cx);
            }
            let known = self.docs.get(&id(&path));
            let fresh = known.is_some_and(|docs| docs.revision == Some(revision));
            let laid =
                known.is_some_and(|docs| docs.raw || docs.started && docs.layout_key == Some(key));
            if fresh && laid {
                continue;
            }
            let Some(docs) = self.docs.get_mut(&id(&path), cx) else {
                continue;
            };
            if !fresh {
                docs.blocks = Arc::new(blocks(&snapshot));
                docs.decor = TextDecorations {
                    docs: Arc::clone(&docs.blocks),
                    ..TextDecorations::default()
                };
                docs.revision = Some(revision);
            }
            if laid {
                continue;
            }
            let start = !std::mem::replace(&mut docs.started, true);
            docs.layout_key = Some(key);
            let blocks = Arc::clone(&docs.blocks);
            let shape = DocblockChange::Render { start };
            cx.send(TextsMsg::Blocks {
                path,
                revision,
                blocks,
                shape,
            });
        }
    }

    /// Щелчок по докблоку с первой строкой `line` или по его знаку: блок есть - `Texts`
    /// переключает его вид и раскладывает оформленные заново; файл больше не весь текстом.
    pub(super) fn toggle_doc(&mut self, path: PathBuf, line: usize, cx: &mut Cx<Self>) {
        let Some(revision) = cx.read::<Text>(&path).map(|text| text.revision()) else {
            return;
        };
        let Some(docs) = self.docs.get_mut(&id(&path), cx) else {
            return;
        };
        if !docs.blocks.iter().any(|block| block.head == line) {
            return;
        }
        // Высоты остальных блоков не пересчитаны.
        (docs.raw, docs.started, docs.layout_key) = (false, true, None);
        let blocks = Arc::clone(&docs.blocks);
        let shape = DocblockChange::Toggle(line);
        cx.send(TextsMsg::Blocks {
            path,
            revision,
            blocks,
            shape,
        });
        self.lay_docs(cx);
    }

    /// Ссылка оформленного докблока с первой строкой `line` текста `path`: адрес - браузеру, имя
    /// кода - вопрос об определении в месте имени в тексте блока.
    pub(super) fn open_doc_link(
        &mut self,
        path: &PathBuf,
        line: usize,
        url: String,
        cx: &mut Cx<Self>,
    ) {
        if WEB_SCHEMES.iter().any(|web| url.starts_with(web)) {
            return Self::browse(url, cx);
        }
        let docs = self.docs.get(&id(path));
        let block = docs.and_then(|docs| docs.blocks.iter().find(|block| block.head == line));
        let from = cx.read::<Text>(path).zip(block).and_then(|(text, block)| {
            let lines = (line..=block.last).map(|at| text.snapshot.line(at));
            let (down, column) = reference_at(lines, &url)?;

            Some(Cursor {
                line: line + down,
                column,
            })
        });
        match from {
            Some(from) => cx.send(NavMsg::Define(PlacesKind::Definition, Some(from))),
            None => cx.send(NavMsg::Tip(t(Words::NothingFound).into())),
        }
    }

    /// Все докблоки текста с клавишами - исходным текстом при `raw`, иначе оформленными, как после
    /// открытия.
    pub(super) fn set_docs_raw(&mut self, raw: bool, cx: &mut Cx<Self>) {
        let Some(path) = current_text(&cx.views()).cloned() else {
            return;
        };
        let Some(revision) = cx.read::<Text>(&path).map(|text| text.revision()) else {
            return;
        };
        let Some(docs) = self.docs.get_mut(&id(&path), cx) else {
            return;
        };
        if docs.blocks.is_empty() {
            return;
        }
        (docs.raw, docs.started, docs.layout_key) = (raw, false, None);
        let blocks = Arc::clone(&docs.blocks);
        let shape = DocblockChange::Raw(raw);
        cx.send(TextsMsg::Blocks {
            path,
            revision,
            blocks,
            shape,
        });
        self.lay_docs(cx);
    }
}
