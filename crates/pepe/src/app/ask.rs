//! Вопросы между компонентами: билет спрашивающего, право ответа отвечающего, отметка
//! заказчика у службы и ждущие ответа билеты.

use std::{collections::HashMap, fmt::Debug, marker::PhantomData};

use super::{Answer, Part, component::Component};

/// Билет вопроса: его держит спрашивающий `from` (номер `id` - свой), ответ несёт его же.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Ticket {
    id: u64,
    from: Part,
    to: Part,
}

/// Право ответить на вопрос, заданный компоненту `C`: уходит полем в его сообщение. Не `Clone`:
/// последний ответ его поглощает.
#[derive(Debug)]
pub(crate) struct Asker<C> {
    part: Part,
    ticket: Ticket,
    to: PhantomData<fn() -> C>,
}

impl<C> Asker<C> {
    /// Вопрос задал `part`.
    pub(crate) fn is_from(&self, part: Part) -> bool {
        self.part == part
    }

    /// Тот же спрашивающий, что у `other`.
    pub(crate) fn same_part(&self, other: &Asker<C>) -> bool {
        self.part == other.part
    }

    /// Право ответа на вопрос с билетом `ticket`.
    pub(crate) fn of(&self, ticket: Ticket) -> bool {
        self.ticket == ticket
    }
}

/// Право ответа брошено без последнего ответа: ждущий его спрашивающий - ошибка сценария.
#[cfg(test)]
impl<C> Drop for Asker<C> {
    fn drop(&mut self) {
        super::harness::dropped(self.ticket);
    }
}

/// Заказчик обязательства у службы; строит только `Fx::by`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct By {
    part: Part,
}

impl By {
    /// Обязательство взял `part`.
    pub(crate) fn is(&self, part: Part) -> bool {
        self.part == part
    }
}

/// Часть текста сеанса от её владельца (`Texts`, `Panes`, `Files`, `Layout`); чья часть - по
/// билету.
#[derive(Debug)]
pub(crate) enum PartAnswer {
    Part(Vec<u8>),
}

/// Ответа нет: тип ответа компонента, которого не спрашивают.
#[derive(Debug)]
pub(crate) enum Never {}

/// Сообщения компонента. `answered` - ответ по билету как сообщение спрашивающему
/// (`<X>Msg::Answered`); `None` - компонент не спрашивает.
pub(crate) trait Message: Debug + Send + Sized + 'static {
    fn answered(ticket: Ticket, answer: Answer) -> Option<Self>;
}

/// Билеты, ждущие ответа, и что спрашивающий помнит о каждом.
#[derive(Debug)]
pub(crate) struct Pending<T>(HashMap<Ticket, T>);

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Pending(HashMap::new())
    }
}

impl<T> Pending<T> {
    pub(crate) fn wait(&mut self, ticket: Ticket, ask: T) {
        self.0.insert(ticket, ask);
    }

    /// Что помнится о ждущих билетах.
    pub(crate) fn asks(&self) -> impl Iterator<Item = &T> {
        self.0.values()
    }

    /// Ждущий билет, о котором помнится подходящее под `wanted`.
    pub(crate) fn find(&self, wanted: impl Fn(&T) -> bool) -> Option<Ticket> {
        (self.0.iter())
            .find(|(_, ask)| wanted(ask))
            .map(|(ticket, _)| *ticket)
    }

    /// Ждущие билеты и что помнится о каждом.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&Ticket, &mut T)> {
        self.0.iter_mut()
    }

    /// Что помнится о билете ответа; `None` - билет неизвестен, ответ отбрасывается.
    pub(crate) fn get(&self, ticket: Ticket) -> Option<&T> {
        let known = self.0.get(&ticket);
        if known.is_none() {
            unknown(ticket);
        }

        known
    }

    /// Последний ответ или снятие вопроса: билет больше не ждёт.
    pub(crate) fn take(&mut self, ticket: Ticket) -> Option<T> {
        let known = self.0.remove(&ticket);
        if known.is_none() {
            unknown(ticket);
        }

        known
    }

    /// `Reset(part)`: ответа от сброшенного больше не будет.
    pub(crate) fn forget(&mut self, part: Part) {
        self.0.retain(|ticket, _| ticket.to != part);
    }

    pub(crate) fn waits_on(&self, part: Part) -> bool {
        self.0.keys().any(|ticket| ticket.to == part)
    }
}

/// Ответ по билету, которого спрашивающий не держит: журнал, в сценарии - ошибка (3.4).
fn unknown(ticket: Ticket) {
    log!("ответ по неизвестному билету {ticket:?}");
    #[cfg(test)]
    super::harness::broken(format!("ответ по неизвестному билету {ticket:?}"));
}

/// Вопрос компоненту `A` от `from`; `id` - следующий номер билета спрашивающего.
pub(super) fn ask<A: Component>(from: Part, id: u64) -> (Ticket, Asker<A>) {
    let ticket = Ticket {
        id,
        from,
        to: A::PART,
    };
    let asker = Asker {
        part: from,
        ticket,
        to: PhantomData,
    };

    (ticket, asker)
}

/// Кому и по какому билету ответ.
pub(super) fn address<C>(asker: &Asker<C>) -> (Part, Ticket) {
    (asker.part, asker.ticket)
}

/// Последний ответ по `asker` дан: его конец - не брошенный вопрос.
#[cfg(test)]
pub(super) fn spent<C>(asker: &Asker<C>) {
    super::harness::answered(asker.ticket);
}

pub(super) fn by(part: Part) -> By {
    By { part }
}
