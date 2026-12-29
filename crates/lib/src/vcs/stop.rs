//! Просьба остановить команду git. Команду, которая только загружает, прерывают сразу, а с начала
//! записи рабочей копии, индекса или веток просьба уже ничего не прерывает.

use std::{
    cell::RefCell,
    sync::{Arc, Weak},
};

/// Право попросить команду остановиться.
pub struct StopSwitch(Arc<()>);

impl StopSwitch {
    /// Просит остановиться; если запись уже началась, просьба ничего не меняет.
    pub fn stop(self) {
        drop(self.0);
    }
}

/// Сторона команды: просили ли её остановиться.
pub struct StopSignal {
    switch: Weak<()>,
    /// Занято с начала записи: пока оно занято, команда нужна.
    started_change: RefCell<Option<Arc<()>>>,
}

pub fn stop_signal() -> (StopSwitch, StopSignal) {
    let switch = Arc::new(());
    let signal = StopSignal {
        switch: Arc::downgrade(&switch),
        started_change: RefCell::new(None),
    };

    (StopSwitch(switch), signal)
}

impl StopSignal {
    pub fn is_needed(&self) -> bool {
        self.switch.strong_count() > 0
    }

    /// Начинает запись, если остановиться ещё не просили: после этого просьба её не прервёт.
    /// Просьба и начало записи не могут разминуться: действует то, что случилось раньше.
    pub fn start_change(&self) -> bool {
        let started_change = self.switch.upgrade();
        let is_started = started_change.is_some();
        *self.started_change.borrow_mut() = started_change;

        is_started
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_before_the_change_prevents_it() {
        let (switch, signal) = stop_signal();
        assert!(signal.is_needed());
        switch.stop();
        assert!(!signal.is_needed());
        assert!(!signal.start_change());
        assert!(!signal.is_needed());
    }

    #[test]
    fn stop_after_the_start_of_the_change_does_nothing() {
        let (switch, signal) = stop_signal();
        assert!(signal.start_change());
        switch.stop();
        assert!(signal.is_needed());
        assert!(signal.start_change(), "запись уже идёт");
    }
}
