//! Всплывающие списки у точки редактора: меню, места в файлах, дополнение.

use crate::{draw::Icon, syntax::Span};

/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub const POPUP_ROWS: usize = 15;

/// Размеры при масштабе 1: строка (`size-row`), строка с подписью в меню, отступ меню внутри,
/// поля строки, промежуток между частями строки, шапка и строка набранного списка мест,
/// наименьшая ширина меню, ширина списка мест и дополнения, буква вида.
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
/// Сторона кнопки-переключателя вида мест в шапке.
pub(crate) const FILTER: f32 = 20.0;
/// Промежуток между подписью пункта меню и его клавишей.
pub(crate) const KEY_GAP: f32 = 24.0;

/// Значок в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowIcon<'a> {
    None,
    /// Значок набора.
    Icon(Icon),
    /// Значок набора цветом предупреждения (лампочка исправлений).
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
    /// Вторая часть: путь места, пояснение варианта, подпись под пунктом меню.
    pub sub: &'a str,
    /// Клавиша пункта меню справа.
    pub key: &'a str,
    /// Совпавшие с набранным символы `text` и `sub`: подчёркнуты.
    pub marks: (&'a [usize], &'a [usize]),
    pub icon: RowIcon<'a>,
    /// `text` - код: участки подсветки и найденное имя (символы).
    pub code: Option<(&'a [Span], (usize, usize))>,
    /// Недавний проект: у выбранной и под указателем строки меню крестик "Убрать из
    /// недавних" (`PopupSpot::Forget`).
    pub forget: bool,
    /// Пункт меню сейчас не сработает: подпись и клавиша серые, выбрать его можно.
    pub disabled: bool,
}

/// Вид всплывающего списка.
#[derive(Clone, Copy)]
pub enum PopupKind<'a> {
    /// Меню; `tall` - пункты с подписью под текстом.
    Menu { tall: bool },
    /// Места в файлах: шапка с заголовком и именем, внизу набранное и счётчик; `filters` -
    /// переключатели видов мест (значок, подсказка и скрыт ли вид), у списка мест без них
    /// пусто; `wide` - строки с кодом.
    Locations {
        title: &'a str,
        name: &'a str,
        typed: &'a str,
        counter: &'a str,
        filters: &'a [(Icon, &'static str, bool)],
        wide: bool,
    },
    /// Дополнение: подвал "Tab - вставить" и сводка вариантов.
    Completion { summary: &'a str },
}

/// Всплывающий список для отрисовки.
#[derive(Clone, Copy)]
pub struct PopupView<'a> {
    /// Точка, у которой стоит список: под ней, а если снизу мало места - над ней.
    pub at: (f64, f64),
    /// Прокрутка в строках, дробная.
    pub scrolled: f64,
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
    /// Укороченное или скрытое имя в шапке мест: полное - в подсказке.
    Name,
    /// Крестик "Убрать из недавних" у строки с этим номером среди видимых.
    Forget(usize),
}
