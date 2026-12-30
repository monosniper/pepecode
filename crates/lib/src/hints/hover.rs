//! Подсказка о слове под указателем: превращает ответ сервера на `textDocument/hover` в строки.

use std::time::Duration;

use lsp_types::{HoverContents, MarkedString};
use pepe_ui::text::{Phrase, shown};

use crate::lang::{
    languages::LinePattern,
    syntax::{Language, Span, snippet_colors},
};

/// Сколько указатель должен простоять на имени, прежде чем редактор спросит о нём сервер.
pub const HOVER_DELAY: Duration = Duration::from_millis(500);

/// Через сколько вопрос повторяется, если сервер ещё читал текст и ответил пустотой. Сколько
/// значений, столько и повторов.
pub const HOVER_RETRY_DELAYS: [Duration; 2] =
    [Duration::from_millis(250), Duration::from_millis(500)];

/// Строка подсказки: текст, цвета подсветки (только у кода) и признак кода.
#[derive(Debug, Clone)]
pub struct InfoLine {
    pub text: String,
    pub colors: Vec<Span>,
    pub code: bool,
}

/// Текст ответа на `textDocument/hover`. Сервер присылает разметку (`MarkupContent`), строку
/// (`MarkedString`) или список строк; строка с указанным языком - блок кода.
pub fn markdown(contents: HoverContents) -> String {
    let marked_text = |marked_string: MarkedString| match marked_string {
        MarkedString::String(text) => text,
        MarkedString::LanguageString(code) => format!("```{}\n{}\n```", code.language, code.value),
    };

    match contents {
        HoverContents::Markup(markup) => markup.value,
        HoverContents::Scalar(marked_string) => marked_text(marked_string),
        HoverContents::Array(parts) => parts
            .into_iter()
            .map(marked_text)
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

/// Ограждение, с которого начинается строка `line`: три и больше знаков ` или ~. Текст в обратных
/// кавычках с ``` посреди строки блока не открывает.
fn fence(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let sign = line.chars().next().filter(|sign| "`~".contains(*sign))?;
    let (fence, rest) = line.split_at(line.len() - line.trim_start_matches(sign).len());

    (fence.len() >= 3 && !(sign == '`' && rest.contains(sign))).then_some(fence)
}

/// Закрывает ли строка `line` блок, открытый ограждением `open_fence`: знак тот же, их не меньше, и
/// за ними ничего нет.
fn closes(line: &str, open_fence: &str) -> bool {
    fence(line).is_some_and(|fence| fence.starts_with(open_fence) && line.trim() == fence)
}

/// Может ли в разметке быть блок кода.
pub fn may_have_code(markup: &str) -> bool {
    markup.contains("```") || markup.contains("~~~")
}

/// Есть ли в разметке ответа текст помимо блоков кода и черт между ними.
pub fn has_description(markup: &str) -> bool {
    let mut open_fence = None;
    markup.lines().any(|line| {
        let line = line.trim();
        if let Some(fence) = open_fence {
            open_fence = (!closes(line, fence)).then_some(fence);

            return false;
        }
        open_fence = fence(line);

        open_fence.is_none()
            && !line.is_empty()
            && line.chars().any(|char| !matches!(char, '-' | '*' | '_'))
    })
}

/// Язык блока кода, который открывает строка `line`: ` ```rust,no_run `. Без имени это язык файла
/// `file_language`, а у незнакомого имени языка нет.
fn block_language(line: &str, file_language: Option<Language>) -> Option<Language> {
    let name = line.trim().trim_start_matches(['`', '~']).trim_start();
    let name = name.split([',', ' ', '{']).next().unwrap_or_default();

    match name.is_empty() {
        true => file_language,
        false => Language::by_name(name),
    }
}

/// Разбивает разметку на строки подсказки. Код из блоков ``` и ~~~ раскрашивается по языку блока, а
/// если он не назван, - по языку файла, остальной текст остаётся разметкой Markdown, а несколько
/// пустых строк подряд сливаются в одну.
pub fn lines(text: &str, language: Option<Language>) -> Vec<InfoLine> {
    let mut lines: Vec<InfoLine> = Vec::new();
    let mut open_block: Option<(&str, Vec<String>, Option<Language>)> = None;
    for source_line in text.lines() {
        if let Some((open_fence, mut block, block_language)) = open_block.take() {
            match closes(source_line, open_fence) {
                true => lines.extend(highlight_block(&block, block_language)),
                false => {
                    block.push(source_line.to_owned());
                    open_block = Some((open_fence, block, block_language));
                }
            }
            continue;
        }
        if let Some(fence) = fence(source_line) {
            open_block = Some((fence, Vec::new(), block_language(source_line, language)));
            continue;
        }
        // В шрифте редактора нет эмодзи, а PHPantom ставит 📦 перед именем пакета.
        let line_text: String = source_line
            .chars()
            .filter(|char| !is_emoji(*char))
            .collect();
        let line_text = match source_line.trim_start().starts_with('\u{1F4E6}') {
            true => Phrase::Package(shown(line_text.trim())).to_string(),
            false => line_text,
        };
        let line_text = line_text.trim_end();
        if line_text.is_empty() {
            if lines.last().is_some_and(|line| !line.text.is_empty()) {
                lines.push(InfoLine {
                    text: String::new(),
                    colors: Vec::new(),
                    code: false,
                });
            }
            continue;
        }
        // Длинные строки не переносятся здесь: это делает отрисовка по измеренной ширине.
        lines.push(InfoLine {
            text: line_text.to_owned(),
            colors: Vec::new(),
            code: false,
        });
    }
    if let Some((_, block, language)) = open_block {
        lines.extend(highlight_block(&block, language));
    }
    while lines.last().is_some_and(|line| line.text.is_empty()) {
        lines.pop();
    }

    lines
}

/// Строки кода с цветами. Блок разбирается целиком, но показывается без обёртки, которую сервер
/// добавляет ради разбора: какие строки ею бывают, говорит описание языка (`HoverRules`). Общий
/// отступ убирается.
fn highlight_block(block: &[String], language: Option<Language>) -> Vec<InfoLine> {
    let is_php = language == Some(Language::Php);
    let typed_lines: Vec<String> = match is_php {
        true => block.iter().map(|line| typed_const(line)).collect(),
        false => block.to_vec(),
    };
    let block = &typed_lines[..];
    let colors = language.map(|language| snippet_colors(language, &block.join("\n")));
    let rules = language.map(Language::hover_rules);
    let is_any =
        |patterns: &[LinePattern], text: &str| patterns.iter().any(|pattern| pattern.matches(text));
    let is_hidden = |text: &str| rules.is_some_and(|rules| is_any(rules.hidden, text));
    let is_wrapper = |text: &str| rules.is_some_and(|rules| is_any(rules.wrapper, text));
    let has_content = (block.iter()).any(|text| !is_hidden(text) && !is_wrapper(text));
    // Если в блоке только обёртка, он показывается с ней.
    let shown_lines: Vec<(usize, &String)> = (block.iter().enumerate())
        .filter(|(_, text)| !is_hidden(text) && !(has_content && is_wrapper(text)))
        .collect();
    let common_indent = (shown_lines.iter())
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(_, text)| indent(text))
        .reduce(common_prefix)
        .unwrap_or_default();

    (shown_lines.into_iter())
        .map(|(index, text)| {
            let indent = common_prefix(text, common_indent).len();
            let spans = (colors.as_ref()).and_then(|colors| colors.get(index));
            let spans = spans
                .into_iter()
                .flat_map(|spans| spans.iter())
                .filter(|&&(_, end, _)| end as usize > indent);
            let shift = indent as u32;

            InfoLine {
                text: text[indent..].to_owned(),
                // Участок многострочного комментария или строки начинается раньше конца отступа.
                colors: spans
                    .map(|&(start, end, class)| (start.max(shift) - shift, end - shift, class))
                    .collect(),
                code: true,
            }
        })
        .collect()
}

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// Общее начало строк `one` и `other`.
fn common_prefix<'a>(one: &'a str, other: &str) -> &'a str {
    let is_different = |((_, left), right): &((usize, char), char)| left != right;
    let end = (one.char_indices().zip(other.chars())).find(is_different);

    &one[..end.map_or(one.len().min(other.len()), |((byte, _), _)| byte)]
}

/// Дописывает в объявление константы PHP тип, выведенный из литерала, как это делает IDEA: `const A
/// = 'x';` становится `const string A = 'x';`. Константа с типом или со значением-выражением
/// (`self::B`, вызов) не меняется.
fn typed_const(line: &str) -> String {
    let Some(const_start) = line.find("const ") else {
        return line.to_owned();
    };
    let (head, rest) = line.split_at(const_start + "const ".len());
    let modifiers = ["public", "protected", "private", "final"];
    let has_only_modifiers = head[..const_start]
        .split_whitespace()
        .all(|word| modifiers.contains(&word));
    let Some((name, value)) = rest.split_once('=') else {
        return line.to_owned();
    };
    // Если между `const` и `=` стоит не одно имя, тип уже указан.
    let mut words = name.split_whitespace();
    let (Some(_), None) = (words.next(), words.next()) else {
        return line.to_owned();
    };
    let value = value.trim().trim_end_matches(';').trim();
    let lowercase = value.to_ascii_lowercase();
    let unsigned = value.trim_start_matches('-');
    let type_name = match () {
        _ if value.starts_with(['\'', '"']) => "string",
        _ if lowercase == "true" || lowercase == "false" => "bool",
        _ if lowercase == "null" => "null",
        _ if value.starts_with('[') || lowercase.starts_with("array(") => "array",
        _ if !unsigned.is_empty()
            && unsigned
                .chars()
                .all(|char| char.is_ascii_digit() || char == '_') =>
        {
            "int"
        }
        _ if unsigned.parse::<f64>().is_ok() => "float",
        _ => return line.to_owned(),
    };
    if !has_only_modifiers {
        return line.to_owned();
    }

    format!("{head}{type_name} {}", rest.trim_start())
}

/// Эмодзи и пиктограммы, которых нет в шрифте редактора.
fn is_emoji(char: char) -> bool {
    matches!(char as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0xFE0F)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use lsp_types::Hover;

    #[test]
    fn hover_markdown_becomes_text_and_code() {
        let answer = json!({"contents": {"kind": "markdown", "value":
            "Находит **сущность**.\n\n\n**$id** `int`\n\n```php\n<?php\nfunction find(int $id): ?Model;\n```"}});
        let lines = lines(&markdown(hover(answer).contents), Some(Language::Php));
        let texts: Vec<_> = lines
            .iter()
            .map(|line| (line.text.as_str(), line.code))
            .collect();
        assert_eq!(
            texts,
            [
                ("Находит **сущность**.", false),
                ("", false),
                ("**$id** `int`", false),
                ("", false),
                ("function find(int $id): ?Model;", true),
            ]
        );
    }

    fn hover(answer: serde_json::Value) -> Hover {
        crate::lsp::parse::<lsp_types::request::HoverRequest>(answer)
            .flatten()
            .unwrap()
    }

    /// Образцы `contents` из спецификации: `MarkedString` строкой и с языком, список таких строк и
    /// `MarkupContent` с простым текстом.
    #[test]
    fn hover_contents_are_read_in_all_their_shapes() {
        let text =
            |contents: serde_json::Value| markdown(hover(json!({"contents": contents})).contents);
        assert_eq!(text(json!("Находит")), "Находит");
        assert_eq!(
            text(json!({"language": "php", "value": "function find(): ?Model"})),
            "```php\nfunction find(): ?Model\n```"
        );
        assert_eq!(
            text(json!(["a", {"language": "php", "value": "b"}])),
            "a\n\n```php\nb\n```"
        );
        assert_eq!(text(json!({"kind": "plaintext", "value": "c"})), "c");
        let ranged = json!({"contents": "d", "range": {"start": {"line": 0, "character": 1},
            "end": {"line": 0, "character": 2}}});
        assert_eq!(markdown(hover(ranged).contents), "d");
    }

    #[test]
    fn server_wrapper_around_a_member_is_dropped() {
        let block = [
            "namespace App;".to_owned(),
            "class Limits {".to_owned(),
            "    public const MAX = 10;".to_owned(),
            "}".to_owned(),
        ];
        let lines = highlight_block(&block, Some(Language::Php));
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["public const int MAX = 10;"]);
        // Класс без содержимого - это он сам, а не обёртка.
        let lines = highlight_block(
            &["<?php", "class A {", "}"].map(String::from),
            Some(Language::Php),
        );
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["class A {", "}"]);
    }

    /// У остальных языков сервер ничего не заворачивает: скобки и `namespace` в ответе - сам код.
    #[test]
    fn declaration_of_another_language_is_shown_whole() {
        for (language, declaration) in [
            (Language::Rust, "pub struct Foo {\n    a: i32,\n}"),
            (Language::Cpp, "namespace app {\nint a;\n}"),
            (Language::Typescript, "interface Foo {\n    a: number;\n}"),
        ] {
            let lines = lines(&format!("```x\n{declaration}\n```"), Some(language));
            let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
            assert_eq!(texts.join("\n"), declaration);
        }
    }

    #[test]
    fn only_the_common_indent_of_a_block_is_removed() {
        let hover_lines = |block: &[&str], language| {
            let block: Vec<String> = block.iter().map(|&line| line.into()).collect();

            highlight_block(&block, language)
        };
        let lines = hover_lines(&["    fn f()", "    where", "", "        T: X;"], None);
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["fn f()", "where", "", "    T: X;"]);
        // Отступы из разных знаков: общее - только их одинаковое начало.
        let lines = hover_lines(&["  \u{a0}a", "  \tb", " "], None);
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["\u{a0}a", "\tb", ""]);
        // Строка внутри комментария окрашена вся, хотя участок начался в отступе.
        let lines = hover_lines(
            &["    /* раз", "    два */", "    int a;"],
            Some(Language::C),
        );
        let ends: Vec<_> = (lines[1].colors.iter())
            .map(|&(start, end, _)| (start, end))
            .collect();
        assert_eq!(ends, [(0, lines[1].text.len() as u32)]);
    }

    #[test]
    fn only_code_is_no_description() {
        let declaration = "```php\n<?php\nclass Lead { public const A = 'a'; }\n```";
        assert!(!has_description(declaration));
        assert!(!has_description(&format!(
            "{declaration}\n\n---\n\n{declaration}"
        )));
        assert!(!has_description(""));
        assert!(has_description(&format!(
            "{declaration}\n\nНазвание колонки."
        )));
        assert!(has_description("Находит **сущность**."));
    }

    /// Пример в документации раскрашивается по своему языку, а не по языку файла.
    #[test]
    fn block_is_coloured_in_its_own_language() {
        let has_colors = |fence: &str, code: &str| {
            let lines = lines(&format!("```{fence}\n{code}\n```"), Some(Language::Rust));

            !lines[0].colors.is_empty()
        };
        assert!(has_colors("", "let x = 1;"));
        assert!(has_colors("rust", "let x = 1;"));
        assert!(has_colors("rust,no_run", "let x = 1;"));
        assert!(has_colors("json", "{\"a\": 1}"));
        assert!(!has_colors("text", "let x = 1;"));
        assert_eq!(
            lines("```php\n<?php\nnamespace A;\nfn();\n```", None)[0].text,
            "fn();"
        );
    }

    /// Блок закрывает только такое же ограждение или длиннее: внутри бывают другие.
    #[test]
    fn block_is_closed_by_its_own_fence() {
        let shown = |markup: &str| -> Vec<(String, bool)> {
            let lines = lines(markup, None).into_iter();

            lines.map(|line| (line.text, line.code)).collect()
        };
        let line = |text: &str, code| (text.to_owned(), code);
        for (open, inner, close) in [
            ("~~~~", "```", "~~~~"),
            ("````", "```", "`````"),
            ("```", "~~~", "```"),
            ("```", "```rust", "```"),
        ] {
            let markup = format!("{open}\n{inner}\nкод\n{close}\nтекст");
            let expected = [line(inner, true), line("код", true), line("текст", false)];
            assert_eq!(shown(&markup), expected, "{markup}");
            assert!(may_have_code(&markup));
            assert!(has_description(&markup), "{markup}");
            assert!(!has_description(markup.trim_end_matches("\nтекст")));
        }
        assert_eq!(
            shown("```код``` в строке"),
            [line("```код``` в строке", false)]
        );
    }

    #[test]
    fn package_mark_is_spelled_out() {
        let package = lines_of("\u{1F4E6} symfony/validator");
        assert_eq!(package, ["пакет: symfony/validator"]);
        let text = lines_of("Собирает \u{1F4E6} из файлов");
        assert_eq!(text, ["Собирает  из файлов"]);
    }

    fn lines_of(text: &str) -> Vec<String> {
        lines(text, None)
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    #[test]
    fn constant_gets_its_type_from_the_literal() {
        let const_with_type = |line: &str| typed_const(line);
        assert_eq!(
            const_with_type("    public const A = '30fb';"),
            "    public const string A = '30fb';"
        );
        assert_eq!(const_with_type("const N = -42;"), "const int N = -42;");
        assert_eq!(const_with_type("const F = 1.5;"), "const float F = 1.5;");
        assert_eq!(
            const_with_type("const L = [1, 2];"),
            "const array L = [1, 2];"
        );
        assert_eq!(const_with_type("const B = FALSE;"), "const bool B = FALSE;");
        // Не меняются: константа с типом, значение-выражение, не объявление константы.
        assert_eq!(
            const_with_type("const string A = 'x';"),
            "const string A = 'x';"
        );
        assert_eq!(const_with_type("const A = self::B;"), "const A = self::B;");
        assert_eq!(const_with_type("$a = 1;"), "$a = 1;");
    }
}
