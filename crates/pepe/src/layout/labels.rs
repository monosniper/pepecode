//! Ярлыки раскладки: ширина у тянущейся границы, подсказка места.

use pepe_ui::{
    draw::{DrawList, Face, TooltipLabel, UiStyle, layout::DividerState, splitter},
    text::{Phrase, UiText, t},
};

use super::view::{LABEL, PANE_CORNERS, Split, WindowLayout};
use super::{DEFAULT_PANEL_WIDTH, DIVIDERS};
use crate::exec::{
    ViewReader,
    input::{InputSource, TooltipText},
    view::Tooltip,
};

/// Граница под указателем или пока её тянут; тогда рядом ширина того, что левее.
pub(super) fn paint_dividers(look: &UiStyle, seen: &ViewReader, out: &mut DrawList) {
    let Some((rooms, split)) = seen.read::<WindowLayout>(&()).zip(seen.read::<Split>(&())) else {
        return;
    };
    let (hot, held) = (
        seen.hovered_source(&PANE_CORNERS),
        seen.captured_source(&PANE_CORNERS),
    );
    let lit = |(_, grip): &(_, InputSource)| [hot, held].contains(&Some(*grip));
    let gaps = rooms.dividers.into_iter().zip(DIVIDERS);
    let gaps = gaps.filter_map(|(gap, grip)| Some((gap?, grip)));
    for (gap, grip) in gaps.filter(lit) {
        let left = rooms.columns[0].width as f32 / look.scale.ui;
        let (width, hint) = match grip {
            InputSource::DragHandle => (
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
        let (grip, chip) = match held {
            Some(_) => (DividerState::Drag, Some(chip)),
            None => (DividerState::Hovered, None),
        };
        splitter(out, (look, seen.fonts()), gap, grip, chip);
    }
}

/// Подсказка места под указателем: у кнопки справа, строка - снизу.
pub(super) fn paint_tooltip(look: &UiStyle, seen: &ViewReader, out: &mut DrawList) {
    let Some(tip) = seen.read::<Tooltip>(&()).and_then(Option::as_ref) else {
        return;
    };
    let window = seen.place(&LABEL).map(|(_, place)| place.rect.area());
    let (spot, fonts) = (tip.anchor.area(), seen.fonts());
    let face = Face::Caption;
    match &tip.text {
        TooltipText::Button { name, action: act } => {
            let key = act.map_or("", |act| look.keys.get(act));
            let hint = match key {
                "" => String::new(),
                key => format!("· {key}"),
            };
            let chip = TooltipLabel {
                face,
                text: name,
                hint: &hint,
            };
            chip.draw_beside(out, look, fonts, spot);
        }
        TooltipText::Text(text) => {
            let chip = TooltipLabel {
                face,
                text,
                hint: "",
            };
            chip.draw_below(out, look, fonts, spot, window.unwrap_or(spot));
        }
    }
}
