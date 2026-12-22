//! Проверка сочетания, которое пользователь записал для действия: оно свободно, занято, перекрыто
//! или запрещено.

use pepe_ui::keys::{Context, KeyAction, Shortcut};
use pepe_ui::text::{Phrase, UiText, t};

use super::ShortcutCheck;
use crate::keymap::{self, BindError, Bindings, changeable};

/// Лежит ли контекст `outer` выше `inner` по вложенности для сочетания `shortcut`.
fn is_outer_context(inner: Context, outer: Context, shortcut: Shortcut) -> bool {
    let mut context = keymap::parent(inner, shortcut);
    while let Some(ancestor) = context {
        if ancestor == outer {
            return true;
        }
        context = keymap::parent(ancestor, shortcut);
    }

    false
}

/// Проверяет сочетание `shortcut`, записанное действию `action` на место `slot`.
pub fn verdict(
    keymap: &Bindings,
    action: KeyAction,
    slot: usize,
    shortcut: Shortcut,
) -> ShortcutCheck {
    let Some(row) = changeable(action) else {
        return ShortcutCheck::Forbidden(Phrase::FixedAct(&action.name()).to_string());
    };
    let mut shortcuts = keymap.shortcuts(action);
    if shortcuts.contains(&shortcut) {
        return ShortcutCheck::AlreadyAssigned;
    }
    match shortcuts.get_mut(slot) {
        Some(assigned) => *assigned = shortcut,
        None => shortcuts.push(shortcut),
    }
    match keymap.clone().set(action, shortcuts) {
        Err(BindError::TakenByFixed(taken_shortcut, context)) => {
            let reason = Phrase::LockedShortcut {
                shortcut: &taken_shortcut,
                context: &context.name(),
            };
            return ShortcutCheck::Forbidden(reason.to_string());
        }
        Err(BindError::TypesText(..)) => {
            return ShortcutCheck::Forbidden(t(UiText::TypesText).into());
        }
        Err(BindError::Collision { first, .. }) => return ShortcutCheck::Collision(first),
        Err(BindError::NotChangeable(action)) => {
            return ShortcutCheck::Forbidden(Phrase::FixedAct(&action.name()).to_string());
        }
        Ok(()) => {}
    }
    let table = keymap.table();
    let others: Vec<_> = (table.iter())
        .filter(|binding| binding.shortcut == shortcut && binding.act != action)
        .collect();
    if let Some(binding) = (others.iter()).find(|binding| row.contexts.contains(&binding.context)) {
        return ShortcutCheck::Collision(binding.act);
    }
    for binding in &others {
        for &context in row.contexts {
            let (context_name, other_name) = (context.name(), binding.act.name());
            if is_outer_context(context, binding.context, shortcut) {
                let inner_note = Phrase::WorksHere {
                    context: &context_name,
                    act: &other_name,
                };
                return ShortcutCheck::Overlap(inner_note.to_string());
            }
            if is_outer_context(binding.context, context, shortcut) {
                let outer_note = Phrase::WorksThere {
                    context: &binding.context.name(),
                    act: &other_name,
                };
                return ShortcutCheck::Overlap(outer_note.to_string());
            }
        }
    }
    let neighbor = others.first().map(|binding| {
        Phrase::NeighborHas {
            context: &binding.context.name(),
            act: &binding.act.name(),
        }
        .to_string()
    });

    ShortcutCheck::Free(neighbor)
}
