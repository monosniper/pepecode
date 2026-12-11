//! Чтение `Texts` для старого пути ввода и кадра.

use super::Texts;

impl Texts {
    /// Правится ли показанный текст: область не закрыта экраном настроек, текст правится.
    pub(crate) fn editable(&self) -> bool {
        (self.shown.as_deref()).is_some_and(|path| !self.covered && self.edits(path))
    }
}
