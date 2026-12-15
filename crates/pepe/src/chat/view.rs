//! Чтение `Talk` для кадра и тестов.

use std::path::Path;

use crate::chat::Talk;
use pepe_lib::chat;

impl Talk {
    /// Запрос разрешения Claude для строки статуса.
    pub(crate) fn permit_line(&self) -> Option<String> {
        (self.permits.front())
            .map(|permit| crate::text::Phrase::ClaudeAsks(&permit.about).to_string())
    }

    /// У стенограммы `script` идёт чат.
    #[cfg(test)]
    pub(crate) fn chatting(&self, script: &Path) -> bool {
        self.chats.contains_key(script)
    }

    /// Новые чаты ждут открытия своих стенограмм.
    #[cfg(test)]
    pub(crate) fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }
}

/// Стенограмма ли это: её текст ведёт чат, с клавиатуры он не правится.
pub(crate) fn is_script(path: &Path) -> bool {
    chat::home().is_some_and(|home| path.starts_with(home))
}

/// Строка настроек с поддельным claude: он печатает событие текста `said` и выходит.
#[cfg(test)]
pub(crate) fn fake_claude(said: &str) -> String {
    let thread = format!("{:?}", std::thread::current().id());
    let thread: String = thread.chars().filter(char::is_ascii_digit).collect();
    let name = format!("pepe-fake-claude-{}-{thread}.sh", std::process::id());
    let fake = std::env::temp_dir().join(name);
    let event = serde_json::json!({"type": "stream_event", "event": {
        "delta": {"type": "text_delta", "text": said},
    }});
    std::fs::write(&fake, format!("printf '%s\\n' '{event}'\n")).expect("поддельный claude");

    format!("claude = sh {}\n", fake.display())
}
