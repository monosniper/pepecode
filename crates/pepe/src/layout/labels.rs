//! Ярлыки раскладки: ширина у тянущейся границы, подсказка места.

use pepe_ui::{
    draw::{Chip, Display, Face, Look, layout::BorderDrag, splitter},
    text::{Phrase, Text, t},
};

use super::view::{EDGES, LABEL, Split, WindowLayout};
use super::{DEFAULT_PANEL_WIDTH, DIVIDERS};
use crate::exec::{
    ViewReader,
    input::{InputSource, TooltipText},
    view::Tooltip,
};

/// Граница под указателем или пока её тянут; тогда рядом ширина того, что левее.
pub(super) fn paint_dividers(look: &Look, seen: &ViewReader, out: &mut Display) {
    let Some((rooms, split)) = seen.read::<WindowLayout>(&()).zip(seen.read::<Split>(&())) else {
        return;
    };
    let (hot, held) = (seen.hovered_source(&EDGES), seen.captured_source(&EDGES));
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
            _ => (left, t(Text::SplitEven).to_owned()),
        };
        let width = format!("{} px", width.round());
        let chip = Chip {
            face: Face::Mono,
            text: &width,
            hint: &hint,
        };
        let (grip, chip) = match held {
            Some(_) => (BorderDrag::Drag, Some(chip)),
            None => (BorderDrag::Lit, None),
        };
        splitter(out, (look, seen.fonts()), gap, grip, chip);
    }
}

/// Подсказка места под указателем: у кнопки справа, строка - снизу.
pub(super) fn paint_tooltip(look: &Look, seen: &ViewReader, out: &mut Display) {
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
            let chip = Chip {
                face,
                text: name,
                hint: &hint,
            };
            chip.beside(out, look, fonts, spot);
        }
        TooltipText::Text(text) => {
            let chip = Chip {
                face,
                text,
                hint: "",
            };
            chip.below(out, look, fonts, spot, window.unwrap_or(spot));
        }
    }
}
