use std::{path::PathBuf, sync::Arc};

use pepe_ui::{keys::KeyAction, syntax::Span, text::UiText};

use crate::exec::{
    ComponentId, QuestionId, Responder,
    view::{AreaKey, OpenCause, Point},
};

/// Вопрос с вариантами. Ширину, значок и вид кнопок считает `Popup`.
#[derive(Clone, Debug, Default)]
pub struct PopupQuestion {
    pub title: String,
    /// Имя подписью на фоне в начале пояснения: файл, команда; пустое - без подписи.
    pub name: String,
    pub text: String,
    /// Строки с флажками.
    pub checks: Vec<(String, bool)>,
    /// Строки - пути: видны именем и папкой от корня проекта.
    pub paths: bool,
    pub options: Vec<QuestionOption>,
    /// Выбранный сначала вариант.
    pub primary: usize,
    /// Вариант Esc и крестика, может быть и не среди кнопок; `None` - Esc молчит, крестик закрывает
    /// окошко без ответа.
    pub cancel: Option<usize>,
    pub warning: bool,
    pub size: DialogWidth,
    /// Вариант, надпись которого - по отмеченным строкам: сохранить отмеченные (`true` - и выйти).
    pub save: Option<(usize, bool)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuestionOption {
    pub label: String,
    /// Теряет данные.
    pub danger: bool,
}

impl QuestionOption {
    pub fn new(label: impl Into<String>) -> Self {
        QuestionOption {
            label: label.into(),
            danger: false,
        }
    }

    pub fn danger(label: impl Into<String>) -> Self {
        QuestionOption {
            danger: true,
            ..QuestionOption::new(label)
        }
    }
}

/// Насколько широко окошко.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum DialogWidth {
    Small,
    #[default]
    Medium,
    Wide,
}

/// Где встаёт меню: под точкой, а не влезает снизу - над ней.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    /// Точка окна.
    Point(Point),
    /// Точка окна над областью: меню не выходит из её места, как меню текста.
    Area(AreaKey, Point),
    /// Место текста: меню в его области и сдвигается с ним.
    Text(PathBuf, (usize, usize)),
}

/// Меню с данными: строки у спросившего, выбор - ответ ему.
#[derive(Clone, Debug)]
pub struct MenuRequest {
    /// Каким нажатием открыто: повторное нажатие туда же закрывает.
    pub cause: Option<OpenCause>,
    pub anchor: Anchor,
    pub items: Vec<Item>,
    /// Пункты с подписью под текстом.
    pub two_line_rows: bool,
    /// Список мест в файлах.
    pub locations_header: Option<LocationsHeader>,
}

/// Шапка списка мест.
#[derive(Clone, Debug, PartialEq)]
pub struct LocationsHeader {
    pub title: UiText,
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
    pub detail: String,
    /// Действие, сочетание которого подписано справа.
    pub key: Option<KeyAction>,
    pub icon: Option<ItemIcon>,
    /// `text` - код.
    pub code: Option<CodeSnippet>,
    /// Виды использования битами.
    pub usage_kinds: u8,
    /// Место в файле: по нему выбор переживает замену строк, файл даёт строке значок.
    pub location: Option<(PathBuf, usize)>,
    /// Строку можно убрать: крестик и Delete.
    pub removable: bool,
}

/// Строка кода: подсветка в байтах и найденное имя в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeSnippet {
    pub spans: Arc<[Span]>,
    pub found: (usize, usize),
}

/// Значок в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ItemIcon {
    Folder,
    FolderOpen,
    /// Нынешнее значение: при открытии выбрано оно.
    Check,
    Fix,
}

/// О чём спрашивают `Popup`.
#[derive(Clone, Debug)]
pub enum PopupRequest {
    Question(PopupQuestion),
    Menu(MenuRequest),
}

/// Ответ окошка или меню; закрыто без выбора - `Reply::Withdrawn`.
#[derive(Clone, Debug, PartialEq)]
pub enum PopupAnswer {
    /// Вариант окошка и флажки его строк.
    Button { option: usize, checks: Vec<bool> },
    /// Строка меню по номеру среди всех; `in_other_pane` - в соседнюю панель.
    Item { item: usize, in_other_pane: bool },
    /// Строку убрать; меню открыто и ждёт `PopupMsg::ReplaceItems`.
    RemoveItem(usize),
    /// Вид использований скрыт или возвращён; меню открыто.
    Filter(usize),
}

#[derive(Debug)]
pub enum PopupMsg {
    Ask(PopupRequest, Responder<super::Popup>),
    /// Вопрос отменён спросившим.
    Withdrawn(QuestionId),
    /// Меню действий у области `at`: там они и выполняются.
    Menu {
        cause: OpenCause,
        area: AreaKey,
        anchor: Anchor,
        acts: Vec<KeyAction>,
        /// Включённые переключатели из `acts`: пункт - выключить.
        enabled: Vec<KeyAction>,
    },
    /// Другие строки открытого меню с данными, о котором спросил `owner`.
    ReplaceItems {
        owner: ComponentId,
        items: Vec<Item>,
    },
}
