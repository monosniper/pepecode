//! Чтение итога проверки окружения для раздела "Окружение" экрана настроек и тестов.

use super::Need;
use crate::platform::environment::Requirement;

impl Need {
    /// Итог проверки окружения; `None` - проверки ещё не было.
    pub(crate) fn surveyed(&self) -> Option<&[Requirement]> {
        self.needs.as_deref()
    }
}
