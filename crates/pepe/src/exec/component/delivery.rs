//! Что доставляется компоненту и каким вызовом.

use super::{ComponentId, Event, Msg, ViewId, watches};
use crate::exec::{ComponentCall, Input, view::AreaId};

/// Что доставляется компоненту.
pub(in crate::exec) enum Delivery<'e> {
    Msg(Msg),
    Event(&'e Event),
    Changed(&'e [ViewId]),
    Input(&'e AreaId, Input),
    Deadline,
    Reset,
}

impl Delivery<'_> {
    /// Вызов, которым она доставляется; сброс точкой паники не бывает.
    pub(in crate::exec) fn component_call(&self) -> Option<ComponentCall> {
        match self {
            Delivery::Msg(_) => Some(ComponentCall::Handle),
            Delivery::Event(_) => Some(ComponentCall::OnEvent),
            Delivery::Changed(_) => Some(ComponentCall::Changed),
            Delivery::Input(..) => Some(ComponentCall::Input),
            Delivery::Deadline => Some(ComponentCall::Deadline),
            Delivery::Reset => None,
        }
    }

    /// Экземпляры, о которых она говорит компоненту `component`.
    pub(in crate::exec) fn view_ids(&self, component: ComponentId) -> Vec<ViewId> {
        let Delivery::Changed(keys) = self else {
            return Vec::new();
        };

        keys.iter()
            .filter(|key| watches(component, key))
            .cloned()
            .collect()
    }
}
