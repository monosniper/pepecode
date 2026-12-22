//! Строка сообщения Claude: поле на месте строки статуса, его вид и что под указателем.

use pepe_ui::{
    draw::{DrawList, FieldLayout, PixelRect, UiStyle, parts::Painter},
    text::{UiText, t},
};

use super::view::MESSAGE_LINE;
use crate::{
    exec::{
        ComputeView, TrackingReader, ViewReader,
        input::{Context, CursorIcon, HitInfo, HitSpot, KeyAction},
        view::{Area, AreaKind, AreaView, KeyHandling, Place, PlaceView, Point},
    },
    status::view::STATUS_AREA,
    widget::{
        concat_actions,
        field::{self, Field},
        with_measuring_pen,
    },
};

/// Отправить: Enter и его сочетания строки, удержание их не повторяет.
pub(super) const SEND: &[KeyAction] = &[
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];
const OWN: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];
const ACTS: &[KeyAction] =
    &concat_actions::<{ OWN.len() + field::ACTS.len() }>(&[OWN, field::ACTS]);

pub(super) struct MessageLine {
    /// Которая это строка с начала работы: прочитанное из буфера - той, что просила.
    pub(super) number: u64,
    pub(super) field: Field,
}

impl ComputeView<Area> for MessageLine {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTS,
            no_repeat: SEND,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: false,
                keeps_focus: true,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<Place> for MessageLine {
    /// Строка статуса целиком.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let status = views.place(&STATUS_AREA);

        status.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}

/// Место строки в окне.
fn area(views: &ViewReader) -> Option<PixelRect> {
    let rect = views.place(&MESSAGE_LINE)?.1.rect;

    Some(rect.area()).filter(|area| area.width > 0 && area.height > 0)
}

/// Поле в окне и угол строки.
pub(super) fn field_and_line(views: &ViewReader) -> Option<(FieldLayout, PixelRect)> {
    let area = area(views)?;
    let label = t(UiText::ClaudeLabel);
    let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
        painter.status_field(area.width, label)
    });

    Some((spot, area))
}

impl MessageLine {
    /// Над полем - курсор текста, нажатия считаются в символ; остальное нажатие клавиш не берёт.
    pub(super) fn under(&self, at: Point, views: &ViewReader) -> HitInfo {
        let Some((spot, area)) = field_and_line(views) else {
            return HitInfo::default();
        };
        let x = at.x - area.left as f64;
        let y = (at.y - area.top as f64) as f32;
        let rect = spot.rect;
        let inside = (rect.left..rect.right()).contains(&(x as f32))
            && (rect.top as f32..rect.top as f32 + rect.height as f32).contains(&y);
        if !inside {
            return HitInfo {
                keeps_focus: true,
                ..HitInfo::default()
            };
        }
        let by = (views.fonts(), views.style().scale);

        HitInfo {
            spot: HitSpot::Text,
            cursor_icon: CursorIcon::Text,
            click_group: (
                0,
                pepe_ui::draw::parts::char_at_x(by, spot, self.field.input(), x),
            ),
            ..HitInfo::default()
        }
    }

    pub(super) fn paint(&self, (style, views): (&UiStyle, &ViewReader), out: &mut DrawList) {
        let Some(area) = area(views) else {
            return;
        };
        let hovered = views.hovered_spot(&MESSAGE_LINE) == Some(HitSpot::Text);
        let (label, input) = (t(UiText::ClaudeLabel), self.field.input());
        out.part(area, |out| {
            let mut painter = Painter {
                out,
                style,
                fonts: views.fonts(),
            };
            painter.status_prompt((area.width, area.height), label, input, hovered);
        });
    }
}
