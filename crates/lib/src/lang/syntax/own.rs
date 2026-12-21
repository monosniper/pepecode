//! Свой разбор без грамматики: переводы gettext и шаблоны Twig.

use pepe_ui::syntax::HighlightKind;

/// Красит перевод gettext: комментарии `#`, ключевые слова `msgid`, `msgstr[1]`..., строки
/// в кавычках и их `\n`, `\"`. Классы - на каждый байт текста.
pub(super) fn po(text: &[u8]) -> Vec<Option<HighlightKind>> {
    let mut classes = vec![None; text.len()];
    let escape = HighlightKind::of("constant.character.escape");
    let mut start = 0;
    for line in text.split(|&byte| byte == b'\n') {
        let end = start + line.len();
        let indent = line
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count();
        let at = start + indent;
        if line[indent..].starts_with(b"#") {
            classes[at..end].fill(Some(HighlightKind::Comment));
        } else if line[indent..].starts_with(b"msg") {
            let word = line[indent..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                .count();
            classes[at..at + word].fill(Some(HighlightKind::Keyword));
        }
        // Строки в кавычках, с экранированием.
        let mut index = 0;
        while index < line.len() {
            if line[index] != b'"' || classes[start + index] == Some(HighlightKind::Comment) {
                index += 1;
                continue;
            }
            let from = index;
            index += 1;
            while index < line.len() && line[index] != b'"' {
                if line[index] == b'\\' && index + 1 < line.len() {
                    classes[start + index..start + index + 2].fill(escape);
                    index += 2;
                    continue;
                }
                classes[start + index] = Some(HighlightKind::String);
                index += 1;
            }
            let close = index.min(line.len() - 1);
            classes[start + from] = Some(HighlightKind::String);
            classes[start + close] = Some(HighlightKind::String);
            index += 1;
        }
        // Номер формы во множественном числе: `msgstr[1]`.
        if let Some(open) = line.iter().position(|&byte| byte == b'[')
            && classes[start..start + open]
                .iter()
                .all(|class| *class == Some(HighlightKind::Keyword) || class.is_none())
        {
            let digits = line[open + 1..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            classes[start + open + 1..start + open + 1 + digits]
                .fill(HighlightKind::of("constant.numeric"));
        }
        start = end + 1;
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

/// Красит вставки Twig поверх разметки: `{# комментарий #}`, `{% тег %}`, `{{ выражение }}` -
/// скобки как теги, слова языка, строки, числа и фильтры после `|`.
pub(super) fn twig(text: &[u8], classes: &mut [Option<HighlightKind>]) {
    let mut at = 0;
    while let Some(open) = find(text, at, b"{") {
        let (kind, close): (u8, &[u8]) = match text.get(open + 1) {
            Some(b'#') => (b'#', b"#}"),
            Some(b'%') => (b'%', b"%}"),
            Some(b'{') => (b'{', b"}}"),
            _ => {
                at = open + 1;
                continue;
            }
        };
        // Незакрытая вставка тянется до конца текста, закрывающих скобок у неё нет.
        let closed = find(text, open + 2, close);
        let end = closed.map_or(text.len(), |end| end + 2);
        if kind == b'#' {
            classes[open..end].fill(Some(HighlightKind::Comment));
            at = end;
            continue;
        }
        classes[open..open + 2].fill(Some(HighlightKind::Tag));
        let inner_end = closed.unwrap_or(end);
        classes[inner_end..end].fill(Some(HighlightKind::Tag));
        let mut index = open + 2;
        let mut first = kind == b'%';
        while index < inner_end {
            let sign = text[index];
            if sign == b'\'' || sign == b'"' {
                let inner = &text[..inner_end];
                let close = find(inner, index + 1, &[sign]).map_or(inner_end, |close| close + 1);
                classes[index..close].fill(Some(HighlightKind::String));
                index = close;
                continue;
            }
            if sign.is_ascii_digit() {
                let stop = (index..inner_end)
                    .find(|&at| !text[at].is_ascii_digit() && text[at] != b'.')
                    .unwrap_or(inner_end);
                classes[index..stop].fill(Some(HighlightKind::Constant));
                index = stop;
                continue;
            }
            if sign.is_ascii_alphabetic() || sign == b'_' {
                let stop = (index..inner_end)
                    .find(|&at| !(text[at].is_ascii_alphanumeric() || text[at] == b'_'))
                    .unwrap_or(inner_end);
                let word = std::str::from_utf8(&text[index..stop]).unwrap_or_default();
                let before = text[open + 2..index]
                    .iter()
                    .rev()
                    .find(|sign| !sign.is_ascii_whitespace());
                let class = match () {
                    _ if before == Some(&b'|') => Some(HighlightKind::Function),
                    _ if first || TWIG_WORDS.contains(&word) => Some(HighlightKind::Keyword),
                    _ if text.get(stop) == Some(&b'(') => Some(HighlightKind::Function),
                    _ => None,
                };
                if class.is_some() {
                    classes[index..stop].fill(class);
                }
                first = false;
                index = stop;
                continue;
            }
            index += 1;
        }
        at = end;
    }
}

/// Первое вхождение `needle` в `text` начиная с `from`.
fn find(text: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    text.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| at + from)
}
