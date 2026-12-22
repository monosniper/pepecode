//! Итог сочетания, записанного действию: свободно, занято, перекрыто или запрещено.

use pepe_ui::keys::{Context, KeyAction, Shortcut};
use pepe_ui::text::{Phrase, UiText, t};

use super::ShortcutCheck;
use crate::keymap::{self, BindError, Bindings, changeable};

/// Лежит ли контекст `far` выше `near` по вложенности для сочетания `shortcut`.
fn is_outer_context(near: Context, far: Context, shortcut: Shortcut) -> bool {
    let mut context = keymap::parent(near, shortcut);
    while let Some(up) = context {
        if up == far {
            return true;
        }
        context = keymap::parent(up, shortcut);
    }

    false
}

/// Итог сочетания `shortcut`, записанного действию `act` на место `slot`.
pub fn verdict(
    keymap: &Bindings,
    act: KeyAction,
    slot: usize,
    shortcut: Shortcut,
) -> ShortcutCheck {
    let Some(row) = changeable(act) else {
        return ShortcutCheck::Forbidden(Phrase::FixedAct(&act.name()).to_string());
    };
    let mut shortcuts = keymap.shortcuts(act);
    if shortcuts.contains(&shortcut) {
        return ShortcutCheck::AlreadyAssigned;
    }
    match shortcuts.get_mut(slot) {
        Some(place) => *place = shortcut,
        None => shortcuts.push(shortcut),
    }
    match keymap.clone().set(act, shortcuts) {
        Err(BindError::TakenByFixed(recorded, context)) => {
            let locked = Phrase::LockedShortcut {
                shortcut: &recorded,
                context: &context.name(),
            };
            return ShortcutCheck::Forbidden(locked.to_string());
        }
        Err(BindError::TypesText(..)) => {
            return ShortcutCheck::Forbidden(t(UiText::TypesText).into());
        }
        Err(BindError::Collision { first, .. }) => return ShortcutCheck::Collision(first),
        Err(BindError::NotChangeable(act)) => {
            return ShortcutCheck::Forbidden(Phrase::FixedAct(&act.name()).to_string());
        }
        Ok(()) => {}
    }
    let table = keymap.table();
    let others: Vec<_> = (table.iter())
        .filter(|bound| bound.shortcut == shortcut && bound.act != act)
        .collect();
    if let Some(bound) = (others.iter()).find(|bound| row.contexts.contains(&bound.context)) {
        return ShortcutCheck::Collision(bound.act);
    }
    for bound in &others {
        for &context in row.contexts {
            let (near, other) = (context.name(), bound.act.name());
            if is_outer_context(context, bound.context, shortcut) {
                let here = Phrase::WorksHere {
                    context: &near,
                    act: &other,
                };
                return ShortcutCheck::Overlap(here.to_string());
            }
            if is_outer_context(bound.context, context, shortcut) {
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
