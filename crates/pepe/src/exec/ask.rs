//! Запрос ответа у компонента-службы: вопрос, спрашивающий, ответ.

use std::{fmt::Debug, marker::PhantomData, sync::Arc};

use super::{Component, ComponentId, Msg};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct QuestionId(pub(super) u64);

/// Компонент, который отвечает на вопросы.
pub trait Service: Component {
    type Question: Send;
    type Reply: 'static;

    fn question_msg(question: Self::Question, responder: Responder<Self>) -> Self::Msg;
    /// Вопрос отменён: отвечать некому.
    fn withdrawn_msg(id: QuestionId) -> Self::Msg;
}

/// Ответ службы; согласие - только `Answered`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply<R> {
    Answered(R),
    /// Вопрос отменён без ответа.
    Withdrawn,
    /// Отвечающий сброшен.
    ServiceReset,
}

pub(super) type ReplyFn<R> = Arc<dyn Fn(Reply<R>) -> Msg + Send + Sync>;

/// Право ответить на вопрос; не копируется, последний ответ его поглощает.
pub struct Responder<S: Service> {
    pub(super) id: QuestionId,
    component: ComponentId,
    pub(super) reply: ReplyFn<S::Reply>,
    service: PhantomData<fn(S)>,
}

impl<S: Service> Responder<S> {
    pub(super) fn new(id: QuestionId, responder: ComponentId, reply: ReplyFn<S::Reply>) -> Self {
        Responder {
            id,
            component: responder,
            reply,
            service: PhantomData,
        }
    }

    pub fn id(&self) -> QuestionId {
        self.id
    }

    pub fn component(&self) -> ComponentId {
        self.component
    }
}

impl<S: Service> Debug for Responder<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Responder({:?}, {:?})", self.id, self.component)
    }
}
