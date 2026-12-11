//! Сообщения `Popup` (всплывающий список и окошко-вопрос) и ответы окошек и меню спросившему.

use pepe_core::Cursor;
use pepe_ui::keys::{Act, Context, Stroke};

use crate::app::ask::{Asker, Message, Ticket};
use crate::chrome::popup::Popup;
use crate::lsp::language_servers::Places;
use crate::paint;

/// Сообщение всплывающему списку.
#[derive(Debug)]
pub(crate) enum PopupMsg {
    /// Меню с данными вместо открытого (прежнему спросившему - `Dismissed`): строки - у
    /// спросившего, выбор - ответ `Chosen` ему; выбрана строка, отмеченная галочкой.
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
    /// Окошко-вопрос вместо открытого (прежнему спросившему - `Dismissed`), меню снято: ответ -
    /// `Pressed` или `Dismissed` по `asker`.
    Ask {
        question: Box<Question>,
        focus: paint::Focus,
        asker: Asker<Popup>,
    },
    /// Спросивший снимает своё окошко без ответа; окошко другого вопроса остаётся.
    Dismiss(Ticket),
    /// Клавиша при открытом окошке (слой `Modal`).
    ModalKey(Act),
    /// Нажатие в окошке у места `ModalSpot`.
    ModalPress(paint::ModalSpot),
    /// Нажата шапка окошка в точке окна `at`: протяжка, двойное нажатие - окошко на место.
    HeadPress { at: (f64, f64) },
    /// Указатель в точке окна `at`: протягиваемое окошко едет за ним.
    HeadPull { at: (f64, f64) },
    /// Кнопка мыши отпущена: окошко больше не тянут.
    Release,
    /// Цвета строк файла `path` готовы: строки кода его мест в открытом списке перекрашиваются.
    Recolor {
        path: std::path::PathBuf,
        colors: std::sync::Arc<crate::lang::syntax::Colors>,
    },
}

/// Вид окошка-вопроса без данных спросившего: они - у него, ответ - номер кнопки и флажки.
#[derive(Debug)]
pub(crate) struct Question {
    pub(crate) title: String,
    /// Имя плашкой в начале пояснения: файл, команда; пустое - без плашки.
    pub(crate) name: String,
    pub(crate) text: String,
    /// Строки с флажками.
    pub(crate) rows: Vec<(String, bool)>,
    /// Строки - пути: видны именем и папкой от корня проекта.
    pub(crate) paths: bool,
    pub(crate) buttons: Vec<(String, paint::Role)>,
    /// Кнопка Esc и крестика; без неё крестик снимает окошко ответом `Dismissed`.
    pub(crate) cancel: Option<usize>,
    /// Ширина при масштабе 1.
    pub(crate) width: f32,
    /// Значок предупреждения перед заголовком.
    pub(crate) warning: bool,
    /// Надпись кнопки - по отмеченным строкам-путям: сохранить отмеченные (`true` - и выйти).
    pub(crate) save: Option<(usize, bool)>,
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
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuView {
    pub(crate) at: Anchor,
    /// `at` - от угла окна, меню - поверх панели и вкладок; иначе - от угла редактора.
    pub(crate) over_window: bool,
    /// Пункты с подписью под текстом.
    pub(crate) tall: bool,
    /// Список мест: шапка - вид мест и имя, о котором спросили.
    pub(crate) places: Option<(Places, String)>,
    /// Скрытые виды мест использования битами (`Some` - в шапке их переключатели).
    pub(crate) filter: Option<u8>,
    /// Список дополнения: слой `Completion`, свои клавиши, набранное и сводка в шапке.
    pub(crate) completing: Option<Typing>,
}

/// Список дополнения: набранное начало слова (его буквы отмечены в строках) и сводка вариантов
/// по видам в шапке.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Typing {
    pub(crate) typed: String,
    pub(crate) summary: String,
}

impl MenuView {
    /// Список дополнения у места `at` показанного текста: набранное `typed`, сводка `summary`.
    pub(crate) fn completion(at: Cursor, typed: String, summary: String) -> Self {
        Self {
            at: Anchor::Text(at),
            over_window: false,
            completing: Some(Typing { typed, summary }),
            ..Self::window((0.0, 0.0))
        }
    }

    /// Меню у точки окна `at` поверх панели и вкладок.
    pub(crate) fn window(at: (f64, f64)) -> Self {
        Self {
            at: Anchor::Point(at),
            over_window: true,
            tall: false,
            places: None,
            filter: None,
            completing: None,
        }
    }
}

/// Место всплывающего: точку якоря считает кадр.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Anchor {
    Point((f64, f64)),
    /// У места показанного текста: под ним.
    Text(Cursor),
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
    /// Место в файле: файл и строка (знак файла, цвета строки кода).
    pub(crate) place: Option<(std::path::PathBuf, usize)>,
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
    Chosen { item: usize, aside: bool },
    /// Пункт списка убран: меню остаётся, спросивший шлёт `Reload`.
    Forget(usize),
    /// В списке мест скрыт или возвращён вид мест использования с этим номером.
    Filter(u8),
    /// Окошко или меню снято без ответа.
    Dismissed,
}
