//! Точки паники сценариев: до кода компонента, перед каждым его обращением к исполнителю, при
//! возврате. Вне тестов - пусто.

use super::{At, Part};

#[cfg(not(test))]
pub(super) fn call<R>(_: Part, _: At, run: impl FnOnce() -> R) -> R {
    run()
}

#[cfg(not(test))]
pub(super) fn tick() {}

#[cfg(not(test))]
pub(super) fn point(_: Part, _: At) {}

#[cfg(test)]
pub use armed::*;

#[cfg(test)]
mod armed {
    use std::cell::Cell;

    use super::{At, Part};

    /// Паника в `call`-м по счёту вызове `at` компонента: 0 - до его кода, `n` - перед `n`-м
    /// обращением, на единицу больше обращений - при возврате.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Bomb {
        pub part: Part,
        pub at: At,
        pub call: usize,
        pub step: usize,
        /// Сколько раз подряд.
        pub times: usize,
    }

    thread_local! {
        static BOMB: Cell<Option<Bomb>> = const { Cell::new(None) };
        static CALLS: Cell<usize> = const { Cell::new(0) };
        static LEFT: Cell<Option<usize>> = const { Cell::new(None) };
    }

    pub fn arm(bomb: Option<Bomb>) {
        BOMB.set(bomb);
        CALLS.set(0);
        LEFT.set(None);
    }

    /// Бомба, которая ещё не сработала.
    pub fn armed() -> Option<Bomb> {
        BOMB.get()
    }

    /// Сколько вызовов пары заложенной бомбы было.
    pub fn calls() -> usize {
        CALLS.get()
    }

    struct Off;

    impl Drop for Off {
        fn drop(&mut self) {
            LEFT.set(None);
        }
    }

    pub(in crate::exec) fn call<R>(part: Part, at: At, run: impl FnOnce() -> R) -> R {
        let _off = Off;
        if let Some(bomb) = BOMB.get().filter(|it| (it.part, it.at) == (part, at)) {
            let call = CALLS.replace(CALLS.get() + 1);
            if call == bomb.call {
                LEFT.set(Some(bomb.step));
            }
        }
        if LEFT.get() == Some(0) {
            blow();
        }
        let result = run();
        tick();

        result
    }

    pub(in crate::exec) fn tick() {
        match LEFT.get() {
            Some(1) => blow(),
            left => LEFT.set(left.map(|left| left - 1)),
        }
    }

    /// Именованная точка посреди доставки.
    pub(in crate::exec) fn point(part: Part, at: At) {
        if let Some(bomb) = BOMB.get().filter(|it| (it.part, it.at) == (part, at)) {
            let call = CALLS.replace(CALLS.get() + 1);
            if (call, 0) == (bomb.call, bomb.step) {
                blow();
            }
        }
    }

    fn blow() -> ! {
        let again = BOMB.get().filter(|bomb| bomb.times > 1);
        arm(again.map(|bomb| Bomb {
            times: bomb.times - 1,
            ..bomb
        }));
        // Без сообщения в поток ошибок: перебор точек роняет тысячи раз.
        std::panic::resume_unwind(Box::new("паника сценария"));
    }
}
