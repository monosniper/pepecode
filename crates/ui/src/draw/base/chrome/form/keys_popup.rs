//! Всплывающая поверхность записи вкладки "Клавиши" у плашки (`Elevation::Low`, ширина 360):
//! имя действия, его плашки с плашкой записи и "+", строка итога со значком, кнопки "Отмена" и
//! основная с клавишами. Список под ней не двигается.

use super::keys::KeyChipView;

/// Ширина, поля, высота строки имени, ряда плашек, итога и пояснения, кнопок; промежутки.
pub(crate) const WIDTH: f32 = 360.0;
pub(crate) const PAD: f32 = 12.0;
pub(crate) const NAME: f32 = 20.0;
pub(crate) const CHIPS: f32 = 32.0;
pub(crate) const VERDICT: f32 = 20.0;
pub(crate) const NOTE: f32 = 16.0;
pub(crate) const BUTTON: f32 = 28.0;
pub(crate) const VERDICT_GAP: f32 = 8.0;
pub(crate) const BUTTONS_GAP: f32 = 12.0;
pub(crate) const CHIP_GAP: f32 = 6.0;
pub(crate) const ADD: f32 = 24.0;
/// Промежуток между значком итога и текстом.
pub(crate) const SIGN_GAP: f32 = 8.0;

/// Всплывающая поверхность записи.
pub struct KeyPopup {
    /// Строка списка, у которой поверхность, и плашка в ней; `None` - у "+" строки.
    pub line: usize,
    pub chip: Option<usize>,
    pub name: String,
    /// Плашки действия; на месте записываемой - плашка записи (`ChipLook::Record`).
    pub chips: Vec<KeyChipView>,
    /// Выбранная клавишами плашка, `chips.len()` - "+"; `None` - идёт запись.
    pub focus: Option<usize>,
    pub verdict: Option<Verdict>,
    /// Кнопки видны (идёт запись или назначение ждёт ответа).
    pub buttons: bool,
    /// Основная кнопка: надпись и отключена ли; `None` - только "Отмена".
    pub main: Option<(String, bool)>,
}

/// Строка итога записи.
pub struct Verdict {
    pub tone: VerdictTone,
    pub text: String,
    /// Мелкая строка под итогом; пустая - её нет.
    pub note: String,
}

/// Вид строки итога.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictTone {
    /// Подсказка без значка цветом `dim`.
    Hint,
    /// Свободно: `check` цветом `success`.
    Free,
    /// Столкновение или перекрытие: `warning`.
    Warn,
    /// Запрет: `error`, текст красный.
    Error,
}
