//! Сообщения `Hints`: подсказка у слова под указателем, подсказка параметров у курсора,
//! докблоки и хлебные крошки; ответы серверов и списка дополнения.

use std::{path::PathBuf, sync::Arc};

use pepe_core::Cursor;

use crate::app::ask::{Message, Ticket};
use crate::lang::syntax::Span;
use crate::lsp::msg::WordSpan;

/// Сообщение подсказкам.
#[derive(Debug)]
pub(crate) enum HintsMsg {
    /// Указатель двинулся: место текста под ним (`pointed`, по карте прошлого кадра); `calm` -
    /// зона текста свободна, не тянут, без Ctrl, не над полосой; `over_card` - над карточкой
    /// подсказки у слова или её ссылкой.
    Pointer {
        pointed: Option<Cursor>,
        calm: bool,
        over_card: bool,
    },
    /// Поток "подсказка" разложил строки подсказки ожидания `id`; упавший - без строк.
    HoverReady { id: u64, info: Info },
    /// Подсказка параметров у курсора.
    Signature(Call),
    /// Погасить подсказку параметров.
    HideSignature,
    /// Перегрузка видимой подсказки параметров на шаг дальше по кругу.
    TurnSignature(isize),
    /// Щелчок по докблоку показанного текста с первой строкой `line` или по его знаку:
    /// оформленный - исходным текстом, исходный - оформленным.
    ToggleDoc(usize),
    /// Все докблоки показанного текста исходным текстом при `raw`, иначе оформленными.
    Docs { raw: bool },
    /// Щелчок по части `part` хлебных крошек показанного текста: курсор - в её начало.
    Crumb(usize),
    /// Щелчок по ссылке `link` карточки подсказки или оформленного докблока; `at` - точка окна
    /// под строкой щелчка, у неё встанет список мест.
    OpenLink {
        link: crate::paint::Link,
        at: (f64, f64),
    },
    /// Старый путь до `Fact::Moved` (Т6б): файл ушёл с этого пути.
    Moved(PathBuf),
    /// Ответ серверов; выбор в списке дополнения или его снятие (`Popup`).
    Answered(Ticket, crate::app::Answer),
}

impl Message for HintsMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(HintsMsg::Answered(ticket, answer))
    }
}

/// Вид вопроса о параметрах: как он вызван.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Call {
    /// Вручную: Ctrl+P.
    Invoked,
    /// Набран знак вызова сервера.
    Typed(char),
    /// Подсказка видна, а курсор или текст сдвинулись.
    Moved,
}

/// Строка подсказки: текст, цвета подсветки (у кода) и код ли это.
#[derive(Debug, Clone)]
pub struct InfoLine {
    pub(crate) text: String,
    pub(crate) colors: Vec<Span>,
    pub(crate) code: bool,
}

/// Подсказка о слове `word` файла `file`: её строки.
#[derive(Clone, Debug)]
pub struct Info {
    pub(crate) file: PathBuf,
    pub(crate) word: WordSpan,
    pub(crate) lines: Arc<[InfoLine]>,
}
