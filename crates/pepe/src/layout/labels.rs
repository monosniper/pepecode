//! Подписи поверх окна: размер у границы, которую тянут, и подсказка места под указателем.

use pepe_ui::{
    draw::{DrawList, Face, TooltipLabel, UiStyle, divider, layout::DividerState, parts::Painter},
    text::{Phrase, UiText, t},
};

use super::{
    DEFAULT_PANEL_WIDTH,
    geometry::dividers,
    view::{FilesPanelWidth, PANE_CORNERS, TOOLTIP},
};
use crate::{
    exec::{
        ViewReader,
        input::{HitSpot, TooltipText},
        view::{Tooltip, Window},
    },
    panes::view::SplitLayout,
};

/// Рисует границу, которая под указателем или которую тянут. Пока тянут, рядом виден размер того,
/// что перед ней.
pub(super) fn paint_dividers(style: &UiStyle, views: &ViewReader, out: &mut DrawList) {
    let (hovered_spot, captured_spot) = (
        views.hovered_spot(&PANE_CORNERS),
        views.captured_source(&PANE_CORNERS),
    );
    let window_width = views.read::<Window>(&()).map_or(0, |it| it.width as usize);
    for (spot, gap, _) in dividers(views) {
        if ![hovered_spot, captured_spot].contains(&Some(spot)) {
            continue;
        }
        let (size, hint) = match spot {
            HitSpot::PaneDivider(pane_after) => {
                let places = views.read::<SplitLayout>(&()).into_iter();
                let mut pane_dividers = places.flat_map(|places| &places.dividers);
                let divider = pane_dividers.find(|divider| divider.pane_after == pane_after);
                let size = divider.map_or(0, |divider| divider.sizes.0);

                (
                    size as f32 / style.scale.ui,
                    t(UiText::SplitEven).to_owned(),
                )
            }
            _ => (
                views.read::<FilesPanelWidth>(&()).copied().unwrap_or(0.0),
                Phrase::SplitTo(DEFAULT_PANEL_WIDTH).to_string(),
            ),
        };
        let size = format!("{} px", size.round());
        let label = TooltipLabel {
            face: Face::Mono,
            text: &size,
            hint: &hint,
        };
        let (state, label) = match captured_spot {
            Some(_) => (DividerState::Drag, Some(label)),
            None => (DividerState::Hovered, None),
        };
        divider(
            out,
            (style, views.fonts()),
            (gap, window_width),
            state,
            label,
        );
    }
}

/// Рисует подсказку места под указателем: у кнопки справа, строку и карточку - снизу.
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
            label.draw_beside(out, style, fonts, anchor, window.unwrap_or(anchor));
        }
        TooltipText::Text(text) => {
            let label = TooltipLabel {
                face,
                text,
                hint: "",
            };
            label.draw_below(out, style, fonts, anchor, window.unwrap_or(anchor));
        }
        TooltipText::Card(card) => {
            let painter = &mut Painter { out, style, fonts };
            card.draw_below(painter, anchor, window.unwrap_or(anchor));
        }
    }
}
