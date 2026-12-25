//! Что показывают всплывающие списки у точки редактора - меню, места в файлах, дополнение - и их
//! размеры.

use crate::{draw::Icon, syntax::Span};

/// Сколько строк всплывающего списка видно сразу; остальные доступны прокруткой.
pub const POPUP_ROWS: usize = 15;

/// Размеры при масштабе 1: строка (`size-row`), строка меню с подписью, отступ строк от краёв
/// списка, поля строки, промежуток между частями строки, шапка списка мест (такой же высоты и
/// строка набранного внизу), наименьшая ширина меню, ширина списка мест, списка использований и
/// дополнения, сторона значка с буквой вида.
pub(crate) const ROW: f32 = 24.0;
pub(crate) const TALL: f32 = 40.0;
pub(crate) const INSET: f32 = 4.0;
pub(crate) const PAD: f32 = 8.0;
pub(crate) const GAP: f32 = 8.0;
pub(crate) const HEADER_HEIGHT: f32 = 24.0;
pub(crate) const MENU_MIN: f32 = 240.0;
pub(crate) const LOCATIONS_WIDTH: f32 = 440.0;
pub(crate) const USAGES_WIDTH: f32 = 640.0;
pub(crate) const COMPLETION_WIDTH: f32 = 360.0;
pub(crate) const BADGE: f32 = 18.0;
/// Сторона кнопки в шапке, которая отбирает места по виду.
pub(crate) const FILTER: f32 = 20.0;
/// Промежуток между подписью пункта меню и его клавишей.
pub(crate) const KEY_GAP: f32 = 24.0;

/// Значок в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowIcon<'a> {
    None,
    /// Значок из набора.
    Icon(Icon),
    /// Значок из набора цвета предупреждения: лампочка исправлений.
    Warning(Icon),
    /// Значок типа файла с этим именем.
    File(&'a str),
    /// Буква вида варианта дополнения в рамке своего цвета.
    Kind(char, u32),
}

/// Строка всплывающего списка.
#[derive(Clone, Copy)]
pub struct PopupRow<'a> {
    pub text: &'a str,
    /// Вторая подпись: путь места, пояснение варианта или строка под пунктом меню.
    pub sub: &'a str,
    /// Пункт меню со второй строкой среди пунктов без неё.
    pub is_tall: bool,
    /// Клавиша пункта меню справа.
    pub key: &'a str,
    /// Символы `text` и `sub`, совпавшие с набранным: их подчёркивают.
    pub marks: (&'a [usize], &'a [usize]),
    pub icon: RowIcon<'a>,
    /// Есть, если `text` - код: участки подсветки и найденное имя (номера символов).
    pub code: Option<(&'a [Span], (usize, usize))>,
    /// Строку можно убрать: у выбранной и у той, что под указателем, есть крестик "Убрать из
    /// недавних" (`PopupSpot::Forget`).
    pub forget: bool,
    /// Пункт меню сейчас ничего не сделает: подпись и клавиша серые, но выбрать его можно.
    pub disabled: bool,
}

/// Вид всплывающего списка.
#[derive(Clone, Copy)]
pub enum PopupKind<'a> {
    /// Меню; при `is_tall` вторая строка есть у всех пунктов, иначе - у `tall_rows` из них
    /// (`PopupRow::is_tall`).
    Menu { is_tall: bool, tall_rows: usize },
    /// Места в файлах: шапка с заголовком и именем, внизу набранное и счётчик. `filters` - кнопки,
    /// отбирающие места по виду: значок, подсказка и включена ли; пусто, если их нет. `is_wide` -
    /// широкий список: в его строках код.
    Locations {
        title: &'a str,
        name: &'a str,
        typed_text: &'a str,
        counter: &'a str,
        filters: &'a [(Icon, &'static str, bool)],
        is_wide: bool,
    },
    /// Дополнение: в подвале клавиша вставки и сводка вариантов.
    Completion { summary: &'a str },
}

/// Что показывает всплывающий список.
#[derive(Clone, Copy)]
pub struct PopupView<'a> {
    /// Точка, у которой стоит список: он под ней, а если снизу мало места, то над ней.
    pub at: (f64, f64),
    /// До какой строки прокручен список, возможно дробное.
    pub scroll_offset: f64,
    pub rows: &'a [PopupRow<'a>],
    pub selected: usize,
    pub kind: PopupKind<'a>,
}

/// Что под указателем во всплывающем списке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PopupSpot {
    /// Строка с этим номером среди видимых.
    Row(usize),
    /// Переключатель вида мест в шапке с этим номером.
    Filter(usize),
    /// Имя в шапке списка мест, которое укорочено или скрыто: полное показывает подсказка.
    Name,
    /// Крестик "Убрать из недавних" у строки с этим номером среди видимых.
    Forget(usize),
}
