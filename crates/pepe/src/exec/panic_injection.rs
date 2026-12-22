//! Точки паники сценариев: до кода компонента, перед каждым его обращением к исполнителю, при
//! возврате. Вне тестов - пусто.

use super::{ComponentCall, ComponentId};

#[cfg(not(test))]
pub(super) fn call<R>(_: ComponentId, _: ComponentCall, run: impl FnOnce() -> R) -> R {
    run()
}

#[cfg(not(test))]
pub(super) fn checkpoint() {}

#[cfg(not(test))]
pub(super) fn checkpoint_at(_: ComponentId, _: ComponentCall) {}

#[cfg(test)]
pub use enabled::*;

#[cfg(test)]
mod enabled {
    use std::cell::Cell;

    use super::{ComponentCall, ComponentId};

    /// Паника в `call_number`-м по счёту вызове `method` компонента: 0 - до его кода, `n` - перед `n`-м
    /// обращением, на единицу больше обращений - при возврате.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct InjectedPanic {
        pub component: ComponentId,
        pub method: ComponentCall,
        pub call_number: usize,
        pub checkpoint: usize,
        /// Сколько раз подряд.
        pub times: usize,
    }

    thread_local! {
        static INJECTED: Cell<Option<InjectedPanic>> = const { Cell::new(None) };
        static CALLS: Cell<usize> = const { Cell::new(0) };
        static CHECKPOINTS_LEFT: Cell<Option<usize>> = const { Cell::new(None) };
    }

    pub fn inject(bomb: Option<InjectedPanic>) {
        INJECTED.set(bomb);
        CALLS.set(0);
        CHECKPOINTS_LEFT.set(None);
    }

    /// Подстроенная паника, которая ещё не сработала.
    pub fn pending() -> Option<InjectedPanic> {
        INJECTED.get()
    }

    /// Сколько вызовов пары подстроенной паники было.
    pub fn calls() -> usize {
        CALLS.get()
    }

    struct ResetOnDrop;

    impl Drop for ResetOnDrop {
        fn drop(&mut self) {
            CHECKPOINTS_LEFT.set(None);
        }
    }

    pub(in crate::exec) fn call<R>(
        component: ComponentId,
        at: ComponentCall,
        run: impl FnOnce() -> R,
    ) -> R {
        let _off = ResetOnDrop;
        if let Some(bomb) = INJECTED
            .get()
            .filter(|it| (it.component, it.method) == (component, at))
        {
            let call = CALLS.replace(CALLS.get() + 1);
            if call == bomb.call_number {
                CHECKPOINTS_LEFT.set(Some(bomb.checkpoint));
            }
        }
        if CHECKPOINTS_LEFT.get() == Some(0) {
            panic_now();
        }
        let result = run();
        checkpoint();

        result
    }

    pub(in crate::exec) fn checkpoint() {
        match CHECKPOINTS_LEFT.get() {
            Some(1) => panic_now(),
            left => CHECKPOINTS_LEFT.set(left.map(|left| left - 1)),
        }
    }

    /// Именованная точка посреди доставки.
    pub(in crate::exec) fn checkpoint_at(component: ComponentId, at: ComponentCall) {
        if let Some(bomb) = INJECTED
            .get()
            .filter(|it| (it.component, it.method) == (component, at))
        {
            let call = CALLS.replace(CALLS.get() + 1);
            if (call, 0) == (bomb.call_number, bomb.checkpoint) {
                panic_now();
            }
        }
    }

    fn panic_now() -> ! {
        let again = INJECTED.get().filter(|bomb| bomb.times > 1);
        inject(again.map(|bomb| InjectedPanic {
            times: bomb.times - 1,
            ..bomb
        }));
        // Без сообщения в поток ошибок: перебор точек паникует тысячи раз.
        std::panic::resume_unwind(Box::new("паника сценария"));
    }
}
