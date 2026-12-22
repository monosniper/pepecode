//! Окошко посреди редактора, пока готовится окно просмотра: пройденные шаги, идущий шаг со значком
//! и секундами, предстоящие. Указатель окошко не ловит.

use std::time::{Duration, Instant};

use pepe_lib::vcs::branch_review::STEPS;
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{Painter, PopupKind, PopupLayout, PopupRow, PopupView, RowIcon},
    },
    text::Phrase,
};

use super::{Vcs, view::ReviewStep};
use crate::{
    exec::{
        ComponentId, ComputeView, TrackingReader, ViewReader,
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceView, Rect, WorkIndicator,
            WorkIndicators,
        },
    },
    panes::view::{PaneRects, ShownFiles, active_text_area},
};

pub(super) const STEPS_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InfoPopup,
};

/// Кадры вращающегося значка идущего шага и сколько показывается каждый.
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];
pub(super) const SPINNER_INTERVAL: Duration = Duration::from_millis(120);

pub(super) struct CurrentStep(pub(super) usize);

impl ComputeView<ReviewStep> for CurrentStep {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> usize {
        self.0
    }
}

impl ComputeView<Area> for CurrentStep {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

impl ComputeView<Place> for CurrentStep {
    /// Занимает место текста активной панели.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<PaneRects>(&());
        views.read::<ShownFiles>(&());
        let area = active_text_area(&views.views());

        Rect::new(
            area.left as f64,
            area.top as f64,
            area.width as f64,
            area.height as f64,
        )
        .into()
    }
}

/// Когда началась подготовка: отсюда считаются секунды и поворот значка.
fn preparing_since(views: &ViewReader) -> Option<Instant> {
    let indicators = views.read::<WorkIndicators>(&())?;

    (indicators.iter())
        .find(|(indicator, _)| *indicator == WorkIndicator::PreparingReview)
        .map(|&(_, since)| since)
}

/// Строки окошка: текст шага и подсказка справа.
fn rows(step: usize, since: Instant, now: Instant) -> Vec<(String, String)> {
    let elapsed = now.saturating_duration_since(since);
    let spinner =
        SPINNER[(elapsed.as_millis() / SPINNER_INTERVAL.as_millis()) as usize % SPINNER.len()];
    let rows = STEPS
        .iter()
        .enumerate()
        .map(|(index, text)| match index.cmp(&step) {
            std::cmp::Ordering::Less => (format!("+ {text}"), String::new()),
            std::cmp::Ordering::Equal => (
                format!("{spinner} {text}…"),
                Phrase::Seconds(&elapsed.as_secs()).to_string(),
            ),
            std::cmp::Ordering::Greater => (format!("  {text}"), String::new()),
        });

    rows.collect()
}

impl Vcs {
    pub(super) fn steps_paint(
        &self,
        rect: Rect,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (Some(CurrentStep(step)), Some(since)) = (self.steps.get(&()), preparing_since(views))
        else {
            return;
        };
        let rows = rows(*step, since, now);
        let rows: Vec<_> = (rows.iter())
            .map(|(text, hint)| PopupRow {
                text,
                sub: "",
                key: hint,
                marks: (&[], &[]),
                icon: RowIcon::None,
                code: None,
                forget: false,
                disabled: false,
            })
            .collect();
        let popup_area = rect.area();
        let view = PopupView {
            at: (
                popup_area.width as f64 * 0.25,
                popup_area.height as f64 * 0.3,
            ),
            scrolled: 0.0,
            rows: &rows,
            selected: *step,
            kind: PopupKind::Menu { tall: false },
        };
        let fonts = views.fonts();
        let layout = PopupLayout::new((style, fonts), &view, popup_area);
        let mut painter = Painter { out, style, fonts };
        painter.part(popup_area, |painter| layout.paint(painter, &view, None));
    }

    /// Следующий кадр значка идущего шага.
    pub(super) fn steps_deadline(&self, now: Instant, views: &ViewReader) -> Option<Instant> {
        self.steps.get(&())?;
        let since = preparing_since(views)?;
        let frame_count =
            now.saturating_duration_since(since).as_millis() / SPINNER_INTERVAL.as_millis();

        Some(since + SPINNER_INTERVAL * (frame_count as u32 + 1))
    }
}
