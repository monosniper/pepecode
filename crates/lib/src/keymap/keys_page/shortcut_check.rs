//! Проверка сочетания, которое пользователь записал для действия: оно свободно, занято, перекрыто
//! или запрещено.

use pepe_ui::{
    keys::{Context, KeyAction, Shortcut},
    text::Phrase,
};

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
    let forbidden = |error: BindError| ShortcutCheck::Forbidden(error.phrase(action).to_string());
    let Some(row) = changeable(action) else {
        return forbidden(BindError::NotChangeable(action));
    };
    let table = keymap.table();
    // В части контекстов действия сочетание бывает отдано другому: назначить его заново можно.
    let is_assigned_in =
        |context| keymap::exact_in(&table, shortcut, context).is_some_and(|it| it == action);
    if !row.contexts.is_empty() && row.contexts.iter().all(|&context| is_assigned_in(context)) {
        return ShortcutCheck::AlreadyAssigned;
    }
    let mut shortcuts = keymap.shortcuts(action);
    match shortcuts.get_mut(slot) {
        Some(assigned) => *assigned = shortcut,
        None => shortcuts.push(shortcut),
    }
    match keymap.clone().set(action, shortcuts) {
        // Соперников бывает несколько, по одному в каждом контексте действия: они собраны ниже.
        Err(BindError::Collision { .. }) | Ok(()) => {}
        Err(error) => return forbidden(error),
    }
    let others: Vec<_> = (table.iter())
        .filter(|binding| binding.shortcut == shortcut && binding.act != action)
        .collect();
    let mut conflicting_actions: Vec<KeyAction> = Vec::new();
    for binding in (others.iter()).filter(|binding| row.contexts.contains(&binding.context)) {
        if !conflicting_actions.contains(&binding.act) {
            conflicting_actions.push(binding.act);
        }
    }
    if !conflicting_actions.is_empty() {
        return ShortcutCheck::Collision(conflicting_actions);
    }
    for binding in &others {
        for &context in row.contexts {
            let (context_name, other_name) = (context, binding.act);
            if is_outer_context(context, binding.context, shortcut) {
                let inner_note = Phrase::WorksHere {
                    context: context_name,
                    act: other_name,
                };
                return ShortcutCheck::Overlap(inner_note.to_string());
            }
            if is_outer_context(binding.context, context, shortcut) {
                let outer_note = Phrase::WorksThere {
                    context: binding.context,
                    act: other_name,
                };
                return ShortcutCheck::Overlap(outer_note.to_string());
            }
        }
    }
    let neighbor = others.first().map(|binding| {
        Phrase::NeighborHas {
            context: binding.context,
            act: binding.act,
        }
        .to_string()
    });

    ShortcutCheck::Free(neighbor)
}
