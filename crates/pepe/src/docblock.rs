//! Докблоки `/** ... */` PHP и JSDoc: где они в тексте и их разметка Markdown для показа
//! оформленными: описание, затем теги списками с типами и описаниями.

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
fn bare<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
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
    for line in bare(lines) {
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

/// Ссылка на адрес или имя кодом.
fn reference(target: &str) -> String {
    match target.starts_with("http://") || target.starts_with("https://") {
        true => format!("[{target}]({target})"),
        false => code(target),
    }
}

/// Встроенные теги `{@link X}`, `{@see X}` и простая разметка HTML - в Markdown.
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
            (_, _, label) => code(label),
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
        ("<p>", "\n\n"),
        ("</p>", "\n\n"),
        ("<br>", "\n\n"),
        ("<br/>", "\n\n"),
        ("<br />", "\n\n"),
    ];
    for (tag, mark) in tags {
        out = out.replace(tag, mark);
    }

    out
}

/// Текст тега в одну строку.
fn flat(text: &str) -> String {
    inline(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Разметка Markdown докблока из его строк `lines`: пометка об устаревании, описание, затем
/// параметры, результат, исключения, ссылки и прочие теги.
pub fn markdown<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let (description, tags) = parse(lines);
    let mut parts: Vec<String> = Vec::new();
    for tag in tags.iter().filter(|tag| tag.name == "deprecated") {
        parts.push(
            format!("**Устарело.** {}", flat(&tag.text))
                .trim_end()
                .to_owned(),
        );
    }
    if !description.is_empty() {
        parts.push(inline(&description));
    }
    let list = |title: &str, items: Vec<String>, parts: &mut Vec<String>| {
        if !items.is_empty() {
            parts.push(format!("**{title}**\n\n{}", items.join("\n")));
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
        let kind = match kind {
            "" => String::new(),
            kind => format!(" {}", code(kind)),
        };

        format!("- **{name}**{kind} {}", flat(about))
            .trim_end()
            .to_owned()
    }))
    .collect();
    list("Параметры", params, &mut parts);
    for tag in of(&["return", "returns", "var"]) {
        let (kind, about) = split_type(&tag.text);
        let title = match tag.name.as_str() {
            "var" => "Тип:",
            _ => "Возвращает:",
        };
        parts.push(
            format!("**{title}** {} {}", code(kind), flat(about))
                .trim_end()
                .to_owned(),
        );
    }
    let thrown = (of(&["throws", "throw"]).map(|tag| {
        let (kind, about) = split_type(&tag.text);

        format!("- {} {}", code(kind), flat(about))
            .trim_end()
            .to_owned()
    }))
    .collect();
    list("Исключения", thrown, &mut parts);
    let seen = (of(&["see", "link"]).map(|tag| {
        let (target, about) = split_word(&tag.text);

        format!("- {} {}", reference(target), flat(about))
            .trim_end()
            .to_owned()
    }))
    .collect();
    list("См. также", seen, &mut parts);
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
    let other = (tags.iter())
        .filter(|tag| !known.contains(&tag.name.as_str()))
        .map(|tag| {
            format!("- *@{}* {}", tag.name, flat(&tag.text))
                .trim_end()
                .to_owned()
        })
        .collect();
    list("Ещё", other, &mut parts);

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
    fn markdown_lists_tags_with_types_and_descriptions() {
        let shown = markdown(DOC.lines());
        let parts: Vec<&str> = shown.split("\n\n").collect();
        assert_eq!(
            parts,
            [
                "**Устарело.** используйте other()",
                "Строит запрос из данных, см. `Builder::make()`.",
                "Второй абзац с `$x`.",
                "**Параметры**",
                "- **$data** `array<string, int>` данные на двух строках\n- **$limit** `int`",
                "**Возвращает:** `static|null`",
                "**Исключения**",
                "- `\\InvalidArgumentException` если пусто",
                "**См. также**",
                "- [https://php.net/manual](https://php.net/manual)",
                "**Ещё**",
                "- *@since* 2.0",
            ]
        );
        // JSDoc: тип в фигурных скобках, имя без `$`.
        let js = "/**\n * Сумма.\n * @param {number} a первое\n * @returns {number}\n */";
        assert_eq!(
            markdown(js.lines()),
            "Сумма.\n\n**Параметры**\n\n- **a** `number` первое\n\n**Возвращает:** `number`"
        );
    }

    #[test]
    fn only_multiline_docblocks_after_an_indent_are_found() {
        let text = "<?php\n/** @var int */\n$a = 1; /**\n */\n  /**\n   * x\n   */\n/**/\nfn();\n";
        assert_eq!(find(text.lines()), [(4, 6)]);
    }
}
