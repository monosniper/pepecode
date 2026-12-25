use crate::{
    exec::{Reply, work::Answer},
    popup::msg::PopupAnswer,
    system::{ClipboardRead, GitlabStatus},
};

#[derive(Debug)]
pub enum SettingsScreenMsg {
    /// Открыть или закрыть экран по Ctrl+, ; с `connections` (Ctrl+Shift+,) он открывается на
    /// разделе "Подключения".
    Toggle { connections: bool },
    /// Браузер открыл ссылку или не смог.
    LinkOpened(Answer<Result<(), String>>),
    /// Строки отчёта о подключениях.
    Reported(Answer<Vec<String>>),
    /// Подключение к этому узлу GitLab проверено.
    GitlabChecked(String, Answer<GitlabStatus>),
    /// Токен записан в связку ключей или не записался.
    TokenSaved(Answer<Result<(), String>>),
    /// Содержимое буфера обмена для вставки в поле.
    Pasted(PasteField, ClipboardRead),
    /// Ответ окошка "Сбросить все сочетания?".
    ResetAnswered(Reply<PopupAnswer>),
}

/// Поле экрана настроек, в которое вставляют из буфера обмена.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PasteField {
    /// Адрес узла GitLab.
    Gitlab,
    KeySearch,
}
