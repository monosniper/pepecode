//! Колонка номеров строк и её значки: реализации и наследование, git-полоса, свёртка.

use pepe_core::Editor;

use crate::draw::TextDecorations;

/// Колонки слева от текста при масштабе 1: номера (не уже `NUMBERS`, номер прижат к правому
/// краю с отступом), значок реализаций, git-полоса, значок свёртки, отступ текста.
const NUMBERS: f32 = 44.0;
pub const NUMBER_PAD: f32 = 2.0;
pub const MARK: f32 = 18.0;
pub const GIT: f32 = 8.0;
pub const FOLD: f32 = 14.0;
pub const TEXT_PAD: f32 = 6.0;

/// Значок у метода: вверх - к методу родителя (интерфейса или класса), вниз - к наследникам,
/// которые его переопределяют; синий - есть наследование классов, зелёный - только
/// интерфейсы. Подсказка - что значок значит.
#[derive(Clone, Debug, PartialEq)]
pub struct MethodIcon {
    pub line: usize,
    pub to_parent: bool,
    pub inherited: bool,
    pub tooltip: std::sync::Arc<str>,
}

impl TextDecorations {
    /// Значок у метода на строке `line`.
    pub fn method_icon(&self, line: usize) -> Option<&MethodIcon> {
        let at = (self.method_icons).binary_search_by_key(&line, |sign| sign.line);

        at.ok().map(|at| &self.method_icons[at])
    }
}

/// Ширина колонки номеров строк файла с номерами из `digits` цифр шириной `cell`.
fn numbers(digits: usize, scale: f32, cell: f32) -> f32 {
    (NUMBERS * scale).max(digits as f32 * cell + NUMBER_PAD * scale)
}

/// Левый край текста: ширина колонок номеров и значков.
pub fn gutter_width(digits: usize, scale: f32, cell: f32) -> f32 {
    numbers(digits, scale, cell) + (MARK + GIT + FOLD + TEXT_PAD) * scale
}

/// Число цифр в номерах строк редактора.
pub fn digits(editor: &Editor) -> usize {
    editor.buffer().line_count().ilog10() as usize + 1
}
