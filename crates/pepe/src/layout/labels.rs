//! Ярлыки раскладки: ширина у тянущейся границы, подсказка места.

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

/// Граница под указателем или пока её тянут; тогда рядом ширина того, что левее.
pub(super) fn paint_dividers(style: &UiStyle, views: &ViewReader, out: &mut DrawList) {
    let Some((rooms, split)) = views
        .read::<WindowLayout>(&())
        .zip(views.read::<Split>(&()))
    else {
        return;
    };
    let (hovered_spot, held) = (
        views.hovered_spot(&PANE_CORNERS),
        views.captured_source(&PANE_CORNERS),
    );
    let hovered = |(_, spot): &(_, HitSpot)| [hovered_spot, held].contains(&Some(*spot));
    let gaps = rooms.dividers.into_iter().zip(DIVIDERS);
    let gaps = gaps.filter_map(|(gap, spot)| Some((gap?, spot)));
    for (gap, spot) in gaps.filter(hovered) {
        let left = rooms.columns[0].width as f32 / style.scale.ui;
        let (width, hint) = match spot {
            HitSpot::PanelDivider => (
                split.panel,
                Phrase::SplitTo(DEFAULT_PANEL_WIDTH).to_string(),
            ),
            _ => (left, t(UiText::SplitEven).to_owned()),
        };
        let width = format!("{} px", width.round());
        let chip = TooltipLabel {
            face: Face::Mono,
            text: &width,
            hint: &hint,
        };
        let (state, chip) = match held {
            Some(_) => (DividerState::Drag, Some(chip)),
            None => (DividerState::Hovered, None),
        };
        divider(out, (style, views.fonts()), gap, state, chip);
    }
}

/// Подсказка места под указателем: у кнопки справа, строка - снизу.
pub(super) fn paint_tooltip(style: &UiStyle, views: &ViewReader, out: &mut DrawList) {
    let Some(tip) = views.read::<Tooltip>(&()).and_then(Option::as_ref) else {
        return;
    };
    let window = views.place(&TOOLTIP).map(|(_, place)| place.rect.area());
    let (spot, fonts) = (tip.anchor.area(), views.fonts());
    let face = Face::Caption;
    match &tip.text {
        TooltipText::Button { name, action: act } => {
            let key = act.map_or("", |act| style.keys.get(act));
            let hint = match key {
                "" => String::new(),
                key => format!("· {key}"),
            };
            let chip = TooltipLabel {
                face,
                text: name,
                hint: &hint,
            };
            chip.draw_beside(out, style, fonts, spot);
        }
        TooltipText::Text(text) => {
            let chip = TooltipLabel {
                face,
                text,
                hint: "",
            };
            chip.draw_below(out, style, fonts, spot, window.unwrap_or(spot));
        }
    }
}
