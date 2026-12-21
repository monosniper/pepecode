//! Окошко шагов подготовки окна просмотра посреди редактора: пройденные, идущий со значком и
//! секундами, предстоящие. Только показывает ход работы: указателя не берёт.

use std::time::{Duration, Instant};

use pepe_lib::vcs::branch_review::STEPS;
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        pen::{Pen, PopupKind, PopupLayout, PopupRow, PopupView, RowIcon},
    },
    text::Phrase,
};

use super::{Vcs, view::ReviewStep};
use crate::{
    exec::{
        ComponentId, ComputeView, TrackingReader, ViewReader,
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Place, PlaceView, Rect, WorkIndicator,
            WorkIndicators,
        },
    },
    panes::view::{PaneRects, ShownFiles, active_text_area},
};

pub(super) const STEPS_AREA: AreaRef = AreaRef {
    component: ComponentId::Vcs,
    area: AreaId::InfoPopup,
};

/// Кадры значка идущего шага и время одного кадра.
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];
pub(super) const SPINNER_INTERVAL: Duration = Duration::from_millis(120);

/// Идущий шаг подготовки.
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
    /// Место текста активной панели.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        seen.read::<PaneRects>(&());
        seen.read::<ShownFiles>(&());
        let area = active_text_area(&seen.views());

        Rect::new(
            area.left as f64,
            area.top as f64,
            area.width as f64,
            area.height as f64,
        )
        .into()
    }
}

/// С какого времени готовится просмотр: по нему значок вращается и идут секунды.
fn preparing_since(seen: &ViewReader) -> Option<Instant> {
    let working = seen.read::<WorkIndicators>(&())?;

    (working.iter())
        .find(|(sign, _)| *sign == WorkIndicator::Viewing)
        .map(|&(_, since)| since)
}

/// Строки окошка в `now`: шаг и подсказка справа.
fn rows(step: usize, since: Instant, now: Instant) -> Vec<(String, String)> {
    let spent = now.saturating_duration_since(since);
    let sign = SPINNER[(spent.as_millis() / SPINNER_INTERVAL.as_millis()) as usize % SPINNER.len()];
    let rows = STEPS
        .iter()
        .enumerate()
        .map(|(index, text)| match index.cmp(&step) {
            std::cmp::Ordering::Less => (format!("+ {text}"), String::new()),
            std::cmp::Ordering::Equal => (
                format!("{sign} {text}…"),
                Phrase::Seconds(&spent.as_secs()).to_string(),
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
        (look, seen): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (Some(CurrentStep(step)), Some(since)) = (self.steps.get(&()), preparing_since(seen))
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
                sign: RowIcon::None,
                code: None,
                forget: false,
                disabled: false,
            })
            .collect();
        let area = rect.area();
        let view = PopupView {
            at: (area.width as f64 * 0.25, area.height as f64 * 0.3),
            scrolled: 0.0,
            rows: &rows,
            picked: *step,
            look: PopupKind::Menu { tall: false },
        };
        let fonts = seen.fonts();
        let place = PopupLayout::new((look, fonts), &view, area);
        let mut pen = Pen { out, look, fonts };
        pen.part(area, |pen| place.paint(pen, &view, None));
    }

    /// Следующий кадр значка идущего шага.
    pub(super) fn steps_due(&self, now: Instant, seen: &ViewReader) -> Option<Instant> {
        self.steps.get(&())?;
        let since = preparing_since(seen)?;
        let turns = now.saturating_duration_since(since).as_millis() / SPINNER_INTERVAL.as_millis();

        Some(since + SPINNER_INTERVAL * (turns as u32 + 1))
    }
}
