//! Размер кода к размеру шрифта интерфейса (`Face::Code`). Общий на процесс: высоту строки кода
//! спрашивают и без отрисовщика (`line_height`). В тестах - свой у потока: редакторы соседних
//! тестов живут в одном процессе, и размер кода одного менял бы кадры другого.

use std::sync::atomic::{AtomicU32, Ordering};

const DEFAULT_ZOOM_BITS: u32 = 1.0_f32.to_bits();

#[cfg(not(any(test, feature = "drawn")))]
fn with<R>(work: impl FnOnce(&AtomicU32) -> R) -> R {
    static ZOOM: AtomicU32 = AtomicU32::new(DEFAULT_ZOOM_BITS);

    work(&ZOOM)
}

#[cfg(any(test, feature = "drawn"))]
fn with<R>(work: impl FnOnce(&AtomicU32) -> R) -> R {
    thread_local! {
        static ZOOM: AtomicU32 = const { AtomicU32::new(DEFAULT_ZOOM_BITS) };
    }

    ZOOM.with(work)
}

pub(super) fn get() -> f32 {
    f32::from_bits(with(|zoom| zoom.load(Ordering::Relaxed)))
}
