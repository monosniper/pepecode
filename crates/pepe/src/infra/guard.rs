//! Предохранитель от череды паник; запуск потоков, перехват и журнал паник - `pepe_lib::infra::guard`.

use std::{
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub(crate) use pepe_lib::infra::guard::*;

use crate::text::{Text, t};

/// Предохранитель: столько паник за `SPAN` - выход.
const PANIC_LIMIT: usize = 3;
const SPAN: Duration = Duration::from_secs(10);

/// Предел эффектов на одно событие цикла: больше - цикл сообщений, обработка как паника события.
const EFFECT_LIMIT: usize = 10_000;

/// Предохранитель границы событий: череда паник подряд - выход, а не бесконечные сбои.
#[derive(Default)]
pub struct PanicCounter(Vec<Instant>);

impl PanicCounter {
    /// Отмечает панику в `now`; `true` - третья за 10 с.
    pub fn register_panic(&mut self, now: Instant) -> bool {
        self.0.retain(|&at| now.duration_since(at) < SPAN);
        self.0.push(now);

        self.0.len() >= PANIC_LIMIT
    }
}

/// Предохранитель цикла событий, ошибка, с которой цикл завершается, и выход без ошибки:
/// цикл читает их после каждого события; счёт эффектов события; потоки, которые ждёт выход.
#[derive(Default)]
pub(crate) struct Fuse {
    panics: PanicCounter,
    error: Option<Box<dyn std::error::Error>>,
    leaving: bool,
    effects: usize,
    threads: Vec<JoinHandle<()>>,
}

impl Fuse {
    /// Началось событие цикла: его эффекты считаются с нуля.
    pub(crate) fn event_began(&mut self) {
        self.effects = 0;
    }

    /// Исполняется ещё один эффект события; `false` - предел превышен, счёт снова с нуля
    /// (эффекты обработки этой паники считаются отдельно).
    pub(crate) fn spend(&mut self) -> bool {
        self.effects += 1;
        if self.effects <= EFFECT_LIMIT {
            return true;
        }
        log!("больше {EFFECT_LIMIT} эффектов за событие: цикл сообщений");
        self.effects = 0;

        false
    }

    /// Паника в `now`; `true` - череда: ошибка выхода поставлена.
    pub(crate) fn panicked(&mut self, now: Instant) -> bool {
        if !self.panics.register_panic(now) {
            return false;
        }
        log!("три паники за 10 с: выход");
        self.error
            .get_or_insert_with(|| t(Text::PanicSeries).into());

        true
    }

    /// Ошибка выхода; первая остаётся.
    pub(crate) fn fail(&mut self, error: Box<dyn std::error::Error>) {
        self.error.get_or_insert(error);
    }

    /// Окно закрывается после этого события.
    pub(crate) fn leave(&mut self) {
        self.leaving = true;
    }

    pub(crate) fn leaving(&self) -> bool {
        self.leaving
    }

    /// Выход дождётся этого потока.
    pub(crate) fn join_on_exit(&mut self, thread: JoinHandle<()>) {
        self.threads.push(thread);
    }

    pub(crate) fn join_threads(&mut self) {
        for thread in self.threads.drain(..) {
            // Упавший поток уже в журнале.
            let _ = thread.join();
        }
    }

    /// Пора выходить с ошибкой.
    pub(crate) fn tripped(&self) -> bool {
        self.error.is_some()
    }

    pub(crate) fn error(&self) -> Option<&dyn std::error::Error> {
        self.error.as_deref()
    }

    pub(crate) fn into_outcome(self) -> Result<(), Box<dyn std::error::Error>> {
        self.error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_counter_trips_on_the_third_panic_within_ten_seconds() {
        let start = Instant::now();
        let mut counter = PanicCounter::default();
        assert!(!counter.register_panic(start));
        assert!(!counter.register_panic(start + Duration::from_secs(5)));
        // Первая паника вышла из окна в 10 с.
        assert!(!counter.register_panic(start + Duration::from_secs(12)));
        assert!(counter.register_panic(start + Duration::from_secs(13)));
    }
}
