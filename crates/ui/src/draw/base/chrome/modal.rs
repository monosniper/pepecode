//! Модальное окошко посреди окна по ДС (`pc-modal`): затемнение, поднятое окно с тенью e2,
//! значок, заголовок 16/22 и кнопка закрытия, пояснение 13/20 с переносом по измеренной ширине
//! (первой строкой может идти имя файла плашкой кода), список файлов с флажками, подпись и ряд
//! кнопок: тихие и опасная слева, вторичная и основная справа, выбранная клавишами - в кольце.

use crate::draw::base::Rect;

/// Размеры доски при масштабе 1: поля 20/24/16, шапка 24, промежутки 8, 12 и 20, строка
/// пояснения 20, строки списка 24 с полями 12, кнопки 32 (тихие 28) с полями 16 (12) через 8.
pub(crate) const PAD_TOP: f32 = 20.0;
pub(crate) const PAD_SIDE: f32 = 24.0;
pub(crate) const PAD_BOTTOM: f32 = 16.0;
pub(crate) const HEAD: f32 = 24.0;
pub(crate) const HEAD_GAP: f32 = 8.0;
pub(crate) const BODY_LINE: f32 = 20.0;
pub(crate) const LIST_GAP: f32 = 12.0;
pub(crate) const LIST_PAD: f32 = 12.0;
pub(crate) const ROW: f32 = 24.0;
pub(crate) const NOTE_GAP: f32 = 8.0;
pub(crate) const NOTE: f32 = 16.0;
pub(crate) const FOOT_GAP: f32 = 20.0;
pub(crate) const BUTTON: f32 = 32.0;
pub(crate) const BUTTON_SMALL: f32 = 28.0;
pub(crate) const BUTTON_GAP: f32 = 8.0;
pub(crate) const QUIET_PAD: f32 = 12.0;

/// Вид кнопки окошка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    /// Без подложки, слева (`pc-btn-quiet`).
    Quiet,
    /// Без подложки, красная надпись, слева (`pc-btn-danger-quiet`).
    Danger,
    /// С рамкой, справа (`pc-btn-secondary`).
    Secondary,
    /// Залитая, справа; клавиша Enter на ней, когда она выбрана (`pc-btn-primary`).
    Primary,
}

impl Role {
    pub(crate) fn left(self) -> bool {
        matches!(self, Role::Quiet | Role::Danger)
    }
}

/// Что выбрано клавишами: строка списка или кнопка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Focus {
    Row(usize),
    Button(usize),
}

/// Место в окошке для карты кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModalSpot {
    Button(usize),
    /// Строка списка с флажком.
    Check(usize),
    /// Кнопка закрытия в шапке.
    Close,
    /// Шапка: за неё окошко тянут.
    Head,
}

/// Строка списка: имя файла, каталог приглушённо, флажок.
pub struct Check<'a> {
    pub name: &'a str,
    pub dir: &'a str,
    pub on: bool,
}

/// Окошко для отрисовки.
pub struct Dialog<'a> {
    /// Ширина при масштабе 1.
    pub width: f32,
    /// Значок предупреждения перед заголовком.
    pub warning: bool,
    pub title: &'a str,
    /// Есть кнопка закрытия: окошко закрывается и по Esc.
    pub close: bool,
    /// Имя файла плашкой кода в начале пояснения; пустое - без плашки.
    pub name: &'a str,
    pub text: &'a str,
    pub checks: &'a [Check<'a>],
    /// Подпись под списком приглушённо; пустая - без неё.
    pub note: &'a str,
    pub buttons: &'a [(&'a str, Role)],
    pub focus: Focus,
    /// Сдвиг от места посреди окна, в пикселях.
    pub shift: (f32, f32),
}

/// Место окна `rect`, сдвинутого на `shift` и не выходящего за область `width` на `height`,
/// и сдвиг после упора в края.
pub(crate) fn moved(
    rect: Rect,
    shift: (f32, f32),
    (width, height): (usize, usize),
) -> (Rect, (f32, f32)) {
    let left = (rect.left + shift.0).clamp(0.0, (width as f32 - rect.width).max(0.0));
    let most = (height as i32 - rect.height as i32).max(0);
    let top = (rect.top + shift.1.round() as i32).clamp(0, most);
    let shift = (left - rect.left, (top - rect.top) as f32);

    (Rect { left, top, ..rect }, shift)
}
