//! Докблоки `/** ... */` PHP и JSDoc: где они в тексте и их разметка Markdown для показа
//! оформленными: описание, затем теги списками с типами и описаниями.

use crate::text::{Phrase, Text, t};

/// Многострочные докблоки строк текста `lines`: первая и последняя строка. Перед `/**` в
/// строке только отступ.
pub fn find<S: AsRef<str>>(lines: impl Iterator<Item = S>) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut head = None;
    for (line, text) in lines.enumerate() {
        let text = text.as_ref();
        match head {
            None => {
                let rest = text.trim_start();
                let opens = rest.starts_with("/**") && !rest.starts_with("/**/");
                if opens && !rest[3..].contains("*/") {
                    head = Some(line);
                }
            }
            Some(first) if text.contains("*/") => {
                found.push((first, line));
                head = None;
            }
            Some(_) => {}
        }
    }

    found
}

/// Строки докблока без `/**`, `*/` и звёздочек в начале строк.
fn strip_comment_marks<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut bare: Vec<&str> = (lines.map(|line| {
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
    while bare.first().is_some_and(|line| line.trim().is_empty()) {
        bare.remove(0);
    }
    while bare.last().is_some_and(|line| line.trim().is_empty()) {
        bare.pop();
    }

    bare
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
        let into = match tags.last_mut() {
            Some(tag) => &mut tag.text,
            None => &mut description,
        };
        if !into.is_empty() {
            into.push('\n');
        }
        into.push_str(line);
    }

    (description.trim().to_owned(), tags)
}

/// Тип в начале `text` и остаток: JSDoc `{тип}` или слово PHP со скобками внутри
/// (`array<string, int>`).
fn split_type(text: &str) -> (&str, &str) {
    if let Some(rest) = text.strip_prefix('{') {
        let mut depth = 1;
        for (at, sign) in rest.char_indices() {
            match sign {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return (rest[..at].trim(), rest[at + 1..].trim_start());
            }
        }

        return (rest.trim(), "");
    }
    let mut depth = 0i32;
    for (at, sign) in text.char_indices() {
        match sign {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' | ')' | ']' | '}' => depth -= 1,
            _ if sign.is_whitespace() && depth <= 0 => {
                return (&text[..at], text[at..].trim_start());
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
fn reference(target: &str) -> String {
    match target.starts_with("http://") || target.starts_with("https://") {
        true => format!("[{target}]({target})"),
        false => named(&code(target), target),
    }
}

/// Ссылка с текстом `label` на имя кода `target`; имя с угловыми скобками - просто текстом.
fn named(label: &str, target: &str) -> String {
    match target.contains(['<', '>']) {
        true => label.to_owned(),
        false => format!("[{label}](<{target}>)"),
    }
}

/// Место имени кода `target` из ссылки докблока в его строках `lines`: номер строки и символ,
/// с которого начинается последняя часть имени (`make` у `Builder::make()`), - о ней
/// спрашивают определение.
pub fn reference_at<S: AsRef<str>>(
    lines: impl Iterator<Item = S>,
    target: &str,
) -> Option<(usize, usize)> {
    let name = target.trim_end_matches("()");
    let last = name
        .rfind(['\\', ':', '.', '#', '>'])
        .map_or(0, |at| at + 1);
    let word = |sign: char| sign.is_alphanumeric() || matches!(sign, '_' | '\\' | '$');
    for (index, line) in lines.enumerate() {
        let line = line.as_ref();
        let found = (line.match_indices(name))
            .map(|(at, _)| at)
            .find(|&at| !line[..at].ends_with(word));
        if let Some(at) = found {
            return Some((index, line[..at + last].chars().count()));
        }
    }

    None
}

/// Встроенные теги `{@link X}`, `{@see X}` и строчная разметка HTML - в Markdown.
fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("{@") {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('}') else {
            break;
        };
        let inner = &rest[at + 2..at + end];
        let (name, target) = split_word(inner);
        let (target, label) = split_word(target);
        out.push_str(&match (name, target, label) {
            (_, "", _) => format!("*{name}*"),
            (_, target, "") => reference(target),
            (_, target, label) if target.starts_with("http") => format!("[{label}]({target})"),
            (_, target, label) => named(&code(label), target),
        });
        rest = &rest[at + end + 1..];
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

/// Знаки `&lt;` и подобные текста кода - сами знаки.
fn unescape(text: &str) -> String {
    (text.replace("&lt;", "<").replace("&gt;", ">"))
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

/// Разметка HTML докблока `text` в Markdown: `<pre>` - блоком кода как есть, `<p>` - абзацем,
/// `<br>` - переносом строки, `<ul>`, `<ol>`, `<li>` - пунктами списка, `<a href>` - ссылкой;
/// остальное - `inline`.
fn html(text: &str) -> String {
    const NAMES: [&str; 7] = ["pre", "p", "br", "ul", "ol", "li", "a"];
    let (mut out, mut prose) = (String::new(), String::new());
    let mut lists: Vec<Option<usize>> = Vec::new();
    let mut link = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        prose.push_str(&rest[..at]);
        let Some((name, href, length)) = tag(&rest[at..], &NAMES) else {
            prose.push('<');
            rest = &rest[at + 1..];
            continue;
        };
        // Перед блочным тегом пробелы и переводы строк в конце текста не нужны.
        let text = std::mem::take(&mut prose);
        let text = match name.trim_start_matches('/') {
            "a" => text.as_str(),
            _ => text.trim_end(),
        };
        out.push_str(&inline(text));
        rest = &rest[at + length..];
        match name.as_str() {
            "pre" => {
                let lower = rest.to_ascii_lowercase();
                let close = lower.find("</pre>").unwrap_or(rest.len());
                let body = rest[..close].trim_matches('\n');
                let body = body
                    .trim_start_matches("<code>")
                    .trim_end_matches("</code>");
                let fence = match body.contains("```") {
                    true => "~~~~",
                    false => "```",
                };
                let body = unescape(body.trim_matches('\n')).trim_end().to_owned();
                out.push_str(&format!("\n\n{fence}\n{body}\n{fence}\n\n"));
                rest = rest.get(close + "</pre>".len()..).unwrap_or("");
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
                link = href.to_owned();
                out.push('[');
            }
            "/a" => out.push_str(&format!("]({link})")),
            _ => {}
        }
    }
    prose.push_str(rest);
    out.push_str(&inline(&prose));

    out
}

/// Текст тега в одну строку.
fn flat(text: &str) -> String {
    html(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ячейка таблицы Markdown: `|` экранирована.
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

/// `text` кодом и через тире описание `about`, если оно есть.
fn described(text: &str, about: &str) -> String {
    match (text.is_empty(), flat(about)) {
        (true, about) => about,
        (false, about) if about.is_empty() => code(text),
        (false, about) => format!("{} \u{2013} {about}", code(text)),
    }
}

/// Разметка Markdown докблока из его строк `lines`: пометка об устаревании, описание, затем
/// теги таблицей секций (как "Rendered view" IntelliJ IDEA): название секции в первой ячейке,
/// каждый тег - строкой; параметры, результат, исключения, ссылки и прочие теги.
pub fn markdown<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let (description, tags) = parse(lines);
    let mut parts: Vec<String> = Vec::new();
    for tag in tags.iter().filter(|tag| tag.name == "deprecated") {
        parts.push(
            Phrase::Deprecated(&flat(&tag.text))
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
        for (place, item) in items.into_iter().enumerate() {
            let title = if place == 0 { title } else { "" };
            rows.push((title.to_owned(), item));
        }
    };
    let of = |names: &'static [&'static str]| {
        tags.iter()
            .filter(move |tag| names.contains(&tag.name.as_str()))
    };
    let params = (of(&["param"]).map(|tag| {
        let (kind, rest) = match tag.text.starts_with(['$', '.', '&']) {
            true => ("", tag.text.as_str()),
            false => split_type(&tag.text),
        };
        let (name, about) = split_word(rest);
        let signature = format!("{kind} {name}");

        described(signature.trim(), about)
    }))
    .collect();
    section(t(Text::DocParams), params);
    let typed = |names: &'static [&'static str]| {
        of(names)
            .map(|tag| {
                let (kind, about) = split_type(&tag.text);
                described(kind, about)
            })
            .collect::<Vec<_>>()
    };
    section(t(Text::DocReturns), typed(&["return", "returns"]));
    section(t(Text::DocType), typed(&["var"]));
    section(t(Text::DocThrows), typed(&["throws", "throw"]));
    let seen = (of(&["see", "link"]).map(|tag| {
        let (target, about) = split_word(&tag.text);

        format!("{} {}", reference(target), flat(about))
            .trim_end()
            .to_owned()
    }))
    .collect();
    section(t(Text::DocSee), seen);
    let known = [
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
        .filter(|tag| !known.contains(&tag.name.as_str()))
    {
        section(&format!("@{}", tag.name), vec![flat(&tag.text)]);
    }
    if !rows.is_empty() {
        let rows: Vec<String> = (rows.iter())
            .map(|(title, item)| format!("| {} | {} |", cell(title), cell(item)))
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
        let shown = markdown(DOC.lines());
        let parts: Vec<&str> = shown.split("\n\n").collect();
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
        let shown = markdown(doc.lines());
        let blocks: Vec<&str> = (shown.split("\n\n"))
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
        // Неизвестные теги и знак "меньше" остаются текстом.
        assert_eq!(html("a < b, <foo>"), "a < b, <foo>");
    }

    #[test]
    fn code_references_are_links_found_back_in_the_source() {
        let doc = "/**\n * См. {@link Builder::make() сборку} и {@link https://x.y док}.\n * @see \\App\\Builder\n * @see QueryBuilder::$items\n * @see array<int>\n */";
        let shown = markdown(doc.lines());
        assert!(shown.starts_with("См. [`сборку`](<Builder::make()>) и [док](https://x.y)."));
        assert!(shown.contains("| См. также: | [`\\App\\Builder`](<\\App\\Builder>) |"));
        assert!(shown.contains("|  | `array<int>` |"));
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

    #[test]
    fn only_multiline_docblocks_after_an_indent_are_found() {
        let text = "<?php\n/** @var int */\n$a = 1; /**\n */\n  /**\n   * x\n   */\n/**/\nfn();\n";
        assert_eq!(find(text.lines()), [(4, 6)]);
    }
}
