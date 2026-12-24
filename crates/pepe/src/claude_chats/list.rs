//! Список сохранённых чатов в панели файлов: строки с первой репликой, свежие сверху.

use std::{path::PathBuf, time::Instant};

use pepe_ui::{
    draw::{
        DrawList, PixelRect, UiStyle,
        parts::{Painter, row_height},
    },
    text::UiText,
};

use crate::{
    exec::{
        ComputeView, TrackingReader, ViewReader,
        input::{Context, CursorIcon, HitInfo, HitSpot, KeyAction},
        view::{Area, AreaKind, AreaView, KeyHandling, Point},
    },
    files::view::{PanelList, PanelListView, panel_list_area},
    widget::list::{List, Rows},
};

pub(super) const ACTIONS: &[KeyAction] = &[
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

/// Удержание клавиши не повторяет эти действия.
const NO_REPEAT_ACTIONS: &[KeyAction] = &[KeyAction::ListAccept, KeyAction::ListOpenAside];

pub(super) struct SavedChats {
    /// Первая реплика и стенограмма.
    pub(super) rows: Vec<(String, PathBuf)>,
    pub(super) list: List,
}

impl ComputeView<PanelList> for SavedChats {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
            is_tab: false,
            label: UiText::List,
            count: self.rows.len(),
        }
    }
}

impl ComputeView<Area> for SavedChats {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Tree,
                accepts_text: false,
                sees_unhandled: false,
            }),
            actions: ACTIONS,
            no_repeat: NO_REPEAT_ACTIONS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

/// Прямоугольник списка в окне, если он виден.
pub(super) fn list_rect(views: &ViewReader) -> Option<PixelRect> {
    let rect = views
        .place(&panel_list_area(crate::exec::ComponentId::ClaudeChats))?
        .1
        .rect;

    Some(rect.area()).filter(|area| area.width > 0 && area.height > 0)
}

impl SavedChats {
    /// Число строк и сколько их помещается в прямоугольник `rect`.
    pub(super) fn list_rows(&self, rect: Option<PixelRect>, style: &UiStyle) -> Rows<'static> {
        let height = rect.map_or(0, |area| area.height);
        let page = (height as f64 / row_height(style.scale.ui) as f64).floor();

        Rows::Even {
            count: self.rows.len(),
            page: (page as usize).max(1),
        }
    }

    /// Строка под точкой окна.
    pub(super) fn row(&self, point: Point, now: Instant, views: &ViewReader) -> Option<usize> {
        let list_rect = list_rect(views)?;
        let y = point.y - list_rect.top as f64;
        let size = (row_height(views.style().scale.ui), list_rect.height);

        self.list.row_at(y, size, self.rows.len(), now)
    }

    pub(super) fn hit_test(&self, point: Point, now: Instant, views: &ViewReader) -> HitInfo {
        match self.row(point, now, views) {
            Some(row) => HitInfo {
                spot: HitSpot::Row(row),
                cursor_icon: CursorIcon::Pointer,
                click_group: (0, row),
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        }
    }

    pub(super) fn paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(list_rect) = list_rect(views) else {
            return;
        };
        let hovered =
            match views.hovered_spot(&panel_list_area(crate::exec::ComponentId::ClaudeChats)) {
                Some(HitSpot::Row(row)) => Some(row),
                _ => None,
            };
        let rows = self
            .rows
            .iter()
            .map(|(text, path)| (text.as_str(), path.as_path()));
        let top = self.list.drawn_top(now);
        out.part(list_rect, |out| {
            let mut painter = Painter {
                out,
                style,
                fonts: views.fonts(),
            };
            painter.files_list(list_rect, rows, (self.list.selected(), hovered), top);
        });
    }
}
