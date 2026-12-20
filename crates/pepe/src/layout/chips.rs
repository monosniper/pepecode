//! Ярлыки раскладки: ширина у тянущейся границы, подсказка места.

use pepe_ui::{
    draw::base::BorderDrag,
    draw::{Chip, Display, Face, Look, splitter},
    text::{Phrase, Text, t},
};

use super::view::{EDGES, LABEL, Rooms, Split};
use super::{GRIPS, WIDTH};
use crate::exec::{
    Seen,
    input::{Source, TipText},
    view::Tip,
};

/// Граница под указателем или пока её тянут; тогда рядом ширина того, что левее.
pub(super) fn borders(look: &Look, seen: &Seen, out: &mut Display) {
    let Some((rooms, split)) = seen.see::<Rooms>(&()).zip(seen.see::<Split>(&())) else {
        return;
    };
    let (hot, held) = (seen.hot(&EDGES), seen.grabbed(&EDGES));
    let lit = |(_, grip): &(_, Source)| [hot, held].contains(&Some(*grip));
    let gaps = rooms.gaps.into_iter().zip(GRIPS);
    let gaps = gaps.filter_map(|(gap, grip)| Some((gap?, grip)));
    for (gap, grip) in gaps.filter(lit) {
        let left = rooms.columns[0].width as f32 / look.scale.ui;
        let (width, hint) = match grip {
            Source::Grip => (split.panel, Phrase::SplitTo(WIDTH).to_string()),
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
pub(super) fn label(look: &Look, seen: &Seen, out: &mut Display) {
    let Some(tip) = seen.see::<Tip>(&()).and_then(Option::as_ref) else {
        return;
    };
    let window = seen.place(&LABEL).map(|(_, place)| place.rect.area());
    let (spot, fonts) = (tip.spot.area(), seen.fonts());
    let face = Face::Caption;
    match &tip.text {
        TipText::Button { name, act } => {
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
        TipText::Text(text) => {
            let chip = Chip {
                face,
                text,
                hint: "",
            };
            chip.below(out, look, fonts, spot, window.unwrap_or(spot));
        }
    }
}
