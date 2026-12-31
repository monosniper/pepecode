//! Ввод: действия, места под указателем и сам ввод в области. Клавиши разбирает `keys`, указатель -
//! `pointer`.

mod composition;
mod keys;
mod pointer;
mod tooltip;

use pepe_ui::draw::parts::StatusSlot;
use std::sync::Arc;

pub use pepe_lib::editor::input_field::{Preedit, TextInput};
use pepe_lib::editor::split_tree::PaneId;
use pepe_ui::draw::parts::{
    BranchFormSpot, BranchesSpot, ChangeCardSpot, ChangesSpot, CommitGuardButton, DiffTabSpot,
    FinderSpot, MergeSpot, OutputSpot, PreviewSpot, RenamePreviewSpot, RequestsSpot, SettingsSpot,
    ToastSpot, TooltipCard, UpdateCardSpot, ViewerSpot,
};
use pepe_ui::draw::parts::{FilesHeaderSpot, LanguageListSpot, RuleMenuSpot};
pub use pepe_ui::keys::{Context, KeyAction, Mods, Shortcut};
use winit::event::{MouseScrollDelta, TouchPhase};
pub use winit::window::{CursorIcon, ResizeDirection};

use super::view::{AreaKey, FileQuestionId, Point, Rect};
pub(super) use composition::CompositionState;
pub use keys::has_handler;
pub(super) use pointer::PointerState;
#[cfg(test)]
pub(crate) use pointer::{
    AUTOSCROLL_INTERVAL, AUTOSCROLL_MAX_STEP, DOUBLE_CLICK_TIME, DRAG_THRESHOLD,
};
#[cfg(test)]
pub(crate) use tooltip::TOOLTIP_DELAY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Действие раскладки клавиш.
    Key(KeyAction),
    /// Меню места, по которому нажали. Открывает его владелец области; о чём меню, говорит
    /// `HitSpot`.
    Menu,
    MainMenu,
    Quit,
}

/// Место в области, на которое указывают или с которого пришло действие. Насколько оно подробно,
/// решает владелец области.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitSpot {
    /// Действие пришло с клавиатуры.
    Keyboard,
    /// Место, которое область не отличает от остальных.
    Unnamed,
    /// Текст, в любой его точке.
    Text,
    Scrollbar,
    /// Значок свёртки у строки с этим номером.
    Fold(usize),
    /// Подпись вместо свёрнутых строк, у первой из них.
    FoldedLines(usize),
    /// Подпись свёрнутых строк без изменений под строкой с этим номером.
    UnchangedLines(usize),
    /// Значок реализаций у строки.
    ImplementationIcon(usize),
    /// Отметка изменения слева от текста; число - его номер.
    LineChange(usize),
    /// Отметка замечаний у полосы прокрутки с номером строки.
    ProblemMark(usize),
    /// Значок докблока и сам оформленный блок; число - его первая строка.
    Docblock(usize),
    /// Ссылка в оформленном докблоке: первая строка блока и номер ссылки в нём.
    DocblockLink(usize, usize),
    /// Подпись после конца строки.
    LineEndNote(usize),
    /// Удалённая строка в сравнении прямо в тексте; число - её номер в прежнем тексте.
    RemovedLine(usize),
    /// Поле редактора вокруг текста.
    EditorMargin,
    MenuButton,
    /// Кнопка ветки в заголовке.
    Branch,
    /// Кнопки "Открыть MR", "Закрыть MR" и "Обновить MR".
    OpenRequest,
    CloseRequest,
    RefreshRequest,
    /// Место окна предпросмотра переименования.
    RenamePreview(RenamePreviewSpot),
    /// Поле фильтра над файлами открытого запроса.
    RequestFilter,
    /// Место окошка "Открыть MR".
    Requests(RequestsSpot),
    CloseButton,
    Minimize,
    Maximize,
    /// Шапка окошка, за которую его двигают.
    DragHandle,
    /// Правая граница панели файлов или списка, показанного на её месте.
    PanelDivider,
    /// Правая граница колонки авторов строк.
    BlameDivider,
    /// Автор строки с этим номером в колонке авторов.
    BlamedLine(usize),
    /// То же, но строка удалена, а номер - в прежнем тексте.
    BlamedOldLine(usize),
    /// Граница перед панелью редактора с этим номером.
    PaneDivider(PaneId),
    /// Вкладка панели; `cross` - её значок закрытия.
    Tab {
        pane: PaneId,
        index: usize,
        cross: bool,
    },
    /// Полоса вкладок панели мимо вкладок.
    TabBar(PaneId),
    /// Стрелка у края полосы вкладок узкой панели.
    TabArrow {
        pane: PaneId,
        is_forward: bool,
    },
    /// Кнопка действия в пустом редакторе.
    EmptyEditorButton(KeyAction),
    /// Значок в пустом редакторе.
    Logo,
    WindowEdge(ResizeDirection),
    /// Край внутреннего окна, за который меняют его размер.
    DialogEdge(ResizeDirection),
    /// Сообщение строки статуса, которое открывает журнал.
    Notice,
    /// Нажимаемая часть строки статуса.
    StatusPart(StatusSlot),
    /// Место списка языков показанного файла.
    LanguageList(LanguageListSpot),
    /// Место меню правила для файлов, похожих на показанный.
    RuleMenu(RuleMenuSpot),
    /// Ход работы в строке статуса, которую можно остановить: под указателем у него виден крестик.
    WorkIndicator,
    /// Крестик у хода работы, который её останавливает.
    StopWork,
    /// Уведомление git по его номеру в стопке и место в нём.
    Toast(usize, ToastSpot),
    /// Строка окошка веток или стрелка в ней.
    Branches(BranchesSpot),
    /// Место окошка с именем ветки.
    BranchForm(BranchFormSpot),
    /// Место окна "Слияние".
    Merge(MergeSpot),
    /// Место вкладки "Сравнение".
    Diff(DiffTabSpot),
    /// Кнопка окошка изменения.
    ChangeCard(ChangeCardSpot),
    /// Кнопка окошка о сдвиге подмодуля в индексе.
    CommitGuard(CommitGuardButton),
    /// Место вкладки "Изменения".
    Changes(ChangesSpot),
    /// Место окошка с выводом git.
    Output(OutputSpot),
    /// Кнопка или ссылка плашки обновления.
    UpdateCard(UpdateCardSpot),
    /// Кнопка окошка по её номеру.
    DialogButton(usize),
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
    SettingsButton,
    /// Кнопка свёрнутой панели файлов.
    CollapsedPanel,
    /// Место в просмотре вкладки не с текстом.
    Viewer(ViewerSpot),
    /// Место предпросмотра справа.
    Preview(PreviewSpot),
    Settings(SettingsSpot),
}

impl HitSpot {
    /// Нажатие сюда ставит курсор и начинает выделение, как нажатие в текст.
    pub fn is_text(self) -> bool {
        matches!(self, HitSpot::Text | HitSpot::RemovedLine(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TooltipContent {
    pub text: TooltipText,
    /// Место в окне, у которого показать подсказку.
    pub anchor: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TooltipText {
    /// Название кнопки и её действие; сочетание клавиш подписывает раскладка. Видна сразу, справа
    /// от кнопки.
    Button {
        name: &'static str,
        action: Option<KeyAction>,
    },
    /// Строка. Видна после задержки, снизу.
    Text(Arc<str>),
    /// Карточка с несколькими строками. Видна после задержки, снизу.
    Card(Arc<TooltipCard>),
}

/// Ответ владельца области о том, что в ней под точкой.
#[derive(Clone, Debug, PartialEq)]
pub struct HitInfo {
    /// Действие левой кнопки; `None` - нажатие получает сам владелец.
    pub action: Option<Action>,
    pub menu_action: Option<Action>,
    pub spot: HitSpot,
    pub cursor_icon: CursorIcon,
    /// Счёт нажатий подряд продолжается, пока они попадают в одно и то же место.
    pub click_group: (usize, usize),
    /// Указатель за краем того, что прокручивается при перетаскивании: пока он там стоит, владелец
    /// получает шаги `Input::Drag` и без его движения.
    pub autoscrolls: bool,
    /// Какой ввод в этой точке достаётся области ниже.
    pub passes_through: PassThrough,
    /// Нажатие не переводит фокус в область: так у кнопок.
    pub keeps_focus: bool,
    /// Левое нажатие сюда при открытом меню только закрывает меню.
    pub click_only_closes_menu: bool,
    pub tooltip: Option<TooltipContent>,
}

/// Ввод, который область в этой точке не берёт: он достаётся области под ней.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassThrough {
    /// Нажатие любой кнопкой. Для строки ввода это нажатие мимо, и оно её закрывает.
    pub press: bool,
    /// Нажатие только правой кнопкой.
    pub right_press: bool,
    pub hover: bool,
    pub wheel: bool,
    /// Колесо и жест масштаба достаются не области ниже, а тексту, куда идут клавиши редактора: так
    /// у всего, что само не прокручивается.
    pub wheel_to_text: bool,
}

impl PassThrough {
    /// Не берёт ли область нажатие кнопки `button`.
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
    /// Отдаёт колесо в этой точке тексту, куда идут клавиши редактора.
    pub fn with_wheel_to_text(self) -> Self {
        let passes_through = PassThrough {
            wheel_to_text: true,
            ..self.passes_through
        };

        HitInfo {
            passes_through,
            ..self
        }
    }

    fn button_action(&self, button: Button) -> Option<Action> {
        match button {
            Button::Left => self.action,
            Button::Right => self.menu_action,
            Button::Middle | Button::Back | Button::Forward => None,
        }
    }
}

/// Как ведёт себя указатель, захваченный нажатой областью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCapture {
    /// Тянут место или границу. Начинается с первого движения; когда указатель уходит из окна, он
    /// отпущен; Esc перетаскивания не отменяет.
    Drag,
    /// Выделяют мышью в поле. То же, но вид указателя зависит от места под ним.
    FieldSelection,
    /// Двигают само окошко. То же, но указатель сразу показан сжатой ладонью.
    MoveDialog,
    /// Перетаскивают предмет. Начинается, когда указатель отошёл от места нажатия; уход из окна и
    /// Esc отменяют перетаскивание.
    DragItem,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Action(KeyAction, HitSpot),
    Text(TextInput),
    /// Нажатие, которого область не берёт: какое действие и текст оно даст областям ниже. Приходит
    /// раньше, чем они его получат.
    UnhandledKey {
        action: Option<KeyAction>,
        text: Option<String>,
    },
    /// Нажатие для области, которая получает сочетания; `None` - у клавиши сочетания нет.
    Shortcut(Option<Shortcut>),
    /// Нажатие в место `spot`; `clicks` - которое подряд.
    Pointer {
        at: Point,
        button: Button,
        spot: HitSpot,
        clicks: usize,
    },
    Moved {
        at: Point,
    },
    /// Захваченный указатель, нажатый в `spot`, тянут в точку `at`. `autoscroll_seconds` есть у
    /// шага автопрокрутки, когда указатель стоит за краем: столько секунд прошло с прошлого шага.
    Drag {
        at: Point,
        spot: HitSpot,
        autoscroll_seconds: Option<f64>,
    },
    /// Захваченный указатель отпущен; `is_dragged` - перед этим его тянули.
    Release {
        at: Point,
        spot: HitSpot,
        is_dragged: bool,
    },
    Cancel(HitSpot),
    /// Колесо или тачпад в тех единицах, в которых их сообщает окно.
    Wheel {
        at: Point,
        delta: MouseScrollDelta,
        phase: TouchPhase,
    },
    Pinch {
        at: Point,
        delta: f64,
        phase: TouchPhase,
    },
    /// Указатель пришёл на место `HitSpot`.
    Enter(HitSpot),
    /// Указатель ушёл с места `HitSpot`.
    Leave(HitSpot),
    /// Область просят закрыться.
    Close,
    /// Контейнеру: фокус получает этот его ребёнок.
    FocusChild(AreaKey),
    /// Владельцу вопроса о файле: что выбрали в окошке.
    FileQuestionAnswered {
        key: FileQuestionId,
        choice: usize,
    },
}
