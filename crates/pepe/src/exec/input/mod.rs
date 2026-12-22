//! Стадия ввода: действие, что под точкой, ввод в область; клавиши - `keys`, указатель -
//! `pointer`.

mod keys;
mod pointer;
mod tooltip;

use std::sync::Arc;

use pepe_ui::draw::parts::FilesHeaderSpot;
use pepe_ui::draw::parts::{FinderSpot, PreviewSpot, SettingsSpot, ViewerSpot};
pub use pepe_ui::keys::{Context, KeyAction, Mods, Shortcut};
use winit::event::{MouseScrollDelta, TouchPhase};
pub use winit::window::{CursorIcon, ResizeDirection};

use super::view::{AreaKey, FileQuestionId, Point, Rect};
pub use keys::has_handler;
pub(super) use pointer::PointerState;
#[cfg(test)]
pub(crate) use pointer::{
    AUTOSCROLL_INTERVAL, AUTOSCROLL_MAX_STEP, DOUBLE_CLICK_TIME, DRAG_THRESHOLD,
};
#[cfg(test)]
pub(crate) use tooltip::TOOLTIP_DELAY;

/// Действие.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Действие раскладки клавиш.
    Key(KeyAction),
    /// Меню под точкой нажатия: чьё оно и о чём, говорит область и её `HitSpot`, открывает его
    /// владелец области.
    Menu,
    MainMenu,
    Quit,
}

/// Откуда нажатие и что под указателем; гранулярность задаёт владелец области.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitSpot {
    /// Клавиша.
    Keyboard,
    /// Место без своего источника.
    Unnamed,
    /// Текст: место в нём не важно.
    Text,
    /// Полоса прокрутки.
    Scrollbar,
    /// Значок свёртки у строки.
    Fold(usize),
    /// Подпись на фоне у свёрнутой строки.
    FoldedLines(usize),
    /// Значок реализаций у строки.
    ImplementationIcon(usize),
    /// Отметка замечаний строки у полосы прокрутки.
    ProblemMark(usize),
    /// Значок докблока с первой строкой и сам оформленный блок.
    Docblock(usize),
    /// Ссылка оформленного докблока с первой строкой: её номер в блоке.
    DocblockLink(usize, usize),
    /// Подпись после конца строки.
    LineEndNote(usize),
    /// Поле редактора вокруг текста.
    EditorMargin,
    MenuButton,
    /// Кнопка ветки в заголовке.
    Branch,
    CloseButton,
    Minimize,
    Maximize,
    /// Граница панели файлов, шапка окошка.
    /// Шапка окошка: за неё его двигают.
    DragHandle,
    /// Правая граница панели файлов или списка на её месте.
    PanelDivider,
    /// Правая граница колонки авторов строк.
    BlameDivider,
    /// Граница между панелями редактора.
    PaneDivider,
    /// Вкладка полосы левой или правой панели; `cross` - её значок закрытия.
    Tab {
        right: bool,
        index: usize,
        cross: bool,
    },
    /// Кнопка действия в пустом редакторе.
    EmptyEditorButton(KeyAction),
    /// Значок в пустом редакторе.
    Logo,
    /// Граница окна.
    WindowEdge(ResizeDirection),
    /// Сообщение строки статуса, которое открывает журнал.
    Notice,
    /// Кодировка в строке статуса.
    Encoding,
    /// Вариант окошка.
    DialogButton(usize),
    /// Строка окошка с флажком.
    DialogCheckbox(usize),
    /// Строка меню, дерева, списка.
    Row(usize),
    /// Крестик строки меню.
    RemoveRow(usize),
    /// Вид использований в шапке списка мест.
    UsageFilter(usize),
    /// Имя в шапке, которое не влезло.
    TruncatedName,
    /// Часть строки или окошка поиска.
    Finder(FinderSpot),
    /// Кнопка шапки панели файлов.
    FilesPanelHeader(FilesHeaderSpot),
    /// Кнопка настроек под панелью файлов.
    SettingsButton,
    /// Кнопка свёрнутой панели файлов.
    CollapsedPanel,
    /// Место вида вкладки не текста.
    Viewer(ViewerSpot),
    /// Место предпросмотра справа.
    Preview(PreviewSpot),
    /// Место экрана настроек.
    Settings(SettingsSpot),
}

/// Подсказка места под указателем.
#[derive(Clone, Debug, PartialEq)]
pub struct TooltipContent {
    pub text: TooltipText,
    /// Место в окне, у которого она встаёт.
    pub anchor: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TooltipText {
    /// Кнопка: название и её действие, подпись сочетания - из раскладки. Сразу, справа.
    Button {
        name: &'static str,
        action: Option<KeyAction>,
    },
    /// Строка: после паузы, снизу.
    Text(Arc<str>),
}

/// Что под точкой области; отвечает её владелец.
#[derive(Clone, Debug, PartialEq)]
pub struct HitInfo {
    /// Действие левой кнопки; `None` - нажатие уходит владельцу как есть.
    pub action: Option<Action>,
    /// Действие правой кнопки.
    pub menu_action: Option<Action>,
    pub spot: HitSpot,
    pub cursor_icon: CursorIcon,
    /// Место, в которое считаются нажатия подряд.
    pub click_group: (usize, usize),
    /// Автопрокрутка того, что тянут: указатель за краем, а владелец получает шаги перетаскивания
    /// и без движения указателя.
    pub autoscrolls: bool,
    /// Что в этой точке идёт мимо области.
    pub passes_through: PassThrough,
    /// Нажатие фокус области не отдаёт: кнопка.
    pub keeps_focus: bool,
    /// Левое нажатие мимо открытого меню сюда только закрывает меню.
    pub click_only_closes_menu: bool,
    pub tooltip: Option<TooltipContent>,
}

/// Ввод, который область в этой точке не берёт: он достаётся тому, кто под ней.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassThrough {
    /// Нажатие - мимо области: строку ввода оно закрывает.
    pub press: bool,
    /// Нажатие правой кнопкой - мимо области, левой - ей.
    pub right_press: bool,
    pub hover: bool,
    pub wheel: bool,
    /// Колесо и жест масштаба - мимо всего под точкой, тексту, куда идут клавиши редактора: так у
    /// всего, что само не листается.
    pub wheel_to_text: bool,
}

impl PassThrough {
    /// Мимо ли области нажатие кнопки `button`.
    fn pressed(self, button: Button) -> bool {
        self.press || button == Button::Right && self.right_press
    }
}

impl Default for HitInfo {
    fn default() -> Self {
        HitInfo {
            action: None,
            menu_action: None,
            spot: HitSpot::Unnamed,
            cursor_icon: CursorIcon::Default,
            click_group: (0, 0),
            autoscrolls: false,
            passes_through: PassThrough::default(),
            keeps_focus: false,
            click_only_closes_menu: false,
            tooltip: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl HitInfo {
    /// Колесо в этой точке - тексту, куда идут клавиши редактора.
    pub fn with_wheel_to_text(self) -> Self {
        let past = PassThrough {
            wheel_to_text: true,
            ..self.passes_through
        };

        HitInfo {
            passes_through: past,
            ..self
        }
    }

    /// Действие кнопки `button`.
    fn button_action(&self, button: Button) -> Option<Action> {
        match button {
            Button::Left => self.action,
            Button::Right => self.menu_action,
            Button::Middle | Button::Back | Button::Forward => None,
        }
    }
}

/// Что делает захват указателя нажатой областью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCapture {
    /// Тянут место или границу: с первого движения; ушедший из окна указатель отпускает, Esc идёт
    /// мимо.
    Drag,
    /// Выделение мышью в поле: то же, а вид указателя - по месту под ним.
    FieldSelection,
    /// Двигают само окошко: то же, а указатель сразу - сжатая ладонь.
    MoveDialog,
    /// Перетаскивают вещь: начинается, когда указатель отошёл от места нажатия; уход из окна и Esc
    /// отменяют.
    DragItem,
}

/// Ввод в область.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Action(KeyAction, HitSpot),
    Text(String),
    /// Нажатие, которого область не берёт: действие, которое оно сделает ниже, и набранное им.
    /// Приходит раньше самого действия.
    UnhandledKey {
        action: Option<KeyAction>,
        text: Option<String>,
    },
    /// Нажатие области, которая берёт сочетания; `None` - у клавиши сочетания нет.
    Shortcut(Option<Shortcut>),
    /// Нажатие в место `spot`, `clicks`-е подряд.
    Pointer {
        at: Point,
        button: Button,
        spot: HitSpot,
        clicks: usize,
    },
    Moved {
        at: Point,
    },
    /// Захваченный указатель, нажатый в `spot`, тянут в точку `at`. `autoscroll_seconds` -
    /// автопрокрутка: указатель стоит за краем, столько секунд прошло с прошлого шага.
    Drag {
        at: Point,
        spot: HitSpot,
        autoscroll_seconds: Option<f64>,
    },
    /// Захваченный указатель отпущен; `moved` - его тянули.
    Release {
        at: Point,
        spot: HitSpot,
        moved: bool,
    },
    /// Перетаскивание отменено.
    Cancel(HitSpot),
    /// Колесо или тачпад, как их отдаёт окно.
    Wheel {
        at: Point,
        delta: MouseScrollDelta,
        phase: TouchPhase,
    },
    /// Жест масштаба на тачпаде.
    Pinch {
        at: Point,
        delta: f64,
        phase: TouchPhase,
    },
    /// Указатель встал на место `HitSpot` или ушёл с него.
    Enter(HitSpot),
    Leave(HitSpot),
    /// Область закрывается.
    Close,
    /// Фокус - ребёнку контейнера.
    FocusChild(AreaKey),
    /// Выбор в окошке вопроса о файле владельца.
    FileQuestionAnswered {
        key: FileQuestionId,
        choice: usize,
    },
}
