//! Сообщения `Popup` (всплывающий список) и ответы окошек и меню спросившему.

use pepe_ui::keys::{Act, Context, Stroke};

use crate::app::ask::{Asker, Message, Ticket};
use crate::chrome::popup::Popup;
use crate::paint;

/// Сообщение всплывающему списку.
#[derive(Debug)]
pub(crate) enum PopupMsg {
    /// Меню с данными вместо открытого (прежнему спросившему - `Dismissed`): строки - у
    /// спросившего, выбор - ответ `Chosen` ему.
    Show {
        menu: MenuView,
        items: Vec<Item>,
        asker: Asker<Popup>,
    },
    /// Меню действий вместо открытого: вопроса нет, выбор - `KeymapMsg::Act` с `context`.
    Offer {
        menu: MenuView,
        acts: Vec<Act>,
        /// Переключатели из `acts`, которые включены: пункт - выключить.
        on: Vec<Act>,
        context: Context,
    },
    /// Строки открытого меню вопроса `ticket`; меню другого вопроса или закрытое - ничего.
    Reload { ticket: Ticket, items: Vec<Item> },
    /// Клавиша при открытом списке (слой `Menu`).
    Key(MenuKey),
    /// Нажатие на открытом списке у места `spot`; `aside` - с Shift: в соседнюю панель.
    Press { spot: paint::PopupSpot, aside: bool },
    /// Меню снято без выбора; спросившему - `Dismissed`.
    Close,
}

/// Клавиша открытого списка: действие раскладки, сочетание и набранный текст.
#[derive(Debug)]
pub(crate) struct MenuKey {
    pub(crate) act: Option<Act>,
    /// Сочетание: цифра в списке использований - вид мест.
    pub(crate) stroke: Option<Stroke>,
    pub(crate) text: Option<String>,
    pub(crate) repeat: bool,
    /// Зажаты Ctrl или Alt.
    pub(crate) held: bool,
    pub(crate) shift: bool,
}

/// Где и как встаёт меню.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MenuView {
    pub(crate) at: Anchor,
    /// `at` - от угла окна, меню - поверх панели и вкладок; иначе - от угла редактора.
    pub(crate) over_window: bool,
    /// Пункты с подписью под текстом.
    pub(crate) tall: bool,
}

impl MenuView {
    /// Меню у точки окна `at` поверх панели и вкладок.
    pub(crate) fn window(at: (f64, f64)) -> Self {
        Self {
            at: Anchor::Point(at),
            over_window: true,
            tall: false,
        }
    }
}

/// Место всплывающего: точку якоря считает кадр.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Anchor {
    Point((f64, f64)),
    /// Над кодировкой в строке статуса.
    Encoding,
}

/// Строка всплывающего списка.
#[derive(Debug, Clone, Default)]
pub(crate) struct Item {
    pub(crate) text: String,
    /// Путь места, пояснение варианта, подпись под пунктом.
    pub(crate) sub: String,
    /// Клавиша пункта меню.
    pub(crate) key: String,
    pub(crate) sign: Option<RowSign>,
    /// `text` - строка кода места: участки подсветки, найденное имя (символы) и место текста
    /// в строке файла.
    pub(crate) code: Option<(
        Vec<crate::lang::syntax::Span>,
        (usize, usize),
        crate::lang::syntax::pieces::Spot,
    )>,
    /// Виды места использования битами (`usage_kinds`); у строки без кода - ноль.
    pub(crate) kinds: u8,
    /// Недавний проект: у строки крестик "Убрать из недавних".
    pub(crate) forget: bool,
}

/// Знак в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RowSign {
    /// Папка недавнего проекта.
    Folder,
    /// Выбор папки.
    FolderOpen,
    /// Нынешнее значение: галочка.
    Check,
    /// Исправление: лампочка цветом предупреждения.
    Fix,
    /// Буква вида варианта дополнения в рамке цвета `u32`.
    Kind(char, u32),
}

impl RowSign {
    /// Знак строки для отрисовки.
    pub(crate) fn sign(self) -> paint::Sign<'static> {
        match self {
            Self::Folder => paint::Sign::Icon(paint::Icon::Folder),
            Self::FolderOpen => paint::Sign::Icon(paint::Icon::FolderOpen),
            Self::Check => paint::Sign::Icon(paint::Icon::Check),
            Self::Fix => paint::Sign::Warm(paint::Icon::Bulb),
            Self::Kind(letter, color) => paint::Sign::Kind(letter, color),
        }
    }
}

impl Item {
    /// Пункт меню с клавишей `key`.
    pub(crate) fn plain(text: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            key: key.into(),
            ..Self::default()
        }
    }
}

impl Message for PopupMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}

/// Ответ окошка или меню по `Asker`.
#[derive(Debug)]
pub(crate) enum PopupAnswer {
    /// Нажата кнопка окошка; `checks` - флажки его строк.
    Pressed { button: usize, checks: Vec<bool> },
    /// Выбран пункт меню (номер среди всех строк); `aside` - в соседнюю панель.
    Chosen {
        item: usize,
        #[expect(dead_code, reason = "место в соседней панели - Т8")]
        aside: bool,
    },
    /// Пункт списка убран: меню остаётся, спросивший шлёт `Reload`.
    Forget(usize),
    /// Фильтр меню сменён.
    #[expect(dead_code, reason = "фильтр мест - Т8")]
    Filter(u8),
    /// Окошко или меню снято без ответа.
    Dismissed,
}
