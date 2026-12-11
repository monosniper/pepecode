//! Чтение `Disk` для кадра и тестов: вопрос о файле показанного текста.

use crate::files::disk::Disk;
use crate::files::disk::changes::{Question, ask};

impl Disk {
    /// Вопрос о файле показанного текста, если на диске с ним что-то случилось.
    pub(crate) fn question(&self) -> Option<Question> {
        let path = self.shown.as_ref()?;
        let (disk, doc) = (self.asked.get(path)?, self.docs.get(path)?);
        let name = (path.file_name()).map(|name| name.to_string_lossy().into_owned());

        Some(ask(*disk, doc.dirty, name.unwrap_or_default()))
    }

    /// Выбранная кнопка вопроса о файле; `None` - основная.
    pub(crate) fn answer_at(&self) -> Option<usize> {
        self.answer_at
    }
}
