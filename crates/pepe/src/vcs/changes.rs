//! Список изменённых файлов окна просмотра: занимает панель файлов вместо дерева, открывается её
//! сегментом "Изменения".

use std::{path::PathBuf, time::Instant};

use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{Painter, row_height},
    },
    text::{UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::Vcs;
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction},
        view::{Area, AreaKind, AreaView, KeyHandling, Point},
    },
    files::{
        msg::FilesMsg,
        view::{PanelList, PanelListView, panel_list_area},
    },
    status::msg::StatusMsg,
    texts::msg::{JumpCause, OpenParams, TextsMsg},
    widget::list::{List, Rows},
};

const ACTIONS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::CommonCancel,
];

/// Файлы, изменённые от ревизии просмотра: подпись строки и путь.
pub(super) struct Changes {
    pub(super) rows: Vec<(String, PathBuf)>,
    list: List,
}

impl ComputeView<PanelList> for Changes {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
            label: UiText::Changes,
            count: Some(self.rows.len()),
        }
    }
}

impl ComputeView<Area> for Changes {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Tree,
                accepts_text: false,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

fn page_rows(views: &ViewReader) -> usize {
    let height = views
        .place(&panel_list_area(ComponentId::Vcs))
        .map_or(0.0, |it| it.1.rect.height);

    (height / row_height(views.style().scale.ui) as f64)
        .floor()
        .max(1.0) as usize
}

impl Vcs {
    /// Показывает изменённые файлы списком в панели, а если их нет - сообщает об этом в строке
    /// статуса.
    pub(super) fn list_changes(&mut self, rows: Vec<(String, PathBuf)>, cx: &mut Cx<Self>) {
        if rows.is_empty() {
            self.changes.remove(&(), cx);
            return cx.send(StatusMsg::Show(t(UiText::NoChangesFromBase).into()));
        }
        let changes = Changes {
            rows,
            list: List::new(0),
        };
        self.changes.insert((), changes, cx);
        cx.send(FilesMsg::ShowList(ComponentId::Vcs));
    }

    fn rows(&self, views: &ViewReader) -> Rows<'static> {
        let count = self.changes.get(&()).map_or(0, |it| it.rows.len());

        Rows::Even {
            count,
            page: page_rows(views),
        }
    }

    /// Открывает выбранный файл; `aside` - в соседней панели.
    fn open_change(&mut self, aside: bool, cx: &mut Cx<Self>) {
        let changes = self.changes.get(&());
        let Some((_, path)) = changes.and_then(|it| it.rows.get(it.list.selected())) else {
            return;
        };
        let params = OpenParams {
            in_other_pane: aside,
            show: true,
            cause: JumpCause::Jump,
            ..OpenParams::default()
        };
        let path = path.clone();
        cx.send(TextsMsg::Open {
            path,
            at: None,
            params,
        });
    }

    fn change_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let (rows, now) = (self.rows(&cx.views()), cx.now);
        match action {
            KeyAction::CommonCancel => _ = self.changes.remove(&(), cx),
            KeyAction::ListAccept | KeyAction::ListOpenAside => {
                self.open_change(action == KeyAction::ListOpenAside, cx)
            }
            _ => {
                let target = (self.changes.get(&()))
                    .and_then(|it| it.list.step(action, rows, true, |_| false));
                if let Some(row) = target
                    && let Some(changes) = self.changes.get_mut(&(), cx)
                {
                    changes.list.select(row, rows, now);
                }
            }
        }
    }

    fn change_row(&self, at: Point, now: Instant, views: &ViewReader) -> Option<usize> {
        let changes = self.changes.get(&())?;
        let list_rect = views.place(&panel_list_area(ComponentId::Vcs))?.1.rect;
        let sizes = (
            row_height(views.style().scale.ui),
            list_rect.height as usize,
        );

        changes
            .list
            .row_at(at.y - list_rect.y, sizes, changes.rows.len(), now)
    }

    pub(super) fn change_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.change_action(action, cx),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::Row(row),
                ..
            } => {
                let aside = cx
                    .views()
                    .are_modifiers_held(pepe_lib::keymap::Gesture::Aside.mods());
                if let Some(changes) = self.changes.get_mut(&(), cx) {
                    changes.list.select_without_scroll(row);
                }
                self.open_change(aside, cx);
            }
            Input::Wheel { delta, phase, .. } => self.change_wheel((delta, phase), cx),
            _ => {}
        }
    }

    pub(super) fn change_wheel(
        &mut self,
        wheel: (MouseScrollDelta, TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let (rows, now) = (self.rows(&cx.views()), cx.now);
        let line = cx.style().line() as f64;
        if let Some(changes) = self.changes.get_mut(&(), cx) {
            changes.list.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn change_hit_test(&self, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        match self.change_row(at, now, views) {
            Some(row) => HitInfo {
                spot: HitSpot::Row(row),
                cursor_icon: CursorIcon::Pointer,
                click_group: (1, row),
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        }
    }

    pub(super) fn change_paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (Some(changes), Some((_, place))) = (
            self.changes.get(&()),
            views.place(&panel_list_area(ComponentId::Vcs)),
        ) else {
            return;
        };
        let hovered = match views.hovered_spot(&panel_list_area(ComponentId::Vcs)) {
            Some(HitSpot::Row(row)) => Some(row),
            _ => None,
        };
        let rows = changes
            .rows
            .iter()
            .map(|(label, path)| (label.as_str(), path.as_path()));
        let mut painter = Painter {
            out,
            style,
            fonts: views.fonts(),
        };
        let list_area = place.rect.area();
        let top = changes.list.drawn_top(now);
        painter.part(list_area, |painter| {
            painter.files_list(list_area, rows, (changes.list.selected(), hovered), top)
        });
    }

    pub(super) fn change_deadline(&self, now: Instant) -> Option<Instant> {
        self.changes.get(&())?.list.animation_end(now)
    }
}
