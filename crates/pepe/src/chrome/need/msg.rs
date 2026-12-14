//! Сообщения `Need` (нехватка программ и проверка окружения) и ответ спросившему.

use crate::app::ask::{Asker, Message, Ticket};
use crate::chrome::need::Need;
use crate::editor::scroll::WheelInput;
use crate::keymap::msg::Press;
use crate::lang::syntax::Language;
use crate::platform::environment::Requirement;

/// Сообщение нехватке программ.
#[derive(Debug)]
pub(crate) enum NeedMsg {
    /// Есть ли программы `programs` для `purpose`: нет первой недостающей - окошко установки.
    Lacking {
        programs: Vec<&'static str>,
        purpose: Purpose,
        asker: Asker<Need>,
    },
    /// Можно ли запускать языковой сервер языка `language`: пакет, разрешение ставить,
    /// инструменты установки.
    Server {
        language: Language,
        asker: Asker<Need>,
    },
    /// Раздел "Окружение" экрана настроек показан: выбор - первая выбираемая строка, колонка с
    /// начала; итога нет - проверка окружения.
    Survey,
    /// Клавиша раздела "Окружение": выбор строки, действие выбранной.
    Key(Press),
    /// Колесо над колонкой раздела "Окружение".
    Wheel(WheelInput),
    /// Итог проверки окружения своего потока; пустой - поток упал, итога нет.
    Surveyed(Vec<Requirement>),
    /// Строка `row` раздела "Окружение" нажата: "Проверить снова" - проверка заново, строка
    /// нужного - в буфер обмена найденный путь или команда установки.
    Row { row: usize },
    /// Установка по окошку с билетом `ticket` кончилась.
    Installed {
        ticket: Ticket,
        installed: Installed,
    },
    /// Ответ окошка нехватки.
    Answered(Ticket, crate::app::Answer),
}

impl Message for NeedMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(NeedMsg::Answered(ticket, answer))
    }
}

/// Ответ спросившему: `Present` - есть или разрешено, делать сейчас; `Installed` - поставлено,
/// делать снова; `Dropped` - отказ или окошко снято, забыть вопрос.
#[derive(Debug)]
pub(crate) enum NeedAnswer {
    Present,
    Installed,
    Dropped,
}

/// Для какого действия.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Purpose {
    /// Архивы с расширением.
    Archive(&'static str),
    Video,
    Git,
    /// Скачать языковой сервер.
    Download,
    /// Языковой сервер языка с этим названием.
    Server(&'static str),
    Highlight(&'static str),
    Chat,
}

/// Итог установки.
#[derive(Debug, PartialEq)]
pub(crate) enum Installed {
    Done,
    Failed(String),
    /// Поставить можно только из терминала: эта команда.
    Terminal(String),
}
