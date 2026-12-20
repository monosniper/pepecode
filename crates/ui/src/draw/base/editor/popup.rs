//! Всплывающие списки у точки редактора: меню, места в файлах, дополнение.

use crate::draw::base::{
    Face, Painter,
    kit::{self, Canvas, Icon},
    size,
};
use crate::syntax::Span;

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
pub(crate) const HEAD: f32 = 24.0;
pub(crate) const MENU_MIN: f32 = 240.0;
pub(crate) const PLACES: f32 = 440.0;
pub(crate) const USAGES: f32 = 640.0;
pub(crate) const COMPLETION: f32 = 360.0;
pub(crate) const BADGE: f32 = 18.0;
/// Сторона кнопки-переключателя вида мест в шапке.
pub(crate) const FILTER: f32 = 20.0;
/// Промежуток между подписью пункта меню и его клавишей.
pub(crate) const KEY_GAP: f32 = 24.0;

/// Знак в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign<'a> {
    None,
    /// Значок набора.
    Icon(Icon),
    /// Значок набора цветом предупреждения (лампочка исправлений).
    Warm(Icon),
    /// Значок типа файла с этим именем.
    File(&'a str),
    /// Буква вида варианта дополнения в рамке своего цвета.
    Kind(char, u32),
}

/// Строка всплывающего списка.
#[derive(Clone, Copy)]
pub struct PopRow<'a> {
    pub text: &'a str,
    /// Вторая часть: путь места, пояснение варианта, подпись под пунктом меню.
    pub sub: &'a str,
    /// Клавиша пункта меню справа.
    pub key: &'a str,
    /// Совпавшие с набранным символы `text` и `sub`: подчёркнуты.
    pub marks: (&'a [usize], &'a [usize]),
    pub sign: Sign<'a>,
    /// `text` - код: участки подсветки и найденное имя (символы).
    pub code: Option<(&'a [Span], (usize, usize))>,
    /// Недавний проект: у выбранной и под указателем строки меню крестик "Убрать из
    /// недавних" (`PopupSpot::Forget`).
    pub forget: bool,
    /// Пункт меню сейчас не сработает: подпись и клавиша серые, выбрать его можно.
    pub off: bool,
}

/// Вид всплывающего списка.
#[derive(Clone, Copy)]
pub enum PopupKind<'a> {
    /// Меню; `tall` - пункты с подписью под текстом.
    Menu { tall: bool },
    /// Места в файлах: шапка с заголовком и именем, внизу набранное и счётчик; `filters` -
    /// переключатели видов мест (значок, подсказка и скрыт ли вид), у списка мест без них
    /// пусто; `wide` - строки с кодом.
    Places {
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
    pub rows: &'a [PopRow<'a>],
    pub picked: usize,
    pub look: PopupKind<'a>,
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

impl Painter {
    /// Подчёркивает розовой чертой символы `marks` подписи `text` начертания `face`, написанной
    /// от точки `at` (верх строки начертания).
    pub(crate) fn underline(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        face: Face,
        (text, marks): (&str, &[usize]),
        (x, top): (f32, i32),
    ) {
        if marks.is_empty() {
            return;
        }
        let laid = kit::label(&mut self.labels, &mut self.fonts, face, text, scale);
        let stops = &laid.stops;
        let under = top + laid.baseline.round() as i32 + size(3.0, scale) as i32 - 1;
        let thick = size(1.0, scale);
        let count = text.chars().count();
        for &mark in marks.iter().filter(|&&mark| mark < count) {
            let (Some(&from), Some(&to)) = (stops.get(mark), stops.get(mark + 1)) else {
                continue;
            };
            canvas.fill(x + from, x + to, under, thick, self.theme.accent);
        }
    }
}
