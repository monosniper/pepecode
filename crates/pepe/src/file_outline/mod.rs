//! Структура файла активной панели: берёт её из ответа языкового сервера, а без него - из дерева
//! разбора, и переходит к символам.

pub mod msg;
pub mod view;

use std::{path::PathBuf, sync::Arc};

use pepe_core::TextPosition;
use pepe_lib::lang::syntax::edit_tracking::position_after_edit;

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, TrackedMap, TrackingReader, ViewId, ViewTypeId,
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    highlighting::view::ParsedTree,
    panes::view::ShownFiles,
    search::view::{Prompt, SearchKind},
    servers::view::Outline,
    texts::{
        msg::{JumpTarget, OpenParams, TextsMsg},
        view::{Journal, Text},
    },
};
use msg::FileOutlineMsg;
use view::{FileSymbols, FileSymbolsView};

const DECLARATIONS: RequestSlot = RequestSlot::new("declarations");

/// Объявления файла из дерева разбора; `None` - их не спрашивали или ещё не собрали.
#[derive(Default)]
struct Declarations(Option<FileSymbolsView>);

#[derive(Default)]
pub struct FileOutline {
    /// Файл активной панели, если это текст.
    files: TrackedMap<Declarations>,
    /// Ревизия дерева, по которому собирают объявления.
    requested_text: Option<(PathBuf, u64)>,
}

views_from_state! { FileOutline {
    files: Declarations[path: PathBuf] => { FileSymbols(path) }
} }

impl ComputeView<FileSymbols> for Declarations {
    /// Ответ сервера важнее: в нём есть то, чего не видно по одному тексту.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> Option<FileSymbolsView> {
        let from_server = views.read::<Outline>(path).map(|outline| FileSymbolsView {
            revision: outline.revision,
            symbols: outline.file_structure.symbols.clone(),
        });

        from_server.or_else(|| self.0.clone())
    }
}

impl FileOutline {
    /// Обновляет, чья структура нужна, и собирает объявления, если её показывают, а сервер её не
    /// отдал.
    fn update_file(&mut self, cx: &mut Cx<Self>) {
        let active = cx.read::<ShownFiles>(&()).and_then(|it| it.active());
        let active = active
            .filter(|path| cx.read::<Text>(path).is_some())
            .cloned();
        for path in self.files.ids() {
            if Some(&path) != active.as_ref() {
                self.files.remove(&path, cx);
            }
        }
        let Some(path) = active else {
            self.requested_text = None;
            return cx.cancel(DECLARATIONS);
        };
        if self.files.get(&path).is_none() {
            self.files.insert(path.clone(), Declarations::default(), cx);
            self.requested_text = None;
        }
        let is_shown = cx
            .read::<Prompt>(&())
            .is_some_and(|it| it.kind == SearchKind::FileSymbol);
        let tree = cx
            .read::<ParsedTree>(&path)
            .and_then(|parsed_tree| parsed_tree.0.clone())
            .filter(|_| is_shown && cx.read::<Outline>(&path).is_none());
        let Some(tree) = tree else {
            return;
        };
        let request = (path.clone(), tree.revision());
        if self.requested_text.as_ref() == Some(&request) {
            return;
        }
        self.requested_text = Some(request);
        let query = Query::new(WorkQueue::Highlight, move |_| FileSymbolsView {
            revision: tree.revision(),
            symbols: Arc::new(tree.declarations()),
        });
        cx.query(query.in_slot(DECLARATIONS), move |answer| {
            FileOutlineMsg::DeclarationsFound {
                path: path.clone(),
                answer,
            }
        });
    }

    /// Открывает файл с курсором на месте `at`. Если текст правили после `revision`, место
    /// сдвигается за правками.
    fn go_to(
        (path, revision, at): (PathBuf, u64, TextPosition),
        is_aside: bool,
        cx: &mut Cx<Self>,
    ) {
        let edits = (cx.read::<Journal>(&path)).and_then(|it| it.changes_since(revision));
        let ((line, column), _) =
            position_after_edit((at.line, at.column), &edits.unwrap_or_default(), |place| {
                place.chars
            });
        let params = OpenParams {
            in_other_pane: is_aside,
            show: true,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: Some(JumpTarget::from((line, column))),
            params,
        });
    }
}

impl Component for FileOutline {
    const ID: ComponentId = ComponentId::FileOutline;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::ShownFiles,
        ViewTypeId::Text,
        ViewTypeId::Outline,
        ViewTypeId::ParsedTree,
        ViewTypeId::Prompt,
    ];
    type Msg = FileOutlineMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: FileOutlineMsg, cx: &mut Cx<Self>) {
        match msg {
            FileOutlineMsg::DeclarationsFound { path, answer } => {
                let (Answer::Fresh(symbols) | Answer::Cached(symbols)) = answer else {
                    return;
                };
                if let Some(declarations) = self.files.get_mut(&path, cx) {
                    declarations.0 = Some(symbols);
                }
            }
            FileOutlineMsg::GoTo {
                path,
                revision,
                at,
                is_aside,
            } => Self::go_to((path, revision, at), is_aside, cx),
        }
    }

    fn changed(&mut self, _: &ViewId, cx: &mut Cx<Self>) {
        self.update_file(cx);
    }

    /// Собранные объявления остаются, а не дошедшие собираются заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = FileOutline {
            files: std::mem::take(&mut self.files),
            ..FileOutline::default()
        };
    }
}
