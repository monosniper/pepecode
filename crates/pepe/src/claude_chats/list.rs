//! Сохранённые чаты списком в панели файлов: первая реплика и стенограмма, свежие сверху.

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
        input::{Context, HitInfo, HitSpot, KeyAction},
        view::{Area, AreaKind, AreaView, KeyHandling, Point},
    },
    files::view::{PanelList, PanelListView, panel_list_area},
    widget::list::{List, Rows},
};

pub(super) const ACTS: &[KeyAction] = &[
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

/// Выбор строки удержанием не повторяется.
const ONCE: &[KeyAction] = &[KeyAction::ListAccept, KeyAction::ListOpenAside];

pub(super) struct SavedChats {
    /// Первая реплика и стенограмма.
    pub(super) rows: Vec<(String, PathBuf)>,
    pub(super) list: List,
}

impl ComputeView<PanelList> for SavedChats {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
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
            actions: ACTS,
            no_repeat: ONCE,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

/// Место списка в окне.
pub(super) fn area(views: &ViewReader) -> Option<PixelRect> {
    let rect = views
        .place(&panel_list_area(crate::exec::ComponentId::ClaudeChats))?
        .1
        .rect;

    Some(rect.area()).filter(|area| area.width > 0 && area.height > 0)
}

impl SavedChats {
    /// Строки и сколько их видно в месте `area`.
    pub(super) fn shape(&self, rect: Option<PixelRect>, style: &UiStyle) -> Rows<'static> {
        let height = rect.map_or(0, |area| area.height);
        let page = (height as f64 / row_height(style.scale.ui) as f64).floor();

        Rows::Even {
            count: self.rows.len(),
            page: (page as usize).max(1),
        }
    }

    /// Строка под точкой окна.
    pub(super) fn row(&self, at: Point, now: Instant, views: &ViewReader) -> Option<usize> {
        let area = area(views)?;
        let y = at.y - area.top as f64;
        let size = (row_height(views.style().scale.ui), area.height);

        self.list.row_at(y, size, self.rows.len(), now)
    }

    pub(super) fn under(&self, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        match self.row(at, now, views) {
            Some(row) => HitInfo {
                spot: HitSpot::Row(row),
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
        let Some(area) = area(views) else {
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
        out.part(area, |out| {
            let mut painter = Painter {
                out,
                style,
                fonts: views.fonts(),
            };
            painter.files_list(area, rows, (self.list.selected(), hovered), top);
        });
    }
}
