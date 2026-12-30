//! Буфер обмена Wayland.

use std::ffi::c_void;

use crate::{infra::failure::Failure, text::UiText};

/// Ответы библиотеки, означающие "вставлять нечего", а не ошибку.
const EMPTY_ANSWERS: [&str; 2] = ["selection is empty", "supported mime-type is not found"];

pub struct SystemClipboard(smithay_clipboard::Clipboard);

// SAFETY: не `Sync` в нём только приёмник ответов, а его трогает один `load`, который по своему
// условию зовёт один поток; `store` лишь отправляет просьбу в канал.
unsafe impl Sync for SystemClipboard {}

impl SystemClipboard {
    /// # Safety
    ///
    /// `display` - указатель на `wl_display`, который остаётся действительным, пока жив буфер.
    pub unsafe fn new(display: *mut c_void) -> Self {
        // SAFETY: требование к `display` выполняет вызывающий, так сказано в `# Safety`.
        SystemClipboard(unsafe { smithay_clipboard::Clipboard::new(display) })
    }

    pub fn store(&self, text: String) {
        self.0.store(text);
    }

    /// Ждёт программу, которая держит текст; `None` - вставлять нечего. Зовёт только один поток.
    pub fn load(&self) -> Result<Option<String>, Failure> {
        match self.0.load() {
            Ok(text) => Ok(Some(text)),
            Err(error) if EMPTY_ANSWERS.contains(&error.to_string().as_str()) => Ok(None),
            Err(error) => Err(Failure::new(UiText::SystemError, error)),
        }
    }
}
