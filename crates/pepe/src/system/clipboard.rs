//! Буфер обмена: запись и чтение по порядку просьб, метка строк, скопированных без выделения.

use pepe_lib::infra::clipboard::{Clipboard, ClipboardHandle};

/// Текст буфера обмена.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipboardText {
    pub text: String,
    /// Строки курсоров, скопированные без выделения: вставляются целыми строками.
    pub whole_lines: bool,
}

impl From<String> for ClipboardText {
    fn from(text: String) -> Self {
        ClipboardText {
            text,
            whole_lines: false,
        }
    }
}

/// Итог чтения: `None` - вставлять нечего, отказ - словами системы.
pub type ClipboardRead = Result<Option<ClipboardText>, String>;
/// Ожидание ответа на просьбу прочитать буфер; на любом потоке.
pub type ClipboardReadFn = Box<dyn FnOnce() -> ClipboardRead + Send>;

#[derive(Default)]
pub(crate) struct SystemClipboard {
    clipboard: Clipboard,
    /// Последние скопированные строки: то же в буфере - значит, в нём они.
    lines: Option<String>,
}

impl SystemClipboard {
    pub(crate) fn copy(
        &mut self,
        ClipboardText {
            text,
            whole_lines: lines,
        }: ClipboardText,
    ) {
        self.lines = lines.then(|| text.clone());
        self.clipboard.copy(text);
    }

    /// Просьба прочитать встаёт за прежними записями сразу, следующие записи её не обгонят.
    pub(crate) fn paste(&self) -> ClipboardReadFn {
        let (reader, known) = (self.clipboard.reader(), self.lines.clone());

        Box::new(move || {
            let text = reader.read()?;
            let lines = text.is_some() && text == known;

            Ok(text.map(|text| ClipboardText {
                text,
                whole_lines: lines,
            }))
        })
    }

    pub(crate) fn link(&self) -> ClipboardHandle {
        self.clipboard.link()
    }

    /// Другая программа положила в буфер `text`.
    #[cfg(test)]
    pub(crate) fn set_from_outside(&mut self, text: &str) {
        self.clipboard.copy(text.to_owned());
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> Option<&str> {
        self.clipboard.text()
    }
}
