//! Запрос ответа у компонента-службы: вопрос, спрашивающий, ответ.

use std::{fmt::Debug, marker::PhantomData, sync::Arc};

use super::{Component, Msg, Part};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AskId(pub(super) u64);

/// Компонент, который отвечает на вопросы.
pub trait Service: Component {
    type Question: Send;
    type Reply: 'static;

    fn asked(question: Self::Question, asker: Asker<Self>) -> Self::Msg;
    /// Вопрос снят: отвечать некому.
    fn withdrawn(id: AskId) -> Self::Msg;
}

/// Ответ службы; согласие - только `Answered`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply<R> {
    Answered(R),
    /// Вопрос снят без ответа.
    Withdrawn,
    /// Отвечающий сброшен.
    Gone,
}

pub(super) type ReplyTo<R> = Arc<dyn Fn(Reply<R>) -> Msg + Send + Sync>;

/// Право ответить на вопрос; не копируется, последний ответ его поглощает.
pub struct Asker<S: Service> {
    pub(super) id: AskId,
    owner: Part,
    pub(super) reply: ReplyTo<S::Reply>,
    service: PhantomData<fn(S)>,
}

impl<S: Service> Asker<S> {
    pub(super) fn new(id: AskId, owner: Part, reply: ReplyTo<S::Reply>) -> Self {
        Asker {
            id,
            owner,
            reply,
            service: PhantomData,
        }
    }

    pub fn id(&self) -> AskId {
        self.id
    }

    pub fn owner(&self) -> Part {
        self.owner
    }
}

impl<S: Service> Debug for Asker<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Asker({:?}, {:?})", self.id, self.owner)
    }
}
