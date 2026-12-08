//! Рабочий поток с очередью просьб: ждёт просьбу, забирает все накопившиеся за прошлую работу,
//! сводит их в список дел и делает по одному.

use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use crate::proxy::Closed;

/// Запускает рабочий поток и отдаёт его очередь, см. `serve`.
pub fn worker<T: Send + 'static, J>(
    merge: impl FnMut(Vec<T>) -> Vec<J> + Send + 'static,
    work: impl FnMut(J) -> Result<(), Closed> + Send + 'static,
) -> Sender<T> {
    let (sender, queue) = mpsc::channel();
    thread::spawn(move || serve(&queue, merge, work));

    sender
}

/// Цикл рабочего потока: пачку накопившихся просьб сводит `merge`, дела делает `work`. Конец -
/// очередь закрыта или `work` отдал `Closed` (итог некому принять).
pub fn serve<T, J>(
    queue: &Receiver<T>,
    mut merge: impl FnMut(Vec<T>) -> Vec<J>,
    mut work: impl FnMut(J) -> Result<(), Closed>,
) {
    while let Ok(first) = queue.recv() {
        let all = std::iter::once(first).chain(queue.try_iter()).collect();
        for job in merge(all) {
            if work(job).is_err() {
                return;
            }
        }
    }
}

/// Последняя просьба о каждом предмете (`same` - об одном ли), от пришедшей позже всех: это
/// почти всегда то, что на экране сейчас.
pub fn newest_first<T>(asks: Vec<T>, same: impl Fn(&T, &T) -> bool) -> Vec<T> {
    let mut kept: Vec<T> = Vec::new();
    for ask in asks.into_iter().rev() {
        if !kept.iter().any(|known| same(known, &ask)) {
            kept.push(ask);
        }
    }

    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_ask_goes_first_once_per_item() {
        let asks = vec![("a", 1), ("b", 2), ("a", 3), ("c", 4)];
        let order = newest_first(asks, |one, other| one.0 == other.0);
        let order: Vec<_> = order.into_iter().map(|(_, number)| number).collect();
        assert_eq!(order, [4, 3, 2]);
    }

    #[test]
    fn serve_merges_queued_asks_and_stops_when_closed() {
        let (sender, queue) = mpsc::channel();
        for ask in [1, 2, 3, 2] {
            sender.send(ask).unwrap();
        }
        drop(sender);
        let mut done = Vec::new();
        serve(
            &queue,
            |all| newest_first(all, |a, b| a == b),
            |ask| {
                done.push(ask);
                Ok(())
            },
        );
        assert_eq!(done, [2, 3, 1]);

        let (sender, queue) = mpsc::channel();
        sender.send(1).unwrap();
        sender.send(2).unwrap();
        let mut done = Vec::new();
        serve(
            &queue,
            |all| all,
            |ask| {
                done.push(ask);
                Err(Closed)
            },
        );
        assert_eq!(done, [1]);
    }
}
