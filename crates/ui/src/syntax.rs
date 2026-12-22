//! Виды подсветки и участки цвета в строках: то, что рисование получает от разбора текста.

use std::sync::Arc;

/// Участок строки одного цвета: байты начала и конца от начала строки и вид подсветки.
pub type Span = (u32, u32, HighlightKind);

/// Цвета строк файла: у каждой строки свой список участков. Участки идут по порядку и не
/// пересекаются.
pub type FileHighlight = Vec<Arc<[Span]>>;

/// Вид подсветки: его номер в `SCOPES`. Цвет каждому виду даёт стиль подсветки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightKind(pub u8);

/// Базовые классы. Встроенные темы задают цвет каждому классу, а не каждому виду.
const KEYWORD: u8 = 0;
const STRING: u8 = 1;
const COMMENT: u8 = 2;
const FUNCTION: u8 = 3;
const TYPE: u8 = 4;
const CONSTANT: u8 = 5;
const PROPERTY: u8 = 6;
const TAG: u8 = 7;
/// У вида нет базового класса: он красится цветом текста.
pub(crate) const TEXT: u8 = u8::MAX;

/// Виды подсветки (имена захватов Helix) и базовый класс каждого. Первые восемь видов сами служат
/// базовыми классами и идут в том же порядке.
pub const SCOPES: [(&str, u8); 75] = [
    ("keyword", KEYWORD),
    ("string", STRING),
    ("comment", COMMENT),
    ("function", FUNCTION),
    ("type", TYPE),
    ("constant", CONSTANT),
    ("variable.other.member", PROPERTY),
    ("tag", TAG),
    ("keyword.control", KEYWORD),
    ("keyword.control.conditional", KEYWORD),
    ("keyword.control.repeat", KEYWORD),
    ("keyword.control.import", KEYWORD),
    ("keyword.control.return", KEYWORD),
    ("keyword.control.exception", KEYWORD),
    ("keyword.operator", KEYWORD),
    ("keyword.directive", KEYWORD),
    ("keyword.function", KEYWORD),
    ("keyword.storage", KEYWORD),
    ("keyword.storage.type", KEYWORD),
    ("keyword.storage.modifier", KEYWORD),
    ("string.regexp", STRING),
    ("string.special", STRING),
    ("string.special.path", STRING),
    ("string.special.symbol", STRING),
    ("string.special.url", STRING),
    ("comment.line", COMMENT),
    ("comment.block", COMMENT),
    ("comment.block.documentation", COMMENT),
    ("comment.line.documentation", COMMENT),
    ("function.method", FUNCTION),
    ("function.builtin", FUNCTION),
    ("function.macro", FUNCTION),
    ("function.special", FUNCTION),
    ("constructor", FUNCTION),
    ("type.builtin", TYPE),
    ("type.parameter", TYPE),
    ("type.enum", TYPE),
    ("type.enum.variant", TYPE),
    ("constant.builtin", CONSTANT),
    ("constant.builtin.boolean", CONSTANT),
    ("constant.character", CONSTANT),
    ("constant.character.escape", STRING),
    ("constant.numeric", CONSTANT),
    ("constant.numeric.integer", CONSTANT),
    ("constant.numeric.float", CONSTANT),
    ("constant.macro", CONSTANT),
    ("variable", TEXT),
    ("variable.builtin", KEYWORD),
    ("variable.parameter", TEXT),
    ("variable.other", TEXT),
    ("namespace", TYPE),
    ("attribute", PROPERTY),
    ("label", CONSTANT),
    ("operator", TEXT),
    ("punctuation", TEXT),
    ("punctuation.bracket", TEXT),
    ("punctuation.delimiter", TEXT),
    ("punctuation.special", TEXT),
    ("special", TEXT),
    ("markup.heading", FUNCTION),
    ("markup.bold", TYPE),
    ("markup.italic", TYPE),
    ("markup.strikethrough", TEXT),
    ("markup.link", PROPERTY),
    ("markup.link.url", PROPERTY),
    ("markup.link.text", PROPERTY),
    ("markup.link.label", PROPERTY),
    ("markup.raw", STRING),
    ("markup.quote", TEXT),
    ("markup.list", TEXT),
    ("diff.plus", STRING),
    ("diff.minus", TAG),
    ("diff.delta", TYPE),
    ("markup.heading.marker", FUNCTION),
    ("markup.raw.block", STRING),
];

/// Имена захватов из правил грамматик, которых нет в Helix, и соответствующие им виды из `SCOPES`.
const ALIASES: [(&str, &str); 7] = [
    ("property", "variable.other.member"),
    ("number", "constant.numeric"),
    ("module", "namespace"),
    ("escape", "constant.character.escape"),
    ("variable.member", "variable.other.member"),
    ("boolean", "constant.builtin.boolean"),
    ("function.call", "function"),
];

#[allow(non_upper_case_globals)]
impl HighlightKind {
    /// Базовый класс: ключевое слово.
    pub const Keyword: Self = Self(KEYWORD);
    /// Базовый класс: строка.
    pub const String: Self = Self(STRING);
    /// Базовый класс: комментарий.
    pub const Comment: Self = Self(COMMENT);
    /// Базовый класс: функция.
    pub const Function: Self = Self(FUNCTION);
    /// Базовый класс: тип.
    pub const Type: Self = Self(TYPE);
    /// Базовый класс: константа.
    pub const Constant: Self = Self(CONSTANT);
    /// Базовый класс: свойство.
    pub const Property: Self = Self(PROPERTY);
    /// Базовый класс: тег разметки.
    pub const Tag: Self = Self(TAG);
    /// Число: вид `constant.numeric`. Что это именно его номер в `SCOPES`, проверяет тест.
    pub(crate) const NUMBER: Self = Self(42);

    /// Вид по имени захвата: сам захват или ближайший вид выше по точкам (для `keyword.control.php`
    /// это `keyword.control`). `None` - красить как текст.
    pub fn of(capture: &str) -> Option<Self> {
        let capture = (ALIASES.iter())
            .find(|(alias, _)| capture == *alias || capture.starts_with(&format!("{alias}.")))
            .map_or(capture, |(_, scope)| scope);
        let mut name = capture;
        loop {
            if let Some(index) = SCOPES.iter().position(|(scope, _)| *scope == name) {
                return Some(Self(index as u8));
            }
            name = &name[..name.rfind('.')?];
        }
    }

    /// Номер вида: его место в `SCOPES` и в цветах темы.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Место в тексте: строка и символ в ней.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharPosition {
    pub line: usize,
    pub column: usize,
}

/// Имена интерфейсов (трейтов) и их методов: у строк с ними редактор показывает значок перехода к
/// реализациям.
pub type InterfaceNames = Vec<CharPosition>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_classes_point_at_their_scopes() {
        assert_eq!(
            HighlightKind::of("constant.numeric"),
            Some(HighlightKind::NUMBER)
        );
    }
}
