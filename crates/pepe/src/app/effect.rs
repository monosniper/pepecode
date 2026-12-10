//! Эффекты: что обработчик компонента просит сделать после себя - другому компоненту или
//! окну - и их исполнение.

use super::{App, component::Effects};

/// Просьба обработчика компонента.
pub(crate) enum Effect {
    /// Нужен кадр.
    Redraw,
}

impl App {
    /// Исполняет один эффект; возвращает эффекты, которые вызвал он сам.
    pub(super) fn execute(&mut self, effect: Effect) -> Effects {
        match effect {
            Effect::Redraw => self.redraw(),
        }

        Effects::default()
    }
}
