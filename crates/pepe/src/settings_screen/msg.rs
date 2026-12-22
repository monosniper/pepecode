use crate::{
    exec::{Reply, work::Answer},
    popup::msg::PopupAnswer,
    system::ClipboardRead,
};

#[derive(Debug)]
pub enum SettingsScreenMsg {
    /// Ctrl+, (с `connections` - Ctrl+Shift+,, раздел "Подключения"): закрыт - открыть, открыт -
    /// закрыть.
    Toggle { connections: bool },
    /// Отчёт о подключениях: строки.
    Reported(Answer<Vec<String>>),
    /// Прочитанное из буфера обмена - в поле.
    Pasted(ClipboardRead),
    /// Ответ окошка "Сбросить все сочетания?".
    ResetAnswered(Reply<PopupAnswer>),
}
