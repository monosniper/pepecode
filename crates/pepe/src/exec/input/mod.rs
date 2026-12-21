//! Стадия ввода: действие, что под точкой, ввод в область; клавиши - `keys`, указатель -
//! `pointer`.

mod keys;
mod pointer;
mod tips;

use std::sync::Arc;

use pepe_ui::draw::pen::HeadSpot;
use pepe_ui::draw::pen::{AsideSpot, FinderSpot, FormSpot, ViewSpot};
pub use pepe_ui::keys::{Act as K, Context, Mods, Stroke};
use winit::event::{MouseScrollDelta, TouchPhase};
pub use winit::window::{CursorIcon as Cursor, ResizeDirection};

use super::view::{AreaRef, Point, Rect, StandingId};
pub use keys::offers;
pub(super) use pointer::Pointing;

/// Действие.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Действие раскладки клавиш.
    Key(K),
    /// Меню под точкой нажатия: чьё оно и о чём, говорит область и её `Source`, открывает его
    /// владелец области.
    Menu,
    MainMenu,
    Quit,
}

/// Откуда нажатие и что под указателем; гранулярность задаёт владелец области.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Клавиша.
    Keyboard,
    /// Место без своего источника.
    Nowhere,
    /// Текст: место в нём не важно.
    Text,
    /// Полоса прокрутки.
    Scrollbar,
    /// Знак свёртки у строки.
    Fold(usize),
    /// Плашка свёрнутой строки.
    Plate(usize),
    /// Знак реализаций у строки.
    Sign(usize),
    /// Отметка замечаний строки у полосы прокрутки.
    Mark(usize),
    /// Знак докблока с первой строкой и сам оформленный блок.
    Doc(usize),
    /// Ссылка оформленного докблока с первой строкой: её номер в блоке.
    Link(usize, usize),
    /// Подпись после конца строки.
    Note(usize),
    /// Поле редактора вокруг текста.
    Around,
    MenuButton,
    /// Кнопка ветки в заголовке.
    Branch,
    CloseButton,
    Minimize,
    Maximize,
    /// Граница панели файлов, шапка окошка.
    Grip,
    /// Граница между панелями редактора.
    PaneGrip,
    /// Вкладка полосы левой или правой панели; `cross` - её знак закрытия.
    Tab {
        right: bool,
        index: usize,
        cross: bool,
    },
    /// Кнопка действия в пустом редакторе.
    Empty(K),
    /// Знак в пустом редакторе.
    Logo,
    /// Край окна.
    Edge(ResizeDirection),
    /// Сообщение строки статуса, которое открывает журнал.
    Notice,
    /// Кодировка в строке статуса.
    Encoding,
    /// Вариант окошка.
    Choice(usize),
    /// Строка окошка с флажком.
    Check(usize),
    /// Строка меню, дерева, списка.
    Row(usize),
    /// Крестик строки меню.
    Forget(usize),
    /// Вид использований в шапке списка мест.
    Filter(usize),
    /// Имя в шапке, которое не влезло.
    Name,
    /// Часть строки или окошка поиска.
    Finder(FinderSpot),
    /// Кнопка шапки панели файлов.
    Head(HeadSpot),
    /// Кнопка настроек под панелью файлов.
    Footer,
    /// Кнопка полоски спрятанной панели файлов.
    Rail,
    /// Место вида вкладки не текста.
    View(ViewSpot),
    /// Место предпросмотра справа.
    Aside(AsideSpot),
    /// Место экрана настроек.
    Form(FormSpot),
}

/// Подсказка места под указателем.
#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    pub text: TipText,
    /// Место в окне, у которого она встаёт.
    pub spot: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TipText {
    /// Кнопка: название и её действие, подпись сочетания - из раскладки. Сразу, справа.
    Button { name: &'static str, act: Option<K> },
    /// Строка: после паузы, снизу.
    Text(Arc<str>),
}

/// Что под точкой области; отвечает её владелец.
#[derive(Clone, Debug, PartialEq)]
pub struct Under {
    /// Действие левой кнопки; `None` - нажатие уходит владельцу как есть.
    pub act: Option<Act>,
    /// Действие правой кнопки.
    pub menu: Option<Act>,
    pub source: Source,
    pub cursor: Cursor,
    /// Место, в которое считаются нажатия подряд.
    pub spot: (usize, usize),
    /// Точка за краем того, что тянут: владелец получает шаги протяжки и без движения указателя.
    pub beyond: bool,
    /// Что в этой точке идёт мимо области.
    pub past: Past,
    /// Нажатие клавиш области не отдаёт: кнопка.
    pub still: bool,
    /// Левое нажатие мимо открытого меню сюда только закрывает меню.
    pub deaf_under_menu: bool,
    pub tip: Option<Tip>,
}

/// Ввод, который область в этой точке не берёт: он достаётся тому, кто под ней.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Past {
    /// Нажатие - мимо области: строку ввода оно закрывает.
    pub press: bool,
    /// Нажатие правой кнопкой - мимо области, левой - ей.
    pub right: bool,
    pub hover: bool,
    pub wheel: bool,
    /// Колесо и щипок - мимо всего под точкой, тексту, куда ведут клавиши редактора: так у
    /// всего, что само не листается.
    pub text: bool,
}

impl Past {
    /// Мимо ли области нажатие кнопки `button`.
    fn pressed(self, button: Button) -> bool {
        self.press || button == Button::Right && self.right
    }
}

impl Default for Under {
    fn default() -> Self {
        Under {
            act: None,
            menu: None,
            source: Source::Nowhere,
            cursor: Cursor::Default,
            spot: (0, 0),
            beyond: false,
            past: Past::default(),
            still: false,
            deaf_under_menu: false,
            tip: None,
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

impl Under {
    /// Колесо в этой точке - тексту, куда ведут клавиши редактора.
    pub fn rolls_text(self) -> Self {
        let past = Past {
            text: true,
            ..self.past
        };

        Under { past, ..self }
    }

    /// Действие кнопки `button`.
    fn act(&self, button: Button) -> Option<Act> {
        match button {
            Button::Left => self.act,
            Button::Right => self.menu,
            Button::Middle | Button::Back | Button::Forward => None,
        }
    }
}

/// Что делает захват указателя нажатой областью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    /// Ведут место или край: с первого движения; ушедший из окна указатель отпускает, Esc идёт
    /// мимо.
    Hold,
    /// Ведут выделение в поле: то же, а вид указателя - по месту под ним.
    Field,
    /// Двигают само окошко: то же, а указатель сразу - сжатая ладонь.
    Shove,
    /// Несут вещь: начинается, когда указатель отошёл от места нажатия; уход из окна и Esc
    /// отменяют.
    Carry,
}

/// Ввод в область.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Act(K, Source),
    Text(String),
    /// Нажатие, которого область не берёт: действие, которое оно сделает ниже, и набранное им.
    /// Приходит раньше самого действия.
    Passed {
        act: Option<K>,
        text: Option<String>,
    },
    /// Нажатие области, которая берёт сочетания; `None` - у клавиши сочетания нет.
    Stroke(Option<Stroke>),
    /// Нажатие в место `source`, `clicks`-е подряд.
    Pointer {
        at: Point,
        button: Button,
        source: Source,
        clicks: usize,
    },
    Moved {
        at: Point,
    },
    /// Захваченный указатель, нажатый в `source`, ведут в точку `at`. `pull` - указатель стоит за
    /// краем: столько секунд прошло с прошлого шага.
    Drag {
        at: Point,
        source: Source,
        pull: Option<f64>,
    },
    /// Захваченный указатель отпущен; `moved` - его вели.
    Drop {
        at: Point,
        source: Source,
        moved: bool,
    },
    /// Протяжка отменена.
    Cancel(Source),
    /// Колесо или тачпад, как их отдаёт окно.
    Wheel {
        at: Point,
        delta: MouseScrollDelta,
        phase: TouchPhase,
    },
    /// Щипок тачпада.
    Pinch {
        at: Point,
        delta: f64,
        phase: TouchPhase,
    },
    /// Указатель встал на место `Source` или ушёл с него.
    Enter(Source),
    Leave(Source),
    /// Область закрывается.
    Close,
    /// Клавиши - ребёнку контейнера.
    Activate(AreaRef),
    /// Выбор в окошке стоящего вопроса владельца.
    Chosen {
        key: StandingId,
        choice: usize,
    },
}
