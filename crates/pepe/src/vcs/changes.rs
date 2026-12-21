//! Список изменённых файлов окна просмотра в панели файлов, сегмент "Изменения".

use std::{path::PathBuf, time::Instant};

use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        pen::{Pen, row_height},
    },
    text::{UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::Vcs;
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, Cursor, HitInfo, Input, InputSource, KeyAction},
        view::{Area, AreaKind, AreaView, KeyHandling, Point},
    },
    files::view::{PanelList, PanelListView, panel_list_area},
    status::msg::StatusMsg,
    texts::msg::{JumpCause, OpenParams, TextsMsg},
    widget::list::{List, Rows},
};

const ACTS: &[KeyAction] = &[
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

/// Изменённые от ревизии просмотра файлы: подпись строки и путь.
pub(super) struct Changes {
    pub(super) rows: Vec<(String, PathBuf)>,
    list: List,
}

impl ComputeView<PanelList> for Changes {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
            label: UiText::Changes,
            count: self.rows.len(),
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
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

/// Строк списка видно сразу.
fn page(seen: &ViewReader) -> usize {
    let height = seen
        .place(&panel_list_area(ComponentId::Vcs))
        .map_or(0.0, |it| it.1.rect.height);

    (height / row_height(seen.look().scale.ui) as f64)
        .floor()
        .max(1.0) as usize
}

impl Vcs {
    /// Файлы просмотра встали списком в панель; файлов нет - так и сказано.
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
    }

    fn rows(&self, seen: &ViewReader) -> Rows<'static> {
        let count = self.changes.get(&()).map_or(0, |it| it.rows.len());

        Rows::Even {
            count,
            page: page(seen),
        }
    }

    /// Выбранный файл открыт (`aside` - в соседней панели).
    fn open_change(&mut self, aside: bool, cx: &mut Cx<Self>) {
        let changes = self.changes.get(&());
        let Some((_, path)) = changes.and_then(|it| it.rows.get(it.list.selected())) else {
            return;
        };
        let how = OpenParams {
            in_other_pane: aside,
            show: true,
            cause: JumpCause::Jump,
            ..OpenParams::default()
        };
        let path = path.clone();
        cx.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
    }

    fn change_act(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let (rows, now) = (self.rows(&cx.views()), cx.now);
        match act {
            KeyAction::CommonCancel => _ = self.changes.remove(&(), cx),
            KeyAction::ListAccept | KeyAction::ListOpenAside => {
                self.open_change(act == KeyAction::ListOpenAside, cx)
            }
            _ => {
                let to =
                    (self.changes.get(&())).and_then(|it| it.list.step(act, rows, true, |_| false));
                if let Some(row) = to
                    && let Some(changes) = self.changes.get_mut(&(), cx)
                {
                    changes.list.select(row, rows, now);
                }
            }
        }
    }

    fn change_row(&self, at: Point, now: Instant, seen: &ViewReader) -> Option<usize> {
        let changes = self.changes.get(&())?;
        let place = seen.place(&panel_list_area(ComponentId::Vcs))?.1.rect;
        let size = (row_height(seen.look().scale.ui), place.height as usize);

        changes
            .list
            .row_at(at.y - place.y, size, changes.rows.len(), now)
    }

    pub(super) fn change_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(act, _) => self.change_act(act, cx),
            Input::Pointer {
                button: Button::Left,
                source: InputSource::Row(row),
                ..
            } => {
                let shift = cx
                    .views()
                    .modifiers_held(pepe_lib::keymap::Gesture::Aside.mods());
                if let Some(changes) = self.changes.get_mut(&(), cx) {
                    changes.list.select_in_place(row);
                }
                self.open_change(shift, cx);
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
        let line = cx.look().line() as f64;
        if let Some(changes) = self.changes.get_mut(&(), cx) {
            changes.list.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn change_under(&self, at: Point, now: Instant, seen: &ViewReader) -> HitInfo {
        match self.change_row(at, now, seen) {
            Some(row) => HitInfo {
                source: InputSource::Row(row),
                cursor: Cursor::Pointer,
                click_group: (1, row),
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        }
    }

    pub(super) fn change_paint(
        &self,
        now: Instant,
        (look, seen): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (Some(changes), Some((_, place))) = (
            self.changes.get(&()),
            seen.place(&panel_list_area(ComponentId::Vcs)),
        ) else {
            return;
        };
        let lit = match seen.hovered_source(&panel_list_area(ComponentId::Vcs)) {
            Some(InputSource::Row(row)) => Some(row),
            _ => None,
        };
        let rows = changes
            .rows
            .iter()
            .map(|(label, path)| (label.as_str(), path.as_path()));
        let mut pen = Pen {
            out,
            look,
            fonts: seen.fonts(),
        };
        let area = place.rect.area();
        let top = changes.list.drawn_top(now);
        pen.part(area, |pen| {
            pen.files_list(area, rows, (changes.list.selected(), lit), top)
        });
    }

    pub(super) fn change_due(&self, now: Instant) -> Option<Instant> {
        self.changes.get(&())?.list.animation_end(now)
    }
}
