//! Итог сочетания, записанного действию: свободно, занято, перекрыто или запрещено.

use pepe_ui::keys::{Context, KeyAction, Shortcut};
use pepe_ui::text::{Phrase, UiText, t};

use super::{Verdict, row};
use crate::keymap::{self, Bindings, Refusal};

/// Лежит ли контекст `far` выше `near` по вложенности для сочетания `stroke`.
fn above(near: Context, far: Context, stroke: Shortcut) -> bool {
    let mut context = keymap::parent(near, stroke);
    while let Some(up) = context {
        if up == far {
            return true;
        }
        context = keymap::parent(up, stroke);
    }

    false
}

/// Итог сочетания `stroke`, записанного действию `act` на место `slot`.
pub fn verdict(keymap: &Bindings, act: KeyAction, slot: usize, stroke: Shortcut) -> Verdict {
    let Some(row) = row(act) else {
        return Verdict::Forbidden(Phrase::FixedAct(&act.name()).to_string());
    };
    let mut strokes = keymap.strokes(act);
    if strokes.contains(&stroke) {
        return Verdict::Same;
    }
    match strokes.get_mut(slot) {
        Some(place) => *place = stroke,
        None => strokes.push(stroke),
    }
    match keymap.clone().set(act, strokes) {
        Err(Refusal::Locked(stroke, context)) => {
            let locked = Phrase::LockedStroke {
                stroke: &stroke,
                context: &context.name(),
            };
            return Verdict::Forbidden(locked.to_string());
        }
        Err(Refusal::Types(..)) => return Verdict::Forbidden(t(UiText::TypesText).into()),
        Err(Refusal::Collision { first, .. }) => return Verdict::Collision(first),
        Err(Refusal::Fixed(act)) => {
            return Verdict::Forbidden(Phrase::FixedAct(&act.name()).to_string());
        }
        Ok(()) => {}
    }
    let table = keymap.table();
    let others: Vec<_> = (table.iter())
        .filter(|bound| bound.stroke == stroke && bound.act != act)
        .collect();
    if let Some(bound) = (others.iter()).find(|bound| row.contexts.contains(&bound.context)) {
        return Verdict::Collision(bound.act);
    }
    for bound in &others {
        for &context in row.contexts {
            let (near, other) = (context.name(), bound.act.name());
            if above(context, bound.context, stroke) {
                let here = Phrase::WorksHere {
                    context: &near,
                    act: &other,
                };
                return Verdict::Overlap(here.to_string());
            }
            if above(bound.context, context, stroke) {
                let there = Phrase::WorksThere {
                    context: &bound.context.name(),
                    act: &other,
                };
                return Verdict::Overlap(there.to_string());
            }
        }
    }
    let neighbor = others.first().map(|bound| {
        Phrase::NeighborHas {
            context: &bound.context.name(),
            act: &bound.act.name(),
        }
        .to_string()
    });

    Verdict::Free(neighbor)
}
