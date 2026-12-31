//! Виды подсветки и участки цвета в строках: то, что рисование получает от разбора текста.

use std::{
    ops::{Index, Range},
    sync::Arc,
};

/// Участок строки одного цвета: байты начала и конца от начала строки и вид подсветки.
pub type Span = (u32, u32, HighlightKind);

/// Цвета одной строки: участки идут по порядку и не пересекаются.
pub type LineSpans = Arc<[Span]>;

/// Сколько строк в одном куске цветов файла.
const CHUNK_SIZE: usize = 256;

/// Цвета строк файла. Строки лежат кусками, общими у копий: копия и замена нескольких строк не
/// проходят по всему файлу.
#[derive(Clone, Default)]
pub struct FileHighlight {
    chunks: Vec<Chunk>,
}

#[derive(Clone)]
struct Chunk {
    first_line: usize,
    lines: Arc<[LineSpans]>,
}

impl Chunk {
    fn end(&self) -> usize {
        self.first_line + self.lines.len()
    }
}

impl FileHighlight {
    pub fn len(&self) -> usize {
        self.chunks.last().map_or(0, Chunk::end)
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn get(&self, line: usize) -> Option<&LineSpans> {
        let next_chunk = (self.chunks).partition_point(|chunk| chunk.first_line <= line);
        let chunk = self.chunks.get(next_chunk.checked_sub(1)?)?;

        chunk.lines.get(line - chunk.first_line)
    }

    pub fn iter(&self) -> impl Iterator<Item = &LineSpans> {
        self.chunks.iter().flat_map(|chunk| chunk.lines.iter())
    }

    /// Заменяет строки `range` на `lines`.
    pub fn replace(&mut self, range: Range<usize>, lines: impl IntoIterator<Item = LineSpans>) {
        let first = (self.chunks).partition_point(|chunk| chunk.end() < range.start);
        let last = (self.chunks).partition_point(|chunk| chunk.first_line < range.end.max(1));
        let touched_chunks = &self.chunks[first..last.max(first)];
        let first_line = touched_chunks
            .first()
            .map_or(self.len(), |chunk| chunk.first_line);
        let old_end = touched_chunks.last().map_or(first_line, Chunk::end);
        let old_lines = || {
            touched_chunks
                .iter()
                .flat_map(|chunk| chunk.lines.iter().cloned())
        };
        let new_lines: Vec<LineSpans> = (old_lines().take(range.start - first_line))
            .chain(lines)
            .chain(old_lines().skip(range.end - first_line))
            .collect();
        let new_end = first_line + new_lines.len();
        let new_chunks: Vec<Chunk> = chunks_of(&new_lines, first_line).collect();
        let first_after = first + new_chunks.len();
        self.chunks.splice(first..last.max(first), new_chunks);
        for chunk in &mut self.chunks[first_after..] {
            chunk.first_line = chunk.first_line - old_end + new_end;
        }
    }
}

/// Делит строки на куски; первая из них - строка файла `first_line`.
fn chunks_of(lines: &[LineSpans], first_line: usize) -> impl Iterator<Item = Chunk> {
    (lines.chunks(CHUNK_SIZE).enumerate()).map(move |(index, lines)| Chunk {
        first_line: first_line + index * CHUNK_SIZE,
        lines: lines.into(),
    })
}

impl FromIterator<LineSpans> for FileHighlight {
    fn from_iter<I: IntoIterator<Item = LineSpans>>(lines: I) -> Self {
        let lines: Vec<LineSpans> = lines.into_iter().collect();

        FileHighlight {
            chunks: chunks_of(&lines, 0).collect(),
        }
    }
}

impl Index<usize> for FileHighlight {
    type Output = LineSpans;

    fn index(&self, line: usize) -> &LineSpans {
        self.get(line).expect("строка есть в файле")
    }
}

impl PartialEq for FileHighlight {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl std::fmt::Debug for FileHighlight {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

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

/// Номер вида, которым красится экранирование.
pub(crate) const ESCAPE: usize = 41;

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

    /// Имя типа или функции, которые где-то объявлены: не встроенные и не пространство имён.
    pub fn is_declared_name(self) -> bool {
        let (scope, base) = SCOPES[self.index()];
        let is_other = |name: &str| scope == name || scope.starts_with("markup.");

        matches!(base, TYPE | FUNCTION)
            && ![
                "namespace",
                "type.builtin",
                "function.builtin",
                "diff.delta",
            ]
            .into_iter()
            .any(is_other)
    }

    pub fn is_string(self) -> bool {
        SCOPES[self.index()].1 == STRING
    }

    pub fn is_comment(self) -> bool {
        SCOPES[self.index()].1 == COMMENT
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

    /// Строка с одним участком, конец которого - `mark`.
    fn line(mark: usize) -> LineSpans {
        Arc::from([(0, mark as u32, HighlightKind::Keyword)])
    }

    #[test]
    fn escape_is_the_kind_of_escapes_in_code() {
        assert_eq!(SCOPES[ESCAPE].0, "constant.character.escape");
    }

    #[test]
    fn replaced_lines_match_a_plain_list() {
        let mut plain: Vec<LineSpans> = (0..3 * CHUNK_SIZE).map(line).collect();
        let mut colors: FileHighlight = plain.iter().cloned().collect();
        let count = plain.len();
        for (step, (range, new_count)) in [
            (0..0, 2),
            (5..6, 1),
            (CHUNK_SIZE..CHUNK_SIZE, 1),
            (CHUNK_SIZE - 1..2 * CHUNK_SIZE + 3, 0),
            (10..12, 3 * CHUNK_SIZE),
            (count..count, 7),
            (0..1, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let new_lines = || (0..new_count).map(|index| line(1000 * (step + 1) + index));
            plain.splice(range.clone(), new_lines());
            colors.replace(range, new_lines());
            assert_eq!(colors.len(), plain.len(), "{step}");
            assert!(colors.iter().eq(plain.iter()), "{step}");
            for (index, spans) in plain.iter().enumerate() {
                assert_eq!(colors.get(index), Some(spans), "{step}, {index}");
            }
            assert_eq!(colors.get(plain.len()), None);
        }
        let len = plain.len();
        colors.replace(len..len, [line(1)]);
        colors.replace(0..len + 1, []);
        assert!(colors.is_empty());
        colors.replace(0..0, [line(1), line(2)]);
        assert_eq!(colors.len(), 2);
    }

    #[test]
    fn named_classes_point_at_their_scopes() {
        assert_eq!(
            HighlightKind::of("constant.numeric"),
            Some(HighlightKind::NUMBER)
        );
    }
}
