//! Итог сочетания, записанного действию: свободно, занято, перекрыто или запрещено.

use pepe_ui::keys::{Context, KeyAction, Shortcut};
use pepe_ui::text::{Phrase, UiText, t};

use super::{ShortcutCheck, row};
use crate::keymap::{self, BindError, Bindings};

/// Лежит ли контекст `far` выше `near` по вложенности для сочетания `stroke`.
fn is_outer_context(near: Context, far: Context, stroke: Shortcut) -> bool {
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
pub fn verdict(keymap: &Bindings, act: KeyAction, slot: usize, stroke: Shortcut) -> ShortcutCheck {
    let Some(row) = row(act) else {
        return ShortcutCheck::Forbidden(Phrase::FixedAct(&act.name()).to_string());
    };
    let mut strokes = keymap.strokes(act);
    if strokes.contains(&stroke) {
        return ShortcutCheck::AlreadyAssigned;
    }
    match strokes.get_mut(slot) {
        Some(place) => *place = stroke,
        None => strokes.push(stroke),
    }
    match keymap.clone().set(act, strokes) {
        Err(BindError::Locked(stroke, context)) => {
            let locked = Phrase::LockedStroke {
                stroke: &stroke,
                context: &context.name(),
            };
            return ShortcutCheck::Forbidden(locked.to_string());
        }
        Err(BindError::Types(..)) => return ShortcutCheck::Forbidden(t(UiText::TypesText).into()),
        Err(BindError::Collision { first, .. }) => return ShortcutCheck::Collision(first),
        Err(BindError::Fixed(act)) => {
            return ShortcutCheck::Forbidden(Phrase::FixedAct(&act.name()).to_string());
        }
        Ok(()) => {}
    }
    let table = keymap.table();
    let others: Vec<_> = (table.iter())
        .filter(|bound| bound.stroke == stroke && bound.act != act)
        .collect();
    if let Some(bound) = (others.iter()).find(|bound| row.contexts.contains(&bound.context)) {
        return ShortcutCheck::Collision(bound.act);
    }
    for bound in &others {
        for &context in row.contexts {
            let (near, other) = (context.name(), bound.act.name());
            if is_outer_context(context, bound.context, stroke) {
                let here = Phrase::WorksHere {
                    context: &near,
                    act: &other,
                };
                return ShortcutCheck::Overlap(here.to_string());
            }
            if is_outer_context(bound.context, context, stroke) {
                let there = Phrase::WorksThere {
                    context: &bound.context.name(),
                    act: &other,
                };
                return ShortcutCheck::Overlap(there.to_string());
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

    ShortcutCheck::Free(neighbor)
}
