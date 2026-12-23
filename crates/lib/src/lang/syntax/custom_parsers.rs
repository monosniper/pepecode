//! Красит без грамматики tree-sitter переводы gettext и вставки шаблонов Twig.

use std::ops::Range;

use pepe_ui::syntax::HighlightKind;

use super::syntax_tree::Canvas;

/// Красит перевод gettext: комментарии `#`, ключевые слова `msgid`, `msgstr[1]`..., строки
/// в кавычках и их `\n`, `\"`. Возвращает класс каждого байта текста.
pub(super) fn gettext(text: &[u8]) -> Vec<Option<HighlightKind>> {
    let mut classes = vec![None; text.len()];
    let escape = HighlightKind::of("constant.character.escape");
    let mut line_start = 0;
    for line in text.split(|&byte| byte == b'\n') {
        let line_end = line_start + line.len();
        let indent = line
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count();
        let content_start = line_start + indent;
        if line[indent..].starts_with(b"#") {
            classes[content_start..line_end].fill(Some(HighlightKind::Comment));
        } else if line[indent..].starts_with(b"msg") {
            let keyword_length = line[indent..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                .count();
            classes[content_start..content_start + keyword_length]
                .fill(Some(HighlightKind::Keyword));
        }
        let mut index = 0;
        while index < line.len() {
            if line[index] != b'"' || classes[line_start + index] == Some(HighlightKind::Comment) {
                index += 1;
                continue;
            }
            let quote_start = index;
            index += 1;
            while index < line.len() && line[index] != b'"' {
                if line[index] == b'\\' && index + 1 < line.len() {
                    classes[line_start + index..line_start + index + 2].fill(escape);
                    index += 2;
                    continue;
                }
                classes[line_start + index] = Some(HighlightKind::String);
                index += 1;
            }
            let quote_end = index.min(line.len() - 1);
            classes[line_start + quote_start] = Some(HighlightKind::String);
            classes[line_start + quote_end] = Some(HighlightKind::String);
            index += 1;
        }
        // Номер формы во множественном числе: `msgstr[1]`.
        if let Some(bracket) = line.iter().position(|&byte| byte == b'[')
            && classes[line_start..line_start + bracket]
                .iter()
                .all(|class| *class == Some(HighlightKind::Keyword) || class.is_none())
        {
            let digit_count = line[bracket + 1..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            classes[line_start + bracket + 1..line_start + bracket + 1 + digit_count]
                .fill(HighlightKind::of("constant.numeric"));
        }
        line_start = line_end + 1;
    }

    classes
}

/// Слова языка шаблонов Twig: теги, операторы и значения.
const TWIG_WORDS: [&str; 42] = [
    "if",
    "elseif",
    "else",
    "endif",
    "for",
    "endfor",
    "in",
    "set",
    "endset",
    "block",
    "endblock",
    "extends",
    "include",
    "embed",
    "endembed",
    "use",
    "import",
    "from",
    "as",
    "macro",
    "endmacro",
    "with",
    "only",
    "ignore",
    "missing",
    "apply",
    "endapply",
    "verbatim",
    "endverbatim",
    "and",
    "or",
    "not",
    "is",
    "defined",
    "empty",
    "same",
    "true",
    "false",
    "null",
    "trans",
    "endtrans",
    "autoescape",
];

/// Вставка Twig: `{# комментарий #}`, `{% тег %}` или `{{ выражение }}`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TwigInsert {
    pub range: Range<usize>,
    /// Второй знак открывающей скобки.
    pub kind: u8,
    /// Незакрытая вставка тянется до конца текста, закрывающих скобок у неё нет.
    pub is_closed: bool,
}

/// Вставки Twig по порядку.
pub(super) fn twig_inserts(text: &[u8]) -> Vec<TwigInsert> {
    let mut inserts = Vec::new();
    let mut search_start = 0;
    while let Some(offset) = text[search_start..].iter().position(|&byte| byte == b'{') {
        let start = search_start + offset;
        let (kind, closing_mark) = match text.get(start + 1) {
            Some(b'#') => (b'#', b"#}"),
            Some(b'%') => (b'%', b"%}"),
            Some(b'{') => (b'{', b"}}"),
            _ => {
                search_start = start + 1;
                continue;
            }
        };
        let closing_start = find(text, start + 2, closing_mark);
        let end = closing_start.map_or(text.len(), |closing_start| closing_start + 2);
        inserts.push(TwigInsert {
            range: start..end,
            kind,
            is_closed: closing_start.is_some(),
        });
        search_start = end;
    }

    inserts
}

/// Красит вставку Twig поверх разметки. Скобки красятся как теги, внутри - слова языка, строки,
/// числа и фильтры после `|`.
pub(super) fn paint_twig_insert(text: &[u8], insert: &TwigInsert, canvas: &mut Canvas) {
    let TwigInsert {
        range: Range { start, end },
        kind,
        is_closed,
    } = *insert;
    if kind == b'#' {
        return canvas.fill(start..end, Some(HighlightKind::Comment));
    }
    canvas.fill(start..start + 2, Some(HighlightKind::Tag));
    let code_end = if is_closed { end - 2 } else { end };
    canvas.fill(code_end..end, Some(HighlightKind::Tag));
    let mut index = start + 2;
    let mut is_tag_name = kind == b'%';
    while index < code_end {
        let sign = text[index];
        if sign == b'\'' || sign == b'"' {
            let code = &text[..code_end];
            let string_end =
                find(code, index + 1, &[sign]).map_or(code_end, |string_end| string_end + 1);
            canvas.fill(index..string_end, Some(HighlightKind::String));
            index = string_end;
            continue;
        }
        if sign.is_ascii_digit() {
            let number_end = (index..code_end)
                .find(|&byte| !text[byte].is_ascii_digit() && text[byte] != b'.')
                .unwrap_or(code_end);
            canvas.fill(index..number_end, Some(HighlightKind::Constant));
            index = number_end;
            continue;
        }
        if sign.is_ascii_alphabetic() || sign == b'_' {
            let word_end = (index..code_end)
                .find(|&byte| !(text[byte].is_ascii_alphanumeric() || text[byte] == b'_'))
                .unwrap_or(code_end);
            let word = std::str::from_utf8(&text[index..word_end]).unwrap_or_default();
            let previous_byte = text[start + 2..index]
                .iter()
                .rev()
                .find(|sign| !sign.is_ascii_whitespace());
            let class = match () {
                _ if previous_byte == Some(&b'|') => Some(HighlightKind::Function),
                _ if is_tag_name || TWIG_WORDS.contains(&word) => Some(HighlightKind::Keyword),
                _ if text.get(word_end) == Some(&b'(') => Some(HighlightKind::Function),
                _ => None,
            };
            if class.is_some() {
                canvas.fill(index..word_end, class);
            }
            is_tag_name = false;
            index = word_end;
            continue;
        }
        index += 1;
    }
}

/// Первое вхождение `needle` в `text` начиная с `from`.
fn find(text: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    text.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| offset + from)
}
