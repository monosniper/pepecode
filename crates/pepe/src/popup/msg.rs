use std::{path::PathBuf, sync::Arc};

use pepe_ui::{draw::Icon, keys::KeyAction, syntax::Span, text::UiText};

use crate::exec::{
    ComponentId, QuestionId, Responder,
    view::{AreaKey, OpenCause, Point},
};

/// Вопрос с вариантами ответа. Ширину, значок и вид кнопок выбирает `Popup`.
#[derive(Clone, Debug, Default)]
pub struct PopupQuestion {
    pub title: String,
    /// Имя файла или команды: оно стоит на фоне в начале пояснения. Если пусто, его нет.
    pub name: String,
    pub text: String,
    /// Строки с флажками.
    pub checks: Vec<(CheckLabel, bool)>,
    /// Сведения у правого края строк с флажками, по их порядку; может быть пуст.
    pub check_asides: Vec<String>,
    /// Файлы и число правок в каждом: их только показывают.
    pub files: Vec<(PathBuf, usize)>,
    /// Прочие строки, которые только показывают; стоят после файлов.
    pub rows: Vec<QuestionRow>,
    pub options: Vec<QuestionOption>,
    /// Вариант, выбранный при открытии.
    pub primary: usize,
    /// Вариант, который выбирают Esc и крестик; его может не быть среди кнопок. Если `None`, Esc
    /// ничего не делает, а крестик закрывает окошко без ответа.
    pub cancel: Option<usize>,
    pub warning: bool,
    pub size: DialogWidth,
    /// Вариант "сохранить": его надпись зависит от отмеченных строк. `true` - после сохранения
    /// редактор закроется.
    pub save: Option<(usize, bool)>,
}

/// Что стоит у флажка.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckLabel {
    Text(String),
    /// Файл: показаны его имя и директория от корня проекта.
    File(PathBuf),
}

impl CheckLabel {
    pub(super) fn file(&self) -> Option<&PathBuf> {
        match self {
            CheckLabel::Text(_) => None,
            CheckLabel::File(path) => Some(path),
        }
    }
}

/// Строка списка окошка.
#[derive(Clone, Debug, PartialEq)]
pub struct QuestionRow {
    /// `None` - строка о файле, и значок выбирается по его имени.
    pub icon: Option<Icon>,
    pub name: String,
    pub detail: String,
    pub aside: QuestionAside,
}

/// Сведения у правого края строки списка.
#[derive(Clone, Debug, PartialEq)]
pub enum QuestionAside {
    Text(String),
    Count(usize),
    /// Сколько строк добавлено и удалено.
    Lines(usize, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuestionOption {
    pub label: String,
    /// При этом ответе данные теряются.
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

/// Ширина окошка.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum DialogWidth {
    Small,
    #[default]
    Medium,
    Wide,
}

/// Где стоит меню: под точкой, а если снизу не помещается - над ней.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    /// Точка окна.
    Point(Point),
    /// Точка окна над областью: меню не выходит за край этой области.
    Area(AreaKey, Point),
    /// Место в тексте: меню не выходит за край текста и сдвигается вместе с ним.
    Text(PathBuf, (usize, usize)),
}

/// Меню, строки которого дал спросивший; выбор строки - ответ ему.
#[derive(Clone, Debug)]
pub struct MenuRequest {
    /// Нажатие, которое открыло меню. Повторное нажатие туда же его закроет.
    pub cause: Option<OpenCause>,
    pub anchor: Anchor,
    pub items: Vec<Item>,
    /// Показывать ли `detail` под текстом строки.
    pub two_line_rows: bool,
    /// Шапка, если это список мест в файлах.
    pub locations_header: Option<LocationsHeader>,
}

/// Шапка списка мест.
#[derive(Clone, Debug, PartialEq)]
pub struct LocationsHeader {
    pub title: UiText,
    /// Имя, о котором спросили.
    pub name: String,
    /// Биты скрытых видов использований. Если `None`, в шапке нет переключателей этих видов, а
    /// цифры набираются как текст.
    pub hidden_kinds: Option<u8>,
}

/// Строка меню.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub text: String,
    /// Подпись строки: путь места или пояснение пункта.
    pub detail: String,
    /// Действие, сочетание клавиш которого подписано справа.
    pub key: Option<KeyAction>,
    /// Показать `detail` второй строкой, хотя у остальных строк меню её нет.
    pub is_tall: bool,
    pub icon: Option<ItemIcon>,
    /// Если `text` - строка кода, её подсветка.
    pub code: Option<CodeSnippet>,
    /// Биты видов использования.
    pub usage_kinds: u8,
    /// Место в файле. По нему выбор сохраняется, когда строки заменяют, а по файлу подбирается
    /// значок.
    pub location: Option<(PathBuf, usize)>,
    /// Можно ли убрать строку крестиком или клавишей Delete.
    pub removable: bool,
}

/// Подсветка строки кода по байтам и границы найденного имени в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeSnippet {
    pub spans: Arc<[Span]>,
    pub match_range: (usize, usize),
}

/// Значок в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ItemIcon {
    Folder,
    FolderOpen,
    /// Отмечает нынешнее значение: при открытии выбрана эта строка.
    Check,
    Fix,
    Search,
    /// Значок действия.
    Action(Icon),
}

/// Что просят у `Popup`.
#[derive(Clone, Debug)]
pub enum PopupRequest {
    Question(PopupQuestion),
    Menu(MenuRequest),
}

/// Ответ окошка или меню. Если их закрыли без выбора, вместо него приходит `Reply::Withdrawn`.
#[derive(Clone, Debug, PartialEq)]
pub enum PopupAnswer {
    /// Выбран вариант окошка; `checks` - стоят ли флажки его строк.
    Button { option: usize, checks: Vec<bool> },
    /// Выбрана строка меню с номером `item` среди всех; `in_other_pane` - открыть в соседней
    /// панели.
    Item { item: usize, in_other_pane: bool },
    /// Строку просят убрать. Меню остаётся открытым и ждёт `PopupMsg::ReplaceItems`.
    RemoveItem(usize),
    /// Вид использований скрыли или вернули; меню остаётся открытым.
    Filter(usize),
}

/// Своя надпись пункта меню `action` и вторая строка под ней.
#[derive(Clone, Debug)]
pub struct MenuLabel {
    pub action: KeyAction,
    pub title: String,
    pub detail: String,
}

#[derive(Debug)]
pub enum PopupMsg {
    Ask(PopupRequest, Responder<super::Popup>),
    /// Спросивший отменил вопрос.
    Withdrawn(QuestionId),
    /// Открыть меню действий области `area`: она их и выполнит.
    Menu {
        cause: OpenCause,
        area: AreaKey,
        anchor: Anchor,
        actions: Vec<KeyAction>,
        /// Те из `actions`, что уже включены: выбор такого пункта выключает.
        enabled: Vec<KeyAction>,
        /// Пункты со своей надписью и второй строкой под ней.
        labels: Vec<MenuLabel>,
    },
    /// Заменить строки открытого меню, о котором спросил `owner`.
    ReplaceItems {
        owner: ComponentId,
        items: Vec<Item>,
    },
}
