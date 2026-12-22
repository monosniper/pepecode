//! Подписи поверх окна: ширина у границы, которую тянут, и подсказка места под указателем.

use pepe_ui::{
    draw::{DrawList, Face, TooltipLabel, UiStyle, divider, layout::DividerState},
    text::{Phrase, UiText, t},
};

use super::view::{PANE_CORNERS, Split, TOOLTIP, WindowLayout};
use super::{DEFAULT_PANEL_WIDTH, DIVIDERS};
use crate::exec::{
    ViewReader,
    input::{HitSpot, TooltipText},
    view::Tooltip,
};

/// Рисует границу, которая под указателем или которую тянут. Пока тянут, рядом видна ширина того,
/// что левее неё.
pub(super) fn paint_dividers(style: &UiStyle, views: &ViewReader, out: &mut DrawList) {
    let Some((window_layout, split)) = views
        .read::<WindowLayout>(&())
        .zip(views.read::<Split>(&()))
    else {
        return;
    };
    let (hovered_spot, captured_spot) = (
        views.hovered_spot(&PANE_CORNERS),
        views.captured_source(&PANE_CORNERS),
    );
    let is_active = |(_, spot): &(_, HitSpot)| [hovered_spot, captured_spot].contains(&Some(*spot));
    let dividers = window_layout.dividers.into_iter().zip(DIVIDERS);
    let dividers = dividers.filter_map(|(rect, spot)| Some((rect?, spot)));
    for (rect, spot) in dividers.filter(is_active) {
        let left_width = window_layout.columns[0].width as f32 / style.scale.ui;
        let (width, hint) = match spot {
            HitSpot::PanelDivider => (
                split.panel,
                Phrase::SplitTo(DEFAULT_PANEL_WIDTH).to_string(),
            ),
            _ => (left_width, t(UiText::SplitEven).to_owned()),
        };
        let width = format!("{} px", width.round());
        let label = TooltipLabel {
            face: Face::Mono,
            text: &width,
            hint: &hint,
        };
        let (state, label) = match captured_spot {
            Some(_) => (DividerState::Drag, Some(label)),
            None => (DividerState::Hovered, None),
        };
        divider(out, (style, views.fonts()), rect, state, label);
    }
}

/// Рисует подсказку места под указателем: у кнопки справа, строку - снизу.
pub(super) fn paint_tooltip(style: &UiStyle, views: &ViewReader, out: &mut DrawList) {
    let Some(tooltip) = views.read::<Tooltip>(&()).and_then(Option::as_ref) else {
        return;
    };
    let window = views.place(&TOOLTIP).map(|(_, place)| place.rect.area());
    let (anchor, fonts) = (tooltip.anchor.area(), views.fonts());
    let face = Face::Caption;
    match &tooltip.text {
        TooltipText::Button { name, action } => {
            let shortcut = action.map_or("", |action| style.keys.get(action));
            let hint = match shortcut {
                "" => String::new(),
                shortcut => format!("· {shortcut}"),
            };
            let label = TooltipLabel {
                face,
                text: name,
                hint: &hint,
            };
            label.draw_beside(out, style, fonts, anchor);
        }
        TooltipText::Text(text) => {
            let label = TooltipLabel {
                face,
                text,
                hint: "",
            };
            label.draw_below(out, style, fonts, anchor, window.unwrap_or(anchor));
        }
    }
}
