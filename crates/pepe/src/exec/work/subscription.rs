//! Подписки: источник значений, отправка их владельцу и открытие подписки.

use std::sync::{Arc, Weak, mpsc::Sender};

use super::{FinishFn, ProcessQueue, RequestId, WorkQueue};
use crate::{exec::Msg, system::System};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SubscriptionId(u64);

impl From<SubscriptionId> for u64 {
    fn from(id: SubscriptionId) -> Self {
        id.0
    }
}

/// Откуда подписка берёт значения.
pub trait SubscriptionSource: Send + 'static {
    type Item: Send + 'static;

    fn open(self, system: &dyn System, sender: SubscriptionSender<Self::Item>);
}

/// Отправитель значений подписки у `System`: каждое приходит владельцу сообщением.
pub struct SubscriptionSender<T> {
    id: SubscriptionId,
    send: Arc<dyn Fn(T) + Send + Sync>,
}

impl<T> Clone for SubscriptionSender<T> {
    fn clone(&self) -> Self {
        SubscriptionSender {
            id: self.id,
            send: self.send.clone(),
        }
    }
}

impl<T> SubscriptionSender<T> {
    /// Отправитель без исполнителя: значения получает `send`.
    #[cfg(test)]
    pub fn new(number: u64, send: impl Fn(T) + Send + Sync + 'static) -> Self {
        SubscriptionSender {
            id: SubscriptionId(number),
            send: Arc::new(send),
        }
    }

    pub fn id(&self) -> SubscriptionId {
        self.id
    }

    pub fn send(&self, item: T) {
        (self.send)(item);
    }
}

/// То, что приходит от `System` не как итог работы.
pub(in crate::exec) enum BackgroundMessage {
    /// Значение подписки: сообщение владельцу.
    Item(SubscriptionId, Msg),
    /// Ответ на отправленный вопрос.
    Reply(RequestId, FinishFn),
    /// Шаг работы `Query::with_progress`: сообщение владельцу, пока работа не отменена и не
    /// кончена.
    Progress(RequestId, Msg),
}

/// Подписка. Действует, пока владелец хранит это значение.
#[derive(Debug)]
pub struct Subscription {
    id: SubscriptionId,
    _alive: Arc<()>,
}

type OpenFn = Box<dyn FnOnce(&dyn System, Sender<BackgroundMessage>)>;

pub(in crate::exec) struct NewSubscription {
    pub(super) id: SubscriptionId,
    pub(super) alive: Weak<()>,
    pub(super) open: OpenFn,
}

impl Subscription {
    pub fn id(&self) -> SubscriptionId {
        self.id
    }

    /// Очередь вопросов и уведомлений процессу подписки.
    pub fn queue(&self) -> WorkQueue {
        WorkQueue::Process(ProcessQueue(self.id))
    }

    pub(in crate::exec) fn open<S: SubscriptionSource>(
        number: u64,
        source: S,
        make_msg: impl Fn(S::Item) -> Msg + Send + Sync + 'static,
    ) -> (Subscription, NewSubscription) {
        let (id, alive) = (SubscriptionId(number), Arc::new(()));
        let weak_alive = Arc::downgrade(&alive);
        let open = move |system: &dyn System, sender: Sender<BackgroundMessage>| {
            let send = Arc::new(move |item| {
                // Ошибка значит, что исполнителя уже нет.
                let _ = sender.send(BackgroundMessage::Item(id, make_msg(item)));
            });
            source.open(system, SubscriptionSender { id, send });
        };

        (
            Subscription { id, _alive: alive },
            NewSubscription {
                id,
                alive: weak_alive,
                open: Box::new(open),
            },
        )
    }
}
