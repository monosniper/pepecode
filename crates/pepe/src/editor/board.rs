//! Буфер обмена приложения: поток обмена, кто ждёт вставки и строка, скопированная без
//! выделения.

use crate::app::PasteTarget;
use crate::app::ask::Never;
use crate::infra::clipboard::Clipboard;

#[derive(Debug, Default)]
pub(crate) struct Board {
    /// Поток буфера обмена: есть после открытия окна.
    clipboard: Option<Clipboard>,
    /// Кто ждёт ответа на запрос вставки: запросы идут по одному.
    pasting: Option<PasteTarget>,
    /// Строка, скопированная Ctrl+C или вырезанная Ctrl+X без выделения: такой же текст
    /// вставляется целой строкой над строкой курсора.
    line_copy: Option<String>,
}

impl Board {
    pub(crate) fn attach(&mut self, clipboard: Clipboard) {
        self.clipboard = Some(clipboard);
    }

    /// Останавливает поток при выходе. `false` - он ещё работает с дисплеем.
    pub(crate) fn stop(&mut self) -> bool {
        self.clipboard.as_mut().is_none_or(Clipboard::stop)
    }

    /// Поток есть: обмен возможен.
    pub(crate) fn ready(&self) -> bool {
        self.clipboard.is_some()
    }

    /// Ждёт ответа на запрос вставки.
    pub(crate) fn busy(&self) -> bool {
        self.pasting.is_some()
    }

    pub(crate) fn copy(&self, text: String) {
        if let Some(clipboard) = &self.clipboard {
            clipboard.copy(text);
        }
    }

    /// Выделенный текст - в буфер обмена: вставится как есть.
    pub(crate) fn copy_selected(&mut self, text: String) {
        self.copy(text);
        self.line_copy = None;
    }

    /// Строки курсоров - в буфер обмена: такой же текст вставится целыми строками.
    pub(crate) fn copy_lines(&mut self, text: String) {
        self.copy(text.clone());
        self.line_copy = Some(text);
    }

    /// Запрос вставки для `target`; `false` - нет потока.
    pub(crate) fn ask_paste(&mut self, target: PasteTarget) -> bool {
        let Some(clipboard) = &self.clipboard else {
            return false;
        };
        self.pasting = Some(target);
        clipboard.paste();

        true
    }

    /// Кто ждал пришедшего ответа на вставку.
    pub(crate) fn answered(&mut self) -> Option<PasteTarget> {
        self.pasting.take()
    }

    #[cfg(test)]
    pub(crate) fn wait_paste(&mut self, target: PasteTarget) {
        self.pasting = Some(target);
    }

    /// `text` скопирован строками без выделения.
    pub(crate) fn is_line_copy(&self, text: &str) -> bool {
        self.line_copy.as_deref() == Some(text)
    }
}

impl crate::app::Component for Board {
    const PART: crate::app::Part = crate::app::Part::Board;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(
        &mut self,
        _: std::time::Instant,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    /// Ответ на прерванную вставку никому не нужен.
    fn reset_after_panic(&mut self) {
        self.pasting = None;
    }
}
