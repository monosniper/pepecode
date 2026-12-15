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

/// Ответ службы; согласие - только `Chosen`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply<R> {
    Chosen(R),
    /// Вопрос снят без выбора.
    Withdrawn,
    /// Отвечающий сброшен.
    Gone,
}

/// Право ответить на вопрос; не копируется, последний ответ его поглощает.
pub struct Asker<S: Service> {
    id: AskId,
    owner: Part,
    reply: Arc<dyn Fn(Reply<S::Reply>) -> Msg + Send + Sync>,
    service: PhantomData<fn(S)>,
}

impl<S: Service> Asker<S> {
    pub(super) fn new(
        id: AskId,
        owner: Part,
        reply: Arc<dyn Fn(Reply<S::Reply>) -> Msg + Send + Sync>,
    ) -> Self {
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

    pub(super) fn answered(self, reply: Reply<S::Reply>) -> (AskId, Msg) {
        (self.id, (self.reply)(reply))
    }
}

impl<S: Service> Debug for Asker<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Asker({:?}, {:?})", self.id, self.owner)
    }
}
