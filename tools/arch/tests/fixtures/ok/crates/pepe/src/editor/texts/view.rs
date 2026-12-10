//! Чтение Texts.

impl super::Texts {
    pub(crate) fn count(&self) -> usize {
        self.opened()
    }
}
