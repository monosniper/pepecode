//! Доставка: с чем и каким вызовом исполнитель обращается к компоненту.

use super::{ComponentId, Event, Msg, ViewId, watches};
use crate::exec::{ComponentCall, Input, view::AreaId};

pub(in crate::exec) enum Delivery<'e> {
    Msg(Msg),
    Event(&'e Event),
    Changed(&'e [ViewId]),
    Input(&'e AreaId, Input),
    Deadline,
    Reset,
}

impl Delivery<'_> {
    /// Вызов компонента, которым она доставляется. У сброса его нет: сценарии паник при нём не
    /// вызывают.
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

    /// Виды, о смене которых она сообщает компоненту `component`.
    pub(in crate::exec) fn view_ids(&self, component: ComponentId) -> Vec<ViewId> {
        let Delivery::Changed(view_ids) = self else {
            return Vec::new();
        };

        view_ids
            .iter()
            .filter(|view_id| watches(component, view_id))
            .cloned()
            .collect()
    }
}
