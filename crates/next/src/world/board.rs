//! Буфер обмена: запись и чтение по порядку просьб, метка строк, скопированных без выделения.

use pepe_lib::infra::clipboard::{Clipboard, Link};

/// Текст буфера обмена.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub text: String,
    /// Строки курсоров, скопированные без выделения: вставляются целыми строками.
    pub lines: bool,
}

impl From<String> for Clip {
    fn from(text: String) -> Self {
        Clip { text, lines: false }
    }
}

/// Итог чтения: `None` - вставлять нечего, отказ - словами системы.
pub type Pasted = Result<Option<Clip>, String>;
/// Ожидание ответа на просьбу прочитать буфер; на любом потоке.
pub type Pasting = Box<dyn FnOnce() -> Pasted + Send>;

#[derive(Default)]
pub(crate) struct Board {
    clipboard: Clipboard,
    /// Последние скопированные строки: то же в буфере - значит, в нём они.
    lines: Option<String>,
}

impl Board {
    pub(crate) fn copy(&mut self, Clip { text, lines }: Clip) {
        self.lines = lines.then(|| text.clone());
        self.clipboard.copy(text);
    }

    /// Просьба прочитать встаёт за прежними записями сразу, следующие записи её не обгонят.
    pub(crate) fn paste(&self) -> Pasting {
        let (reader, known) = (self.clipboard.reader(), self.lines.clone());

        Box::new(move || {
            let text = reader.read()?;
            let lines = text.is_some() && text == known;

            Ok(text.map(|text| Clip { text, lines }))
        })
    }

    pub(crate) fn link(&self) -> Link {
        self.clipboard.link()
    }

    /// Другая программа положила в буфер `text`.
    #[cfg(test)]
    pub(crate) fn foreign(&mut self, text: &str) {
        self.clipboard.copy(text.to_owned());
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> Option<&str> {
        self.clipboard.text()
    }
}
