//! Подписки: источник, конец у `System`, открытие.

use std::sync::{Arc, Weak, mpsc::Sender};

use super::{FinishFn, ProcessQueue, RequestId, WorkQueue};
use crate::{exec::Msg, system::System};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SubscriptionId(u64);

/// Источник подписки.
pub trait SubscriptionSource: Send + 'static {
    type Item: Send + 'static;

    fn open(self, system: &dyn System, feed: SubscriptionSender<Self::Item>);
}

/// Конец подписки у `System`: каждое значение уходит владельцу сообщением.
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
    pub fn id(&self) -> SubscriptionId {
        self.id
    }

    pub fn send(&self, item: T) {
        (self.send)(item);
    }
}

/// Пришедшее от `System` само.
pub(in crate::exec) enum BackgroundMessage {
    /// Значение подписки: сообщение владельцу.
    Item(SubscriptionId, Msg),
    /// Ответ на отправленный вопрос.
    Reply(RequestId, FinishFn),
    /// Шаг работы с ходом: сообщение владельцу, пока работа не отменена и не кончена.
    Progress(RequestId, Msg),
}

/// Подписка: живёт, пока живо значение.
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

    /// Очередь работ процесса.
    pub fn queue(&self) -> WorkQueue {
        WorkQueue::Process(ProcessQueue(self.id))
    }

    pub(in crate::exec) fn open<S: SubscriptionSource>(
        number: u64,
        stream: S,
        item: impl Fn(S::Item) -> Msg + Send + Sync + 'static,
    ) -> (Subscription, NewSubscription) {
        let (id, alive) = (SubscriptionId(number), Arc::new(()));
        let weak = Arc::downgrade(&alive);
        let open = move |system: &dyn System, sender: Sender<BackgroundMessage>| {
            let send = Arc::new(move |it| {
                // Исполнителя нет: слушать некому.
                let _ = sender.send(BackgroundMessage::Item(id, item(it)));
            });
            stream.open(system, SubscriptionSender { id, send });
        };

        (
            Subscription { id, _alive: alive },
            NewSubscription {
                id,
                alive: weak,
                open: Box::new(open),
            },
        )
    }
}
