//! Размер кода к размеру шрифта интерфейса (`Face::Code`). Общий на процесс: высоту строки кода
//! спрашивают и без отрисовщика (`line_height`). В тестах - свой у потока: редакторы соседних
//! тестов живут в одном процессе, и размер кода одного менял бы кадры другого.

use std::sync::atomic::{AtomicU32, Ordering};

const USUAL: u32 = 1.0_f32.to_bits();

#[cfg(not(any(test, feature = "drawn")))]
fn with<R>(work: impl FnOnce(&AtomicU32) -> R) -> R {
    static ZOOM: AtomicU32 = AtomicU32::new(USUAL);

    work(&ZOOM)
}

#[cfg(any(test, feature = "drawn"))]
fn with<R>(work: impl FnOnce(&AtomicU32) -> R) -> R {
    thread_local! {
        static ZOOM: AtomicU32 = const { AtomicU32::new(USUAL) };
    }

    ZOOM.with(work)
}

pub(super) fn get() -> f32 {
    f32::from_bits(with(|zoom| zoom.load(Ordering::Relaxed)))
}

/// Задаёт размер `zoom`; `false` - он такой и был.
pub(super) fn set(zoom: f32) -> bool {
    let bits = zoom.to_bits();

    with(|known| known.swap(bits, Ordering::Relaxed)) != bits
}
