//! Подписки: источник, конец у World, открытие.

use std::sync::{Arc, Weak, mpsc::Sender};

use super::{Finish, Lane, Process, RequestId};
use crate::{exec::Msg, world::World};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SubId(u64);

/// Источник подписки.
pub trait Stream: Send + 'static {
    type Item: Send + 'static;

    fn open(self, world: &dyn World, feed: Feed<Self::Item>);
}

/// Конец подписки у `World`: каждое значение уходит хозяину сообщением.
pub struct Feed<T> {
    id: SubId,
    send: Arc<dyn Fn(T) + Send + Sync>,
}

impl<T> Clone for Feed<T> {
    fn clone(&self) -> Self {
        Feed {
            id: self.id,
            send: self.send.clone(),
        }
    }
}

impl<T> Feed<T> {
    pub fn id(&self) -> SubId {
        self.id
    }

    pub fn send(&self, item: T) {
        (self.send)(item);
    }
}

/// Пришедшее от `World` само.
pub(in crate::exec) enum Arrival {
    /// Значение подписки: сообщение хозяину.
    Item(SubId, Msg),
    /// Ответ на отправленный вопрос.
    Reply(RequestId, Finish),
    /// Шаг работы с ходом: сообщение хозяину, пока работа не снята и не кончена.
    Step(RequestId, Msg),
}

/// Подписка: живёт, пока живо значение.
#[derive(Debug)]
pub struct Sub {
    id: SubId,
    _alive: Arc<()>,
}

type Open = Box<dyn FnOnce(&dyn World, Sender<Arrival>)>;

pub(in crate::exec) struct Opening {
    pub(super) id: SubId,
    pub(super) alive: Weak<()>,
    pub(super) open: Open,
}

impl Sub {
    pub fn id(&self) -> SubId {
        self.id
    }

    /// Полоса процесса.
    pub fn lane(&self) -> Lane {
        Lane::Server(Process(self.id))
    }

    pub(in crate::exec) fn open<S: Stream>(
        number: u64,
        stream: S,
        item: impl Fn(S::Item) -> Msg + Send + Sync + 'static,
    ) -> (Sub, Opening) {
        let (id, alive) = (SubId(number), Arc::new(()));
        let weak = Arc::downgrade(&alive);
        let open = move |world: &dyn World, sender: Sender<Arrival>| {
            let send = Arc::new(move |it| {
                // Исполнителя нет: слушать некому.
                let _ = sender.send(Arrival::Item(id, item(it)));
            });
            stream.open(world, Feed { id, send });
        };

        (
            Sub { id, _alive: alive },
            Opening {
                id,
                alive: weak,
                open: Box::new(open),
            },
        )
    }
}
