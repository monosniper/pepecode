//! Сообщения `Setup` (экран настроек и вкладка "Клавиши"): открытие и закрытие, клавиши и
//! щелчки экрана и вкладки, протяжка шапки, колесо над колонкой раздела, ответы `Board`, `Popup`
//! и `Prompt`, отчёт своего потока.

use crate::app::ask::{Message, Ticket};
use crate::editor::scroll::WheelInput;
use crate::keymap::msg::Press;
use crate::paint::Spot;

/// Сообщение экрану настроек.
#[derive(Debug)]
pub(crate) enum SetupMsg {
    /// Ctrl+, (с `connections` - Ctrl+Shift+,, раздел "Подключения"): закрыт - открыть, открыт -
    /// закрыть.
    Toggle {
        connections: bool,
    },
    /// Открыть на разделе с этим номером.
    Open(usize),
    Close,
    /// Клавиша экрана (слой `Setup`) или вкладки "Клавиши" (слои `Keys`, `KeysRecording`).
    Key(Press),
    /// Нажатие на экране: место под указателем; `None` - мимо мест экрана, не по всплывающей
    /// поверхности вкладки "Клавиши".
    Click(Option<Spot>),
    /// Протяжка шапки экрана.
    Head(HeadDrag),
    /// Колесо или тачпад над колонкой раздела.
    Wheel(WheelInput),
    /// Нажатие `clicks`-е подряд в поле поиска вкладки "Клавиши" в символе `at` (`extend` - с
    /// Shift): курсор, слово, всё.
    FieldPress {
        at: usize,
        clicks: usize,
        extend: bool,
    },
    /// Протяжка выделения в поле поиска вкладки "Клавиши" до символа `at`.
    FieldPull {
        at: usize,
    },
    /// Ответ `Board` (копия из поля поиска вкладки "Клавиши", вставка в него), `Popup` (окошко
    /// сброса сочетаний) или `Prompt` (поле узла GitLab).
    Answered(Ticket, crate::app::Answer),
    /// Отчёт своего потока о подключениях: строки; поток упал - пустой.
    Connections(Vec<String>),
}

/// Шаг протяжки шапки экрана: точка указателя в окне.
#[derive(Debug)]
pub(crate) enum HeadDrag {
    Press { at: (f64, f64) },
    Pull { at: (f64, f64) },
    Release,
}

impl Message for SetupMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(SetupMsg::Answered(ticket, answer))
    }
}
