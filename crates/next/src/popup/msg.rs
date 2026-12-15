use std::{path::PathBuf, sync::Arc};

use pepe_ui::{keys::Act as K, syntax::Span, text::Text};

use crate::exec::{
    AskId, Asker, Part,
    view::{AreaRef, Origin, Point},
};

/// Вопрос с вариантами. Ширину, значок и вид кнопок считает `Popup`.
#[derive(Clone, Debug, Default)]
pub struct Question {
    pub title: String,
    /// Имя плашкой в начале пояснения: файл, команда; пустое - без плашки.
    pub name: String,
    pub text: String,
    /// Строки с флажками.
    pub checks: Vec<(String, bool)>,
    /// Строки - пути: видны именем и папкой от корня проекта.
    pub paths: bool,
    pub options: Vec<Choice>,
    /// Выбранный сначала вариант.
    pub primary: usize,
    /// Вариант Esc и крестика, может быть и не среди кнопок; `None` - Esc молчит, крестик снимает
    /// окошко без ответа.
    pub cancel: Option<usize>,
    pub warning: bool,
    pub size: Size,
    /// Вариант, надпись которого - по отмеченным строкам: сохранить отмеченные (`true` - и выйти).
    pub save: Option<(usize, bool)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    /// Теряет данные.
    pub danger: bool,
}

impl Choice {
    pub fn new(label: impl Into<String>) -> Self {
        Choice {
            label: label.into(),
            danger: false,
        }
    }

    pub fn danger(label: impl Into<String>) -> Self {
        Choice {
            danger: true,
            ..Choice::new(label)
        }
    }
}

/// Насколько широко окошко.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Size {
    Small,
    #[default]
    Usual,
    Wide,
}

/// Где встаёт меню: под точкой, а не влезает снизу - над ней.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    /// Точка окна.
    Point(Point),
    /// Место текста: меню в его области и едет с ним.
    Text(PathBuf, (usize, usize)),
}

/// Меню с данными: строки у спросившего, выбор - ответ ему.
#[derive(Clone, Debug)]
pub struct Listing {
    /// Каким нажатием открыто: повторное нажатие туда же закрывает.
    pub origin: Option<Origin>,
    pub anchor: Anchor,
    pub items: Vec<Item>,
    /// Пункты с подписью под текстом.
    pub tall: bool,
    /// Список мест в файлах.
    pub places: Option<Places>,
}

/// Шапка списка мест.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    pub title: Text,
    /// Имя, о котором спросили.
    pub name: String,
    /// Скрытые виды использований битами; `Some` - в шапке их переключатели, и цифры - их.
    pub hidden: Option<u8>,
}

/// Строка меню.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub text: String,
    /// Путь места, подпись под пунктом.
    pub sub: String,
    /// Действие, сочетание которого подписано справа.
    pub key: Option<K>,
    pub sign: Option<Sign>,
    /// `text` - код.
    pub code: Option<Code>,
    /// Виды использования битами.
    pub kinds: u8,
    /// Место в файле: по нему выбор переживает замену строк, файл даёт строке знак.
    pub place: Option<(PathBuf, usize)>,
    /// Строку можно убрать: крестик и Delete.
    pub forget: bool,
}

/// Строка кода: подсветка в байтах и найденное имя в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub spans: Arc<[Span]>,
    pub found: (usize, usize),
}

/// Знак в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    Folder,
    FolderOpen,
    /// Нынешнее значение: при открытии выбрано оно.
    Check,
    Fix,
}

/// О чём спрашивают `Popup`.
#[derive(Clone, Debug)]
pub enum Ask {
    Question(Question),
    Menu(Listing),
}

/// Ответ окошка или меню; закрыто без выбора - `Reply::Withdrawn`.
#[derive(Clone, Debug, PartialEq)]
pub enum Picked {
    /// Вариант окошка и флажки его строк.
    Option { option: usize, checks: Vec<bool> },
    /// Строка меню по номеру среди всех; `aside` - в соседнюю панель.
    Item { item: usize, aside: bool },
    /// Строку убрать; меню открыто и ждёт `PopupMsg::Reload`.
    Forget(usize),
    /// Вид использований скрыт или возвращён; меню открыто.
    Filter(usize),
}

impl PopupMsg {
    /// Меню у области `at` под заголовком окна: пункты владельца ещё нет (П11, П23).
    pub fn menu(origin: Origin, at: AreaRef) -> Self {
        PopupMsg::Menu {
            origin,
            at,
            anchor: Anchor::Point(Point { x: 0.0, y: 40.0 }),
            acts: vec![K::EditUndo, K::FindInFile],
            on: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub enum PopupMsg {
    Ask(Ask, Asker<super::Popup>),
    /// Вопрос снят спросившим.
    Withdrawn(AskId),
    /// Меню действий у области `at`: там они и выполняются.
    Menu {
        origin: Origin,
        at: AreaRef,
        anchor: Anchor,
        acts: Vec<K>,
        /// Включённые переключатели из `acts`: пункт - выключить.
        on: Vec<K>,
    },
    /// Другие строки открытого меню с данными, о котором спросил `owner`.
    Reload {
        owner: Part,
        items: Vec<Item>,
    },
}
