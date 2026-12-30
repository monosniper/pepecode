//! Вопросы компонентам-службам: вопрос, ответ и право на него ответить.

use std::{fmt::Debug, marker::PhantomData, sync::Arc};

use super::{Component, ComponentId, Msg};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct QuestionId(pub(super) u64);

impl From<QuestionId> for u64 {
    fn from(id: QuestionId) -> Self {
        id.0
    }
}

/// Компонент, который отвечает на вопросы.
pub trait Service: Component {
    type Question: Send;
    type Reply: 'static;

    fn question_msg(question: Self::Question, responder: Responder<Self>) -> Self::Msg;
    /// Сообщение о том, что вопрос отменён и ответа на него не ждут.
    fn withdrawn_msg(id: QuestionId) -> Self::Msg;
}

/// Чем кончился вопрос. Согласие - только `Answered`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply<R> {
    Answered(R),
    /// Вопрос отменён без ответа.
    Withdrawn,
    /// Отвечающий компонент запаниковал и сброшен.
    ServiceReset,
}

pub(super) type ReplyFn<R> = Arc<dyn Fn(Reply<R>) -> Msg + Send + Sync>;

/// Право ответить на вопрос. Не копируется: последний ответ его забирает.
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
