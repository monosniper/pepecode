//! Счётчики работы для тестов: сколько раз построена каждая раскладка и сколько строк текста
//! разложено заново. Счёт свой у потока и есть только в тестовой сборке (`cfg(test)` или
//! возможность `drawn`); в редакторе вызовы пусты.

/// Раскладка, которую считают.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CountedLayout {
    Settings,
    /// Строки таблицы клавиш на экране настроек.
    KeysTable,
    /// Окошко вопроса.
    Dialog,
    TabBar,
    /// Ряды текста редактора.
    CodeRows,
}

#[cfg_attr(not(any(test, feature = "drawn")), allow(unused_variables))]
#[inline(always)]
pub fn count_layout(layout: CountedLayout) {
    #[cfg(any(test, feature = "drawn"))]
    counts::update(|counts| *counts.layouts.entry(layout).or_default() += 1);
}

/// Строка разложена, а не взята из кэша.
#[inline(always)]
pub(super) fn count_laid_line() {
    #[cfg(any(test, feature = "drawn"))]
    counts::update(|counts| counts.laid_lines += 1);
}

#[cfg(any(test, feature = "drawn"))]
pub use counts::{WorkCounts, take_work_counts};

#[cfg(any(test, feature = "drawn"))]
mod counts {
    use std::{cell::RefCell, collections::BTreeMap};

    use super::CountedLayout;

    #[derive(Debug, Default)]
    pub struct WorkCounts {
        pub layouts: BTreeMap<CountedLayout, usize>,
        pub laid_lines: usize,
    }

    thread_local! {
        static COUNTS: RefCell<WorkCounts> = RefCell::default();
    }

    pub(super) fn update(change: impl FnOnce(&mut WorkCounts)) {
        COUNTS.with_borrow_mut(change);
    }

    /// Счёт с прошлого вызова.
    pub fn take_work_counts() -> WorkCounts {
        COUNTS.take()
    }
}
