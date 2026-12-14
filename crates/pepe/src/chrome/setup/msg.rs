//! Сообщения `Setup` (экран настроек и вкладка "Клавиши"): клавиши и щелчки вкладки "Клавиши",
//! ответы `Board`, `Popup` и `Prompt`, отчёт своего потока; клавиши, щелчки и открытие экрана
//! вне вкладки идут старым путём (Т15в).

use crate::app::ask::{Message, Ticket};
use crate::keymap::msg::Press;
use crate::paint::Spot;

/// Сообщение экрану настроек.
#[derive(Debug)]
pub(crate) enum SetupMsg {
    /// Клавиша вкладки "Клавиши" (слои `Keys`, `KeysRecording`).
    Key(Press),
    /// Щелчок по месту экрана; `Spot::Keys` - вкладка "Клавиши".
    Click(Spot),
    /// Нажатие `clicks`-е подряд в поле поиска вкладки "Клавиши" в символе `at` (`extend` - с
    /// Shift): курсор, слово, всё.
    FieldPress {
        at: usize,
        clicks: usize,
        extend: bool,
    },
    /// Протяжка выделения в поле поиска вкладки "Клавиши" до символа `at`.
    FieldPull { at: usize },
    /// Ответ `Board` (копия из поля поиска вкладки "Клавиши", вставка в него), `Popup` (окошко
    /// сброса сочетаний) или `Prompt` (поле узла GitLab).
    Answered(Ticket, crate::app::Answer),
    /// Отчёт своего потока о подключениях: строки; поток упал - пустой.
    Connections(Vec<String>),
}

impl Message for SetupMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(SetupMsg::Answered(ticket, answer))
    }
}
