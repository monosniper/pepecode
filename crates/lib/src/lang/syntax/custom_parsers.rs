//! Красит без грамматики tree-sitter переводы gettext и вставки шаблонов Twig.

use pepe_ui::syntax::HighlightKind;

/// Красит перевод gettext: комментарии `#`, ключевые слова `msgid`, `msgstr[1]`..., строки
/// в кавычках и их `\n`, `\"`. Возвращает класс каждого байта текста.
pub(super) fn po(text: &[u8]) -> Vec<Option<HighlightKind>> {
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

/// Красит вставки Twig поверх разметки: `{# комментарий #}`, `{% тег %}`, `{{ выражение }}`. Скобки
/// вставок красятся как теги, внутри - слова языка, строки, числа и фильтры после `|`.
pub(super) fn twig(text: &[u8], classes: &mut [Option<HighlightKind>]) {
    let mut search_start = 0;
    while let Some(insert_start) = find(text, search_start, b"{") {
        let (kind, closing_mark): (u8, &[u8]) = match text.get(insert_start + 1) {
            Some(b'#') => (b'#', b"#}"),
            Some(b'%') => (b'%', b"%}"),
            Some(b'{') => (b'{', b"}}"),
            _ => {
                search_start = insert_start + 1;
                continue;
            }
        };
        // Незакрытая вставка тянется до конца текста, закрывающих скобок у неё нет.
        let closing_start = find(text, insert_start + 2, closing_mark);
        let insert_end = closing_start.map_or(text.len(), |insert_end| insert_end + 2);
        if kind == b'#' {
            classes[insert_start..insert_end].fill(Some(HighlightKind::Comment));
            search_start = insert_end;
            continue;
        }
        classes[insert_start..insert_start + 2].fill(Some(HighlightKind::Tag));
        let code_end = closing_start.unwrap_or(insert_end);
        classes[code_end..insert_end].fill(Some(HighlightKind::Tag));
        let mut index = insert_start + 2;
        let mut is_tag_name = kind == b'%';
        while index < code_end {
            let sign = text[index];
            if sign == b'\'' || sign == b'"' {
                let code = &text[..code_end];
                let string_end =
                    find(code, index + 1, &[sign]).map_or(code_end, |string_end| string_end + 1);
                classes[index..string_end].fill(Some(HighlightKind::String));
                index = string_end;
                continue;
            }
            if sign.is_ascii_digit() {
                let number_end = (index..code_end)
                    .find(|&byte| !text[byte].is_ascii_digit() && text[byte] != b'.')
                    .unwrap_or(code_end);
                classes[index..number_end].fill(Some(HighlightKind::Constant));
                index = number_end;
                continue;
            }
            if sign.is_ascii_alphabetic() || sign == b'_' {
                let word_end = (index..code_end)
                    .find(|&byte| !(text[byte].is_ascii_alphanumeric() || text[byte] == b'_'))
                    .unwrap_or(code_end);
                let word = std::str::from_utf8(&text[index..word_end]).unwrap_or_default();
                let previous_byte = text[insert_start + 2..index]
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
                    classes[index..word_end].fill(class);
                }
                is_tag_name = false;
                index = word_end;
                continue;
            }
            index += 1;
        }
        search_start = insert_end;
    }
}

/// Первое вхождение `needle` в `text` начиная с `from`.
fn find(text: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    text.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| offset + from)
}
