//! Строка сообщения Claude: поле ввода, которое показывается на месте строки статуса.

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

/// Действия, которые отправляют сообщение; удержание клавиши их не повторяет.
pub(super) const SEND_ACTIONS: &[KeyAction] = &[
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];
const LINE_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ LINE_ACTIONS.len() + field::ACTS.len() }>(&[LINE_ACTIONS, field::ACTS]);

pub(super) struct MessageLine {
    /// Номер строки с начала работы: по нему содержимое буфера обмена попадает в ту строку, которая
    /// его запросила.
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
            actions: ACTIONS,
            no_repeat: SEND_ACTIONS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: false,
                keeps_focus: true,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<Place> for MessageLine {
    /// Занимает всю строку статуса.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let status = views.place(&STATUS_AREA);

        status.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}

/// Прямоугольник строки в окне, если она видна.
fn line_rect(views: &ViewReader) -> Option<PixelRect> {
    let rect = views.place(&MESSAGE_LINE)?.1.rect;

    Some(rect.area()).filter(|area| area.width > 0 && area.height > 0)
}

/// Раскладка поля внутри строки и прямоугольник строки в окне.
pub(super) fn field_and_line(views: &ViewReader) -> Option<(FieldLayout, PixelRect)> {
    let line_rect = line_rect(views)?;
    let label = t(UiText::ClaudeLabel);
    let field_layout = with_measuring_pen(views.style(), views.fonts(), |painter| {
        painter.status_field(line_rect.width, label)
    });

    Some((field_layout, line_rect))
}

impl MessageLine {
    /// Над полем указатель текстовый, а повторные нажатия считаются по символу под ним. Щелчок мимо
    /// поля фокус не отбирает.
    pub(super) fn hit_test(&self, point: Point, views: &ViewReader) -> HitInfo {
        let Some((field_layout, line_rect)) = field_and_line(views) else {
            return HitInfo::default();
        };
        let x = point.x - line_rect.left as f64;
        let y = (point.y - line_rect.top as f64) as f32;
        let rect = field_layout.rect;
        let is_inside = (rect.left..rect.right()).contains(&(x as f32))
            && (rect.top as f32..rect.top as f32 + rect.height as f32).contains(&y);
        if !is_inside {
            return HitInfo {
                keeps_focus: true,
                ..HitInfo::default()
            };
        }
        let fonts_and_scale = (views.fonts(), views.style().scale);

        HitInfo {
            spot: HitSpot::Text,
            cursor_icon: CursorIcon::Text,
            click_group: (
                0,
                pepe_ui::draw::parts::char_at_x(
                    fonts_and_scale,
                    field_layout,
                    self.field.input(),
                    x,
                ),
            ),
            ..HitInfo::default()
        }
    }

    pub(super) fn paint(&self, (style, views): (&UiStyle, &ViewReader), out: &mut DrawList) {
        let Some(line_rect) = line_rect(views) else {
            return;
        };
        let hovered = views.hovered_spot(&MESSAGE_LINE) == Some(HitSpot::Text);
        let (label, input) = (t(UiText::ClaudeLabel), self.field.input());
        out.part(line_rect, |out| {
            let mut painter = Painter {
                out,
                style,
                fonts: views.fonts(),
            };
            painter.status_prompt((line_rect.width, line_rect.height), label, input, hovered);
        });
    }
}
