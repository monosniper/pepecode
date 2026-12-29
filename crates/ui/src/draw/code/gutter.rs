//! Колонка номеров строк и её значки: реализации и наследование, полоса изменений git, свёртка.

use pepe_core::Editor;

use pepe_core::diff::LineChange;

use crate::draw::TextDecorations;

/// Колонки слева от текста при масштабе 1, слева направо: номера строк (не уже `NUMBERS`, номер
/// прижат к правому краю с отступом), значок реализаций, полоса git, значок свёртки, отступ текста.
/// У сравнения прямо в тексте вместо полосы git стоит колонка знаков `SIGN`.
const NUMBERS: f32 = 44.0;
pub const NUMBER_PAD: f32 = 2.0;
pub const MARK: f32 = 18.0;
pub const GIT: f32 = 8.0;
const SIGN: f32 = 14.0;
pub const FOLD: f32 = 14.0;
pub const TEXT_PAD: f32 = 6.0;
/// Наименьшее поле по бокам знака.
const SIGN_PAD: f32 = 1.0;
/// Непрозрачность отметки изменения, на которую не наведён указатель.
pub const CHANGE_MARK_ALPHA: u32 = 191;

/// Значок у метода. Стрелка вверх ведёт к методу родителя (интерфейса или класса), вниз - к
/// наследникам, которые его переопределяют. Синий значок - наследование классов, зелёный - только
/// интерфейсы. Что он значит, говорит подсказка.
#[derive(Clone, Debug, PartialEq)]
pub struct MethodIcon {
    pub line: usize,
    pub to_parent: bool,
    pub is_inherited: bool,
    pub tooltip: std::sync::Arc<str>,
}

impl TextDecorations {
    /// Значок у метода на строке `line`.
    pub fn method_icon(&self, line: usize) -> Option<&MethodIcon> {
        let index = (self.method_icons).binary_search_by_key(&line, |icon| icon.line);

        index.ok().map(|index| &self.method_icons[index])
    }

    /// Изменение, отмеченное у строки `line`, и его номер; `is_end` - ряд последний в строке: под
    /// ним стоит отметка удалённого.
    pub fn line_change(&self, line: usize, is_end: bool) -> Option<(usize, &LineChange)> {
        let is_before = |change: &LineChange| change.new.end.max(change.line() + 1) <= line;
        let index = (self.line_changes).partition_point(is_before);
        let is_marked = |change: &&LineChange| match change.new.is_empty() {
            true => is_end && change.line() == line,
            false => change.new.contains(&line),
        };
        let nearest = self.line_changes[index..].iter().take(2).enumerate();

        (nearest.filter(|(_, change)| is_marked(change)))
            .map(|(offset, change)| (index + offset, change))
            .next()
    }
}

/// Ширина колонки номеров для файла, в номерах строк которого `digits` цифр шириной `cell`.
pub(super) fn numbers_width(digits: usize, scale: f32, cell: f32) -> f32 {
    (NUMBERS * scale).max(digits as f32 * cell + NUMBER_PAD * scale)
}

/// Общая ширина колонок слева от текста: с неё начинается текст. У сравнения прямо в тексте есть и
/// колонка прежних номеров.
pub fn gutter_width(editor: &Editor, scale: f32, cell: f32) -> f32 {
    let old_numbers = editor.old_line_count().map_or(0.0, |count| {
        numbers_width(count.max(1).ilog10() as usize + 1, scale, cell)
    });

    old_numbers + numbers_width(digits(editor), scale, cell) + icons_width(editor, scale, cell)
}

/// Ширина колонок между номерами строк и текстом вместе с отступом текста.
pub fn icons_width(editor: &Editor, scale: f32, cell: f32) -> f32 {
    let change_width = match editor.old_line_count() {
        Some(_) => sign_width(SIGN, scale, cell),
        None => GIT * scale,
    };

    change_width + (MARK + FOLD + TEXT_PAD) * scale
}

/// Ширина колонки знаков `+` и `−`, которая при масштабе 1 занимает `width`. Знак набран шрифтом
/// кода, чей размер настраивается отдельно: колонка не уже ячейки с полями.
pub fn sign_width(width: f32, scale: f32, cell: f32) -> f32 {
    (width * scale).max(cell + 2.0 * SIGN_PAD * scale)
}

/// Число цифр в номерах строк редактора.
fn digits(editor: &Editor) -> usize {
    editor.buffer().line_count().ilog10() as usize + 1
}
