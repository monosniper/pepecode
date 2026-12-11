//! Билеты вопросов.

use std::marker::PhantomData;

pub(crate) struct Ticket {
    id: u64,
    from: Part,
    to: Part,
}

pub(crate) struct Asker<C> {
    part: Part,
    ticket: Ticket,
    of: PhantomData<C>,
}

pub(crate) struct By {
    part: Part,
}

pub(crate) enum PartAnswer {
    Part(Vec<u8>),
}

fn ask(part: Part, id: u64) -> Asker<()> {
    Asker { part, ticket: Ticket { id, to: part }, of: PhantomData }
}
