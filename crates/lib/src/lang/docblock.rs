//! Докблоки `/** ... */` PHP и JSDoc: находит их в тексте и переводит в разметку Markdown, чтобы
//! показать оформленными: сначала описание, затем таблица тегов с типами и описаниями. Описание
//! над объявлением берётся и из строчных комментариев документации (`///` Rust).

use crate::{
    lang::syntax::Language,
    text::{Phrase, UiText, shown, t},
};

/// Разметка Markdown описания объявления в строке `declaration`: докблока или строчных комментариев
/// документации языка `language` прямо над ней. Атрибуты и аннотации между описанием и объявлением
/// пропускаются, пустая строка - нет. `line` - строка текста по номеру.
pub fn above(
    declaration: usize,
    language: Language,
    line: impl Fn(usize) -> String,
) -> Option<String> {
    let is_attribute = |text: &str| text.starts_with("#[") || text.starts_with('@');
    let mut index = declaration;
    let last_line = loop {
        index = index.checked_sub(1)?;
        let text = line(index);
        if !is_attribute(text.trim()) {
            break text;
        }
    };
    if language.has_docblocks() && last_line.trim_end().ends_with("*/") {
        // `last_line` кончается одним комментарием, а раньше в ней кончается только другой.
        let is_closed_before = |text: &str| text.trim_end().trim_end_matches("*/").contains("*/");
        let mut lines = vec![last_line];
        while let Some(text) = lines.last() {
            let is_last = lines.len() == 1;
            let has_other_end = match is_last {
                true => is_closed_before(text),
                false => text.contains("*/"),
            };
            let text = text.trim_start();
            // Комментарий начат после кода: он не над объявлением, а при своей строке. Строка со
            // звёздочки - середина докблока, и `/*` в ней - слова.
            let starts_after_code = !text.starts_with(['/', '*']) && text.contains("/*");
            let is_other_comment = text.starts_with("/*") && !text.starts_with("/**");
            if has_other_end || starts_after_code || is_other_comment {
                return None;
            }
            if text.starts_with("/**") {
                break;
            }
            index = index.checked_sub(1)?;
            lines.push(line(index));
        }
        lines.reverse();
        let text = markdown(lines.iter().map(String::as_str));

        return (!text.is_empty()).then_some(text);
    }
    let marks = language.doc_line_comments();
    let doc_text = |text: &str| {
        let text = text.trim_start();
        let rest = marks.iter().find_map(|mark| text.strip_prefix(mark))?;
        // `////` - уже обычный комментарий.
        let rest = (!rest.starts_with('/')).then_some(rest)?;

        Some(rest.strip_prefix(' ').unwrap_or(rest).trim_end().to_owned())
    };
    let mut lines = vec![doc_text(&last_line)?];
    while let Some(previous) = index.checked_sub(1)
        && let Some(text) = doc_text(&line(previous))
    {
        index = previous;
        lines.push(text);
    }
    lines.reverse();
    let text = lines.join("\n").trim().to_owned();

    (!text.is_empty()).then_some(text)
}

/// Номера первой и последней строки каждого многострочного докблока среди строк `lines`. Докблоком
/// считается комментарий, перед `/**` которого в строке стоит только отступ.
pub fn find<S: AsRef<str>>(lines: impl Iterator<Item = S>) -> Vec<(usize, usize)> {
    let mut blocks = Vec::new();
    let mut first_line = None;
    for (index, text) in lines.enumerate() {
        let text = text.as_ref();
        match first_line {
            None => {
                let rest = text.trim_start();
                let is_docblock_start = rest.starts_with("/**") && !rest.starts_with("/**/");
                if is_docblock_start && !rest[3..].contains("*/") {
                    first_line = Some(index);
                }
            }
            Some(start) if text.contains("*/") => {
                blocks.push((start, index));
                first_line = None;
            }
            Some(_) => {}
        }
    }

    blocks
}

/// Строки докблока без `/**`, `*/` и звёздочек в начале строк.
fn strip_comment_marks<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut stripped_lines: Vec<&str> = (lines.map(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("/**").unwrap_or(line);
        let line = line.split("*/").next().unwrap_or("");
        let line = match line.trim_start().strip_prefix('*') {
            Some(rest) => rest,
            None => line,
        };

        line.strip_prefix(' ').unwrap_or(line).trim_end()
    }))
    .collect();
    while stripped_lines
        .first()
        .is_some_and(|line| line.trim().is_empty())
    {
        stripped_lines.remove(0);
    }
    while stripped_lines
        .last()
        .is_some_and(|line| line.trim().is_empty())
    {
        stripped_lines.pop();
    }

    stripped_lines
}

/// Тег докблока: имя без `@` и текст после него с продолжением на следующих строках.
#[derive(Debug, PartialEq)]
pub struct Tag {
    pub name: String,
    pub text: String,
}

/// Описание и теги докблока из его строк `lines` с `/**` и `*/`.
pub fn parse<'a>(lines: impl Iterator<Item = &'a str>) -> (String, Vec<Tag>) {
    let mut description = String::new();
    let mut tags: Vec<Tag> = Vec::new();
    for line in strip_comment_marks(lines) {
        if let Some(rest) = line.strip_prefix('@') {
            let name = rest.split_whitespace().next().unwrap_or("");
            tags.push(Tag {
                name: name.to_owned(),
                text: rest[name.len()..].trim().to_owned(),
            });
            continue;
        }
        let target_text = match tags.last_mut() {
            Some(tag) => &mut tag.text,
            None => &mut description,
        };
        if !target_text.is_empty() {
            target_text.push('\n');
        }
        target_text.push_str(line);
    }

    (description.trim().to_owned(), tags)
}

/// Тип в начале `text` и остаток: JSDoc `{тип}` или слово PHP со скобками внутри
/// (`array<string, int>`).
fn split_type(text: &str) -> (&str, &str) {
    if let Some(rest) = text.strip_prefix('{') {
        let mut depth = 1;
        for (index, sign) in rest.char_indices() {
            match sign {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return (rest[..index].trim(), rest[index + 1..].trim_start());
            }
        }

        return (rest.trim(), "");
    }
    let mut depth = 0i32;
    for (index, sign) in text.char_indices() {
        match sign {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' | ')' | ']' | '}' => depth -= 1,
            _ if sign.is_whitespace() && depth <= 0 => {
                return (&text[..index], text[index..].trim_start());
            }
            _ => {}
        }
    }

    (text, "")
}

/// Первое слово `text` и остаток.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());

    (&text[..end], text[end..].trim_start())
}

/// `text` кодом Markdown, с обратными кавычками внутри.
fn code(text: &str) -> String {
    match text.contains('`') {
        true => format!("`` {text} ``"),
        false => format!("`{text}`"),
    }
}

/// Ссылка на адрес или на имя кода `target` с ним же кодом в тексте.
fn target_link(target: &str) -> String {
    match target.starts_with("http://") || target.starts_with("https://") {
        true => format!("[{target}]({target})"),
        false => code_link(&code(target), target),
    }
}

/// Ссылка с текстом `label` на имя кода `target`; имя с угловыми скобками - просто текстом.
fn code_link(label: &str, target: &str) -> String {
    match target.contains(['<', '>']) {
        true => label.to_owned(),
        false => format!("[{label}](<{target}>)"),
    }
}

/// Находит имя кода `target` из ссылки докблока в его строках `lines`. Возвращает номер строки и
/// символ, с которого начинается последняя часть имени (`make` у `Builder::make()`): определение
/// спрашивают именно о ней.
pub fn reference_at<S: AsRef<str>>(
    lines: impl Iterator<Item = S>,
    target: &str,
) -> Option<(usize, usize)> {
    let name = target.trim_end_matches("()");
    let last_part = name
        .rfind(['\\', ':', '.', '#', '>'])
        .map_or(0, |offset| offset + 1);
    let is_name_char = |sign: char| sign.is_alphanumeric() || matches!(sign, '_' | '\\' | '$');
    for (index, line) in lines.enumerate() {
        let line = line.as_ref();
        let name_offset = (line.match_indices(name))
            .map(|(offset, _)| offset)
            .find(|&offset| !line[..offset].ends_with(is_name_char));
        if let Some(offset) = name_offset {
            return Some((index, line[..offset + last_part].chars().count()));
        }
    }

    None
}

/// Переводит в Markdown встроенные теги `{@link X}`, `{@see X}` и строчную разметку HTML.
fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(tag_start) = rest.find("{@")
        && let Some(tag_length) = rest[tag_start..].find('}')
    {
        out.push_str(&rest[..tag_start]);
        let tag_text = &rest[tag_start + 2..tag_start + tag_length];
        let (name, target) = split_word(tag_text);
        let (target, label) = split_word(target);
        out.push_str(&match (name, target, label) {
            (_, "", _) => format!("*{name}*"),
            (_, target, "") => target_link(target),
            (_, target, label) if target.starts_with("http") => format!("[{label}]({target})"),
            (_, target, label) => code_link(&code(label), target),
        });
        rest = &rest[tag_start + tag_length + 1..];
    }
    out.push_str(rest);
    let tags = [
        ("<code>", "`"),
        ("</code>", "`"),
        ("<b>", "**"),
        ("</b>", "**"),
        ("<strong>", "**"),
        ("</strong>", "**"),
        ("<i>", "*"),
        ("</i>", "*"),
        ("<em>", "*"),
        ("</em>", "*"),
        ("<tt>", "`"),
        ("</tt>", "`"),
    ];
    for (tag, mark) in tags {
        out = out.replace(tag, mark);
    }

    out
}

/// Тег HTML в начале `text` из имён `names` (с `/` у закрывающего): имя в нижнем регистре,
/// значение `href` и длина тега.
fn tag<'a>(text: &'a str, names: &[&str]) -> Option<(String, &'a str, usize)> {
    let end = text.find('>')?;
    let inner = text[1..end].trim().trim_end_matches('/').trim_end();
    let length = inner
        .find(|sign: char| !(sign.is_ascii_alphanumeric() || sign == '/'))
        .unwrap_or(inner.len());
    let name = inner[..length].to_ascii_lowercase();
    if !names.contains(&name.trim_start_matches('/')) {
        return None;
    }
    let href = (inner.split_once("href="))
        .map(|(_, value)| {
            let value = value.trim_start();
            let quote = value
                .chars()
                .next()
                .filter(|sign| matches!(sign, '"' | '\''));
            match quote {
                Some(quote) => value[1..].split(quote).next().unwrap_or(""),
                None => value.split_whitespace().next().unwrap_or(""),
            }
        })
        .unwrap_or("");

    Some((name, href, end + 1))
}

/// Заменяет сущности `&lt;` и подобные самими символами.
fn unescape(text: &str) -> String {
    (text.replace("&lt;", "<").replace("&gt;", ">"))
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

/// Переводит разметку HTML докблока `text` в Markdown: `<pre>` становится блоком кода без
/// изменений внутри, `<p>` - абзацем, `<br>` - переносом строки, `<ul>`, `<ol>`, `<li>` - пунктами
/// списка, `<a href>` - ссылкой. Остальное переводит `inline`.
fn html(text: &str) -> String {
    const NAMES: [&str; 7] = ["pre", "p", "br", "ul", "ol", "li", "a"];
    let (mut out, mut prose) = (String::new(), String::new());
    let mut lists: Vec<Option<usize>> = Vec::new();
    let mut link_target = String::new();
    let mut rest = text;
    while let Some(tag_start) = rest.find('<') {
        prose.push_str(&rest[..tag_start]);
        let Some((name, href, length)) = tag(&rest[tag_start..], &NAMES) else {
            prose.push('<');
            rest = &rest[tag_start + 1..];
            continue;
        };
        // Перед блочным тегом пробелы и переводы строк в конце текста не нужны.
        let prose_text = std::mem::take(&mut prose);
        let prose_text = match name.trim_start_matches('/') {
            "a" => prose_text.as_str(),
            _ => prose_text.trim_end(),
        };
        out.push_str(&inline(prose_text));
        rest = &rest[tag_start + length..];
        match name.as_str() {
            "pre" => {
                let lowercase_rest = rest.to_ascii_lowercase();
                let body_end = lowercase_rest.find("</pre>").unwrap_or(rest.len());
                let body = rest[..body_end].trim_matches('\n');
                let body = body
                    .trim_start_matches("<code>")
                    .trim_end_matches("</code>");
                let fence = match body.contains("```") {
                    true => "~~~~",
                    false => "```",
                };
                let body = unescape(body.trim_matches('\n')).trim_end().to_owned();
                out.push_str(&format!("\n\n{fence}\n{body}\n{fence}\n\n"));
                rest = rest.get(body_end + "</pre>".len()..).unwrap_or("");
            }
            "p" | "/p" => out.push_str("\n\n"),
            "br" => {
                out.push_str("  \n");
                rest = rest.strip_prefix('\n').unwrap_or(rest);
            }
            "ul" | "ol" => {
                if lists.is_empty() {
                    out.push_str("\n\n");
                }
                lists.push((name == "ol").then_some(1));
            }
            "/ul" | "/ol" => {
                lists.pop();
                if lists.is_empty() {
                    out.push_str("\n\n");
                }
            }
            "li" => {
                let mark = match lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    _ => "-".to_owned(),
                };
                let indent = "   ".repeat(lists.len().saturating_sub(1));
                out.push_str(&format!("\n{indent}{mark} "));
                rest = rest.trim_start();
            }
            "a" => {
                link_target = href.to_owned();
                out.push('[');
            }
            "/a" => out.push_str(&format!("]({link_target})")),
            _ => {}
        }
    }
    prose.push_str(rest);
    out.push_str(&inline(&prose));

    out
}

/// Текст тега в одну строку.
fn single_line(text: &str) -> String {
    html(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ячейка таблицы Markdown: `|` экранирована.
fn table_cell(text: &str) -> String {
    text.replace('|', "\\|")
}

/// `text` кодом и через тире описание `description`, если оно есть.
fn described(text: &str, description: &str) -> String {
    match (text.is_empty(), single_line(description)) {
        (true, description) => description,
        (false, description) if description.is_empty() => code(text),
        (false, description) => format!("{} \u{2013} {description}", code(text)),
    }
}

/// Разметка Markdown докблока из его строк `lines`. Сначала идут пометка об устаревании и
/// описание, за ними - таблица тегов, как в "Rendered view" IntelliJ IDEA: каждый тег занимает
/// строку, а название секции (параметры, результат, исключения, ссылки, прочее) стоит в первой
/// ячейке первой её строки.
pub fn markdown<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let (description, tags) = parse(lines);
    let mut parts: Vec<String> = Vec::new();
    for tag in tags.iter().filter(|tag| tag.name == "deprecated") {
        parts.push(
            Phrase::Deprecated(shown(single_line(&tag.text)))
                .to_string()
                .trim_end()
                .to_owned(),
        );
    }
    if !description.is_empty() {
        parts.push(html(&description).trim().to_owned());
    }
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut section = |title: &str, items: Vec<String>| {
        for (index, item) in items.into_iter().enumerate() {
            let title = if index == 0 { title } else { "" };
            rows.push((title.to_owned(), item));
        }
    };
    let tags_named = |names: &'static [&'static str]| {
        tags.iter()
            .filter(move |tag| names.contains(&tag.name.as_str()))
    };
    let params = (tags_named(&["param"]).map(|tag| {
        let (type_name, rest) = match tag.text.starts_with(['$', '.', '&']) {
            true => ("", tag.text.as_str()),
            false => split_type(&tag.text),
        };
        let (name, tag_description) = split_word(rest);
        let signature = format!("{type_name} {name}");

        described(signature.trim(), tag_description)
    }))
    .collect();
    section(t(UiText::DocParams), params);
    let typed_tags = |names: &'static [&'static str]| {
        tags_named(names)
            .map(|tag| {
                let (type_name, tag_description) = split_type(&tag.text);
                described(type_name, tag_description)
            })
            .collect::<Vec<_>>()
    };
    section(t(UiText::DocReturns), typed_tags(&["return", "returns"]));
    section(t(UiText::DocType), typed_tags(&["var"]));
    section(t(UiText::DocThrows), typed_tags(&["throws", "throw"]));
    let see_also = (tags_named(&["see", "link"]).map(|tag| {
        let (target, tag_description) = split_word(&tag.text);

        format!("{} {}", target_link(target), single_line(tag_description))
            .trim_end()
            .to_owned()
    }))
    .collect();
    section(t(UiText::DocSee), see_also);
    let section_tags = [
        "deprecated",
        "param",
        "return",
        "returns",
        "var",
        "throws",
        "throw",
        "see",
        "link",
    ];
    for tag in tags
        .iter()
        .filter(|tag| !section_tags.contains(&tag.name.as_str()))
    {
        section(&format!("@{}", tag.name), vec![single_line(&tag.text)]);
    }
    if !rows.is_empty() {
        let rows: Vec<String> = (rows.iter())
            .map(|(title, item)| format!("| {} | {} |", table_cell(title), table_cell(item)))
            .collect();
        parts.push(format!("| | |\n|-|-|\n{}", rows.join("\n")));
    }

    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "    /**
     * Строит запрос из данных, см. {@link Builder::make()}.
     *
     * Второй абзац с <code>$x</code>.
     *
     * @param array<string, int> $data  данные
     *     на двух строках
     * @param  int $limit
     * @return static|null
     * @throws \\InvalidArgumentException если пусто
     * @see https://php.net/manual
     * @deprecated используйте other()
     * @since 2.0
     */";

    #[test]
    fn tags_are_split_from_the_description_with_their_continuations() {
        let (description, tags) = parse(DOC.lines());
        assert_eq!(
            description,
            "Строит запрос из данных, см. {@link Builder::make()}.\n\nВторой абзац с <code>$x</code>."
        );
        let names: Vec<&str> = tags.iter().map(|tag| tag.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "param",
                "param",
                "return",
                "throws",
                "see",
                "deprecated",
                "since"
            ]
        );
        assert_eq!(
            tags[0].text,
            "array<string, int> $data  данные\n    на двух строках"
        );
        assert_eq!(split_type(&tags[0].text).0, "array<string, int>");
        assert_eq!(
            split_type("{Object<string, number>} opts описание"),
            ("Object<string, number>", "opts описание")
        );
    }

    #[test]
    fn markdown_puts_tags_into_a_table_of_sections() {
        let rendered = markdown(DOC.lines());
        let parts: Vec<&str> = rendered.split("\n\n").collect();
        assert_eq!(
            parts,
            [
                "**Устарело.** используйте other()",
                "Строит запрос из данных, см. [`Builder::make()`](<Builder::make()>).",
                "Второй абзац с `$x`.",
                "| | |\n|-|-|\n\
                 | Параметры: | `array<string, int> $data` \u{2013} данные на двух строках |\n\
                 |  | `int $limit` |\n\
                 | Возвращает: | `static\\|null` |\n\
                 | Исключения: | `\\InvalidArgumentException` \u{2013} если пусто |\n\
                 | См. также: | [https://php.net/manual](https://php.net/manual) |\n\
                 | @since | 2.0 |",
            ]
        );
        // JSDoc: тип в фигурных скобках, имя без `$`.
        let js = "/**\n * Сумма.\n * @param {number} a первое\n * @returns {number}\n */";
        assert_eq!(
            markdown(js.lines()),
            "Сумма.\n\n| | |\n|-|-|\n| Параметры: | `number a` \u{2013} первое |\n\
             | Возвращает: | `number` |"
        );
    }

    #[test]
    fn html_blocks_become_markdown() {
        let doc = "/**
     * Синтаксис:
     *
     * <pre>
     * [user-info@]host[:port]
     *     if (a &lt; b) {}
     * </pre>
     * <p>Абзац<br>
     * с переносом и <a href=\"https://x.y\">ссылкой</a>.</p>
     * <ul>
     *   <li>один <b>жирно</b></li>
     *   <li>два
     *     <ol><li>вложенный</li></ol>
     *   </li>
     * </ul>
     * <PRE><code>$a = 1;</code></PRE>
     */";
        let rendered = markdown(doc.lines());
        let blocks: Vec<&str> = (rendered.split("\n\n"))
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        assert_eq!(
            blocks,
            [
                "Синтаксис:",
                "```\n[user-info@]host[:port]\n    if (a < b) {}\n```",
                "Абзац  \nс переносом и [ссылкой](https://x.y).",
                "- один **жирно**\n- два\n   1. вложенный",
                "```\n$a = 1;\n```",
            ]
        );
        // Неизвестные теги и символ "меньше" остаются текстом.
        assert_eq!(html("a < b, <foo>"), "a < b, <foo>");
    }

    #[test]
    fn only_multiline_docblocks_after_an_indent_are_found() {
        let text = "<?php\n/** @var int */\n$a = 1; /**\n */\n  /**\n   * x\n   */\n/**/\nfn();\n";
        assert_eq!(find(text.lines()), [(4, 6)]);
    }

    fn doc_above(text: &str, declaration: usize, language: Language) -> Option<String> {
        let lines: Vec<&str> = text.lines().collect();

        above(declaration, language, |index| lines[index].to_owned())
    }

    #[test]
    fn php_docblock_above_the_declaration_is_taken_with_its_tags() {
        let text = "<?php\nclass Lead\n{\n    /**\n     * Название колонки.\n     *\n     * @var string Id ответственного\n     */\n    public const ID = 'id';\n}\n";
        let doc = doc_above(text, 8, Language::Php).unwrap();
        assert!(doc.starts_with("Название колонки."), "{doc}");
        assert!(doc.contains("`string` \u{2013} Id ответственного"), "{doc}");
        assert_eq!(doc, markdown(text.lines().skip(3).take(5)));
        // Докблок в одну строку.
        let one_line = doc_above("/** @var int */\nconst A = 1;", 1, Language::Php).unwrap();
        assert!(one_line.contains("`int`"), "{one_line}");
    }

    #[test]
    fn rust_doc_lines_above_the_declaration_are_taken_as_markdown() {
        let text = "// обычный\n/// Первая **строка**.\n///\n///     код\nfn f() {}\n";
        assert_eq!(
            doc_above(text, 4, Language::Rust).as_deref(),
            Some("Первая **строка**.\n\n    код")
        );
        // Описание модуля к первому объявлению в нём не относится.
        assert_eq!(doc_above("//! Модуль.\nuse a;\n", 1, Language::Rust), None);
        assert_eq!(doc_above("//// рамка\nfn f() {}", 1, Language::Rust), None);
    }

    #[test]
    fn blank_line_parts_the_comment_from_the_declaration() {
        assert_eq!(doc_above("/// a\n\nfn f() {}", 2, Language::Rust), None);
        let php = "<?php\n/**\n * a\n */\n\nconst A = 1;";
        assert_eq!(doc_above(php, 5, Language::Php), None);
        // Обычный блочный комментарий и язык без описаний - не описание.
        assert_eq!(doc_above("/* a */\nconst A = 1;", 1, Language::Php), None);
        assert_eq!(doc_above("/**\n * a\n */\nint a;", 3, Language::C), None);
        assert_eq!(doc_above("fn f() {}", 0, Language::Rust), None);
    }

    /// Комментарий в конце строки с кодом говорит о ней, а не об объявлении под ней.
    #[test]
    fn comment_after_code_is_not_a_description() {
        let php = "/** Описание A */\nconst A = 1; /* единица */\nconst B = 2;";
        assert_eq!(doc_above(php, 2, Language::Php), None);
        let multiline = "/** Описание A */\nconst A = 1; /* единица\n и только */\nconst B = 2;";
        assert_eq!(doc_above(multiline, 3, Language::Php), None);
        let same_line = "/** Описание A */ const A = 1; /* единица */\nconst B = 2;";
        assert_eq!(doc_above(same_line, 1, Language::Php), None);
        let mask = "/**\n * Файлы src/*.php.\n */\nconst A = 1;";
        assert_eq!(
            doc_above(mask, 3, Language::Php).as_deref(),
            Some("Файлы src/*.php.")
        );
    }

    #[test]
    fn unclosed_inline_tag_stays_as_it_is() {
        assert_eq!(inline("См. {@link Foo"), "См. {@link Foo");
        assert_eq!(inline("{@see A} и {@link Foo"), "[`A`](<A>) и {@link Foo");
    }

    #[test]
    fn attributes_between_the_comment_and_the_declaration_are_skipped() {
        let rust = "/// Точка.\n#[derive(Debug)]\n#[cfg(test)]\nstruct Point;";
        assert_eq!(
            doc_above(rust, 3, Language::Rust).as_deref(),
            Some("Точка.")
        );
        let php = "<?php\n/**\n * Действие.\n */\n#[Route('/a')]\nfunction a() {}";
        assert_eq!(
            doc_above(php, 5, Language::Php).as_deref(),
            Some("Действие.")
        );
        let ts = "/** Компонент. */\n@Component({})\nclass A {}";
        assert_eq!(
            doc_above(ts, 2, Language::Typescript).as_deref(),
            Some("Компонент.")
        );
    }

    #[test]
    fn code_references_are_found_back_in_the_source() {
        // Имя ищется целым словом, место - у последней части имени.
        let lines = ["/**", " * QueryBuilder::make() и Builder::make()", " */"];
        let at = |target| reference_at(lines.iter(), target);
        assert_eq!(at("Builder::make()"), Some((1, 35)));
        assert_eq!(at("QueryBuilder::make()"), Some((1, 17)));
        assert_eq!(at("\\App\\Builder"), None);
        assert_eq!(
            reference_at(["@see \\App\\Builder"].iter(), "\\App\\Builder"),
            Some((0, 10))
        );
    }
}
