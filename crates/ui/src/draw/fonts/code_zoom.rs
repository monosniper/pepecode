//! Во сколько раз код крупнее шрифта интерфейса (`Face::Code`). Значение одно на процесс, потому
//! что высоту строки кода спрашивают и без шрифтов (`line_height`). В тестах оно своё у каждого
//! потока: иначе размер кода одного теста менял бы кадры соседнего.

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
