//! Что доставляется компоненту и каким вызовом.

use super::{Event, KeyRef, Msg, Part, watches};
use crate::exec::{At, Input, view::AreaId};

/// Что доставляется компоненту.
pub(in crate::exec) enum Delivery<'e> {
    Msg(Msg),
    Event(&'e Event),
    Changed(&'e [KeyRef]),
    Input(&'e AreaId, Input),
    Deadline,
    Reset,
}

impl Delivery<'_> {
    /// Вызов, которым она доставляется; сброс точкой паники не бывает.
    pub(in crate::exec) fn point(&self) -> Option<At> {
        match self {
            Delivery::Msg(_) => Some(At::Handle),
            Delivery::Event(_) => Some(At::On),
            Delivery::Changed(_) => Some(At::Changed),
            Delivery::Input(..) => Some(At::Input),
            Delivery::Deadline => Some(At::Deadline),
            Delivery::Reset => None,
        }
    }

    /// Экземпляры, о которых она говорит компоненту `part`.
    pub(in crate::exec) fn keys(&self, part: Part) -> Vec<KeyRef> {
        let Delivery::Changed(keys) = self else {
            return Vec::new();
        };

        keys.iter()
            .filter(|key| watches(part, key))
            .cloned()
            .collect()
    }
}
