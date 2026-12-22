//! Паники, которые подстраивают сценарии: до кода компонента, перед каждым его обращением к
//! исполнителю и при возврате. Вне тестов функции ничего не делают.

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

    /// Паника в вызове `method` компонента, `call_number`-м по счёту с нуля. Точка `checkpoint`
    /// стоит до кода компонента (0), перед `n`-м обращением к исполнителю (`n`) или при возврате
    /// (на единицу больше числа обращений).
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

    pub fn inject(injected: Option<InjectedPanic>) {
        INJECTED.set(injected);
        CALLS.set(0);
        CHECKPOINTS_LEFT.set(None);
    }

    /// Подстроенная паника, которая ещё не сработала.
    pub fn pending() -> Option<InjectedPanic> {
        INJECTED.get()
    }

    /// Сколько раз вызван метод, для которого подстроена паника.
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
        method: ComponentCall,
        run: impl FnOnce() -> R,
    ) -> R {
        let _reset = ResetOnDrop;
        if let Some(injected) = INJECTED
            .get()
            .filter(|it| (it.component, it.method) == (component, method))
        {
            let call_number = CALLS.replace(CALLS.get() + 1);
            if call_number == injected.call_number {
                CHECKPOINTS_LEFT.set(Some(injected.checkpoint));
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
            checkpoints_left => {
                CHECKPOINTS_LEFT.set(checkpoints_left.map(|checkpoints_left| checkpoints_left - 1))
            }
        }
    }

    /// Точка посреди доставки, у которой своё имя в `ComponentCall`.
    pub(in crate::exec) fn checkpoint_at(component: ComponentId, method: ComponentCall) {
        if let Some(injected) = INJECTED
            .get()
            .filter(|it| (it.component, it.method) == (component, method))
        {
            let call_number = CALLS.replace(CALLS.get() + 1);
            if (call_number, 0) == (injected.call_number, injected.checkpoint) {
                panic_now();
            }
        }
    }

    fn panic_now() -> ! {
        let next_panic = INJECTED.get().filter(|injected| injected.times > 1);
        inject(next_panic.map(|injected| InjectedPanic {
            times: injected.times - 1,
            ..injected
        }));
        // Без сообщения в поток ошибок: перебор точек паникует тысячи раз.
        std::panic::resume_unwind(Box::new("паника сценария"));
    }
}
