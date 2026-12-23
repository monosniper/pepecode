//! Структура файла активной панели: берёт её из ответа языкового сервера, а без него - из дерева
//! разбора, показывает вкладкой панели файлов и переходит к символам.

pub mod msg;
mod panel;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

use pepe_core::TextPosition;
use pepe_lib::lang::syntax::edit_tracking::position_after_edit;
use pepe_ui::{
    draw::{DrawList, UiStyle},
    keys::KeyAction,
    text::{UiText, t},
};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, RedrawNeed, TrackedMap, TrackingReader,
        ViewId, ViewReader, ViewTypeId,
        input::{HitInfo, Input},
        view::{Area, AreaId, AreaKey, Point, Rect, Stack},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::{
        msg::FilesMsg,
        view::{PanelList, PanelTab, PanelTabView},
    },
    highlighting::view::ParsedTree,
    layout::{msg::LayoutMsg, view::FilesPanelWidth},
    panes::view::ShownFiles,
    search::view::{Prompt, SearchKind},
    servers::view::Outline,
    status::msg::StatusMsg,
    texts::{
        msg::{JumpCause, JumpTarget, OpenParams, TextsMsg},
        view::{Journal, Text},
    },
};
use msg::FileOutlineMsg;
use panel::{OutlinePanel, SymbolPath};
use view::{FileSymbols, FileSymbolsView, OUTLINE_PANEL};

const DECLARATIONS: RequestSlot = RequestSlot::new("declarations");
const SCROLL_DEADLINE: &str = "движение структуры файла";

/// Объявления файла из дерева разбора; `None` - их не спрашивали или ещё не собрали.
#[derive(Default)]
struct Declarations(Option<FileSymbolsView>);

/// Вкладка "Структура" в шапке панели файлов.
struct OutlineTab;

#[derive(Default)]
pub struct FileOutline {
    /// Файл активной панели, если это текст.
    files: TrackedMap<Declarations>,
    /// Есть, пока структура показана в панели файлов.
    panel: TrackedMap<OutlinePanel>,
    /// Есть, пока открыт проект.
    tab: TrackedMap<OutlineTab>,
    /// Свёрнутые символы открытых текстов.
    collapsed: BTreeMap<PathBuf, BTreeSet<SymbolPath>>,
    /// Ревизия дерева, по которому собирают объявления.
    requested: Option<(PathBuf, u64)>,
}

views_from_state! { FileOutline {
    files: Declarations[path: PathBuf] => { FileSymbols(path) }
    panel: OutlinePanel[id: ()] => {
        PanelList(ComponentId::FileOutline),
        Area(AreaKey { component: ComponentId::FileOutline, area: AreaId::PanelList }),
    }
    tab: OutlineTab[id: ()] => { PanelTab(ComponentId::FileOutline) }
} }

impl ComputeView<FileSymbols> for Declarations {
    /// Ответ сервера важнее: в нём есть то, чего не видно по одному тексту.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> Option<FileSymbolsView> {
        let from_server = views.read::<Outline>(path).map(|outline| FileSymbolsView {
            revision: outline.revision,
            symbols: outline.found.clone(),
        });

        from_server.or_else(|| self.0.clone())
    }
}

impl ComputeView<PanelTab> for OutlineTab {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelTabView {
        PanelTabView {
            label: UiText::Outline,
            count: None,
            act: KeyAction::PanelOutline,
        }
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
            self.requested = None;
            return cx.cancel(DECLARATIONS);
        };
        if self.files.get(&path).is_none() {
            self.files.insert(path.clone(), Declarations::default(), cx);
            self.requested = None;
        }
        let is_shown = self.panel.get(&()).is_some()
            || (cx.read::<Prompt>(&())).is_some_and(|it| it.kind == SearchKind::FileSymbol);
        let tree = cx
            .read::<ParsedTree>(&path)
            .and_then(|parsed| parsed.0.clone())
            .filter(|_| is_shown && cx.read::<Outline>(&path).is_none());
        let Some(tree) = tree else {
            return;
        };
        let request = (path.clone(), tree.revision());
        if self.requested.as_ref() == Some(&request) {
            return;
        }
        self.requested = Some(request);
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

    /// Показывает структуру и ставит в неё фокус; если он уже там - сворачивает панель.
    fn toggle_panel(&mut self, cx: &mut Cx<Self>) {
        if self.tab.get(&()).is_none() {
            return cx.send(StatusMsg::Show(t(UiText::NoProject).into()));
        }
        let is_collapsed = cx
            .read::<FilesPanelWidth>(&())
            .is_none_or(|width| *width == 0.0);
        let stack = cx.read::<Stack>(&());
        let has_focus = stack.is_some_and(|it| it.focused_area == OUTLINE_PANEL);
        match self.panel.get(&()).is_some() {
            true if has_focus && !is_collapsed => cx.send(LayoutMsg::TogglePanel),
            true => {
                cx.send(LayoutMsg::ExpandPanel);
                cx.send(FilesMsg::ShowList(ComponentId::FileOutline));
            }
            // Фокус новому списку даёт панель файлов.
            false => {
                self.panel.insert((), OutlinePanel::default(), cx);
                self.update_file(cx);
                self.update_panel(cx);
            }
        }
    }

    /// Открывает файл с курсором на месте `at`. Если текст правили после `revision`, место
    /// сдвигается за правками.
    fn go_to((path, revision, at): (PathBuf, u64, TextPosition), aside: bool, cx: &mut Cx<Self>) {
        let edits = (cx.read::<Journal>(&path)).and_then(|it| it.changes_since(revision));
        let ((line, column), _) =
            position_after_edit((at.line, at.column), &edits.unwrap_or_default(), |place| {
                place.chars
            });
        let params = OpenParams {
            in_other_pane: aside,
            show: true,
            cause: JumpCause::Jump,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: Some(JumpTarget::from((line, column))),
            params,
        });
    }

    /// У открытого проекта в шапке панели есть вкладка структуры; без проекта нет и панели.
    fn project_changed(&mut self, cx: &mut Cx<Self>) {
        let has_project = cx.views().project().is_some();
        match (has_project, self.tab.get(&()).is_some()) {
            (true, false) => _ = self.tab.insert((), OutlineTab, cx),
            (false, true) => {
                self.tab.remove(&(), cx);
                self.panel.remove(&(), cx);
            }
            _ => {}
        }
    }
}

impl Component for FileOutline {
    const ID: ComponentId = ComponentId::FileOutline;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::ShownFiles,
        ViewTypeId::Text,
        ViewTypeId::Outline,
        ViewTypeId::ParsedTree,
        ViewTypeId::Prompt,
        ViewTypeId::FileSymbols,
        ViewTypeId::Caret,
        ViewTypeId::Stack,
        ViewTypeId::Place,
    ];
    type Msg = FileOutlineMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: FileOutlineMsg, cx: &mut Cx<Self>) {
        match msg {
            FileOutlineMsg::TogglePanel => self.toggle_panel(cx),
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
                aside,
            } => Self::go_to((path, revision, at), aside, cx),
            FileOutlineMsg::Wheel(wheel) => self.panel_wheel(wheel, cx),
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Project(()) => self.project_changed(cx),
            ViewId::ShownFiles(())
            | ViewId::Outline(_)
            | ViewId::ParsedTree(_)
            | ViewId::Prompt(()) => {
                self.update_file(cx);
                self.update_panel(cx);
            }
            ViewId::Text(path) => {
                if cx.read::<Text>(path).is_none() {
                    self.collapsed.remove(path);
                }
                self.update_file(cx);
                self.update_panel(cx);
            }
            ViewId::FileSymbols(_) => self.update_panel(cx),
            ViewId::Place(place) if place.area == OUTLINE_PANEL => self.show_selected(cx),
            ViewId::Caret(_) | ViewId::Stack(()) => self.follow_caret(cx),
            _ => {}
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        self.panel_input(input, cx);
    }

    fn hit_test(&self, _: &AreaId, at: Point, now: Instant, views: &ViewReader) -> Option<HitInfo> {
        Some(self.panel_hit_test(at, now, views))
    }

    fn paint(
        &self,
        _: &AreaId,
        _: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        self.paint_panel(now, (style, views), out);
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: self.panel.get(&())?.list.animation_end(now)?,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    /// Вкладка, показанная структура и свёртки остаются, а объявления собираются заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = FileOutline {
            files: std::mem::take(&mut self.files),
            panel: std::mem::take(&mut self.panel),
            tab: std::mem::take(&mut self.tab),
            collapsed: std::mem::take(&mut self.collapsed),
            ..FileOutline::default()
        };
    }
}
