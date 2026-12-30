//! Буфер обмена: запись, чтение и память о том, что скопированы целые строки.

use pepe_lib::infra::{
    clipboard::{Clipboard, ClipboardHandle},
    failure::Failure,
};

#[derive(Clone, Debug, PartialEq)]
pub struct ClipboardText {
    pub text: String,
    /// Скопировано без выделения, целыми строками: так же и вставляется.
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

/// Итог чтения; `None` - вставлять нечего, ошибка - текст отказа системы.
pub type ClipboardRead = Result<Option<ClipboardText>, Failure>;
/// Ждёт ответа на просьбу прочитать буфер. Вызывать можно на любом потоке.
pub type ClipboardReadFn = Box<dyn FnOnce() -> ClipboardRead + Send>;

#[derive(Default)]
pub(crate) struct SystemClipboard {
    clipboard: Clipboard,
    /// Последнее, что скопировано целыми строками. Если в буфере тот же текст, значит, это оно и
    /// есть.
    copied_lines: Option<String>,
}

impl SystemClipboard {
    pub(crate) fn copy(&mut self, ClipboardText { text, whole_lines }: ClipboardText) {
        self.copied_lines = whole_lines.then(|| text.clone());
        self.clipboard.copy(text);
    }

    /// Просит прочитать буфер. Просьба встаёт в очередь сразу за прежними записями, и следующие
    /// записи её не обгонят.
    pub(crate) fn paste(&self) -> ClipboardReadFn {
        let (reader, copied_lines) = (self.clipboard.reader(), self.copied_lines.clone());

        Box::new(move || {
            let text = reader.read()?;
            let whole_lines = text.is_some() && text == copied_lines;

            Ok(text.map(|text| ClipboardText { text, whole_lines }))
        })
    }

    pub(crate) fn link(&self) -> ClipboardHandle {
        self.clipboard.link()
    }

    /// Изображает, что другая программа положила в буфер `text`.
    #[cfg(test)]
    pub(crate) fn set_from_outside(&mut self, text: &str) {
        self.clipboard.copy(text.to_owned());
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> Option<&str> {
        self.clipboard.text()
    }
}
