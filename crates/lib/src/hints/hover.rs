//! Подсказка о том, что под указателем: строки из ответа сервера на `textDocument/hover`.

use std::time::Duration;

use lsp_types::{HoverContents, MarkedString};
use pepe_ui::text::Phrase;

use crate::lang::syntax::{Language, Span, snippet_colors};

/// Сколько указатель стоит на имени, прежде чем спросить о нём.
pub const HOVER_DELAY: Duration = Duration::from_millis(500);

/// Строка подсказки: текст, цвета подсветки (у кода) и код ли это.
#[derive(Debug, Clone)]
pub struct InfoLine {
    pub text: String,
    pub colors: Vec<Span>,
    pub code: bool,
}

/// Текст ответа на `textDocument/hover`: разметка (`MarkupContent`), строка (`MarkedString`)
/// или список строк; у строки с языком - её текст.
pub fn markdown(contents: HoverContents) -> String {
    let part = |marked: MarkedString| match marked {
        MarkedString::String(text) => text,
        MarkedString::LanguageString(code) => code.value,
    };

    match contents {
        HoverContents::Markup(markup) => markup.value,
        HoverContents::Scalar(marked) => part(marked),
        HoverContents::Array(parts) => parts.into_iter().map(part).collect::<Vec<_>>().join("\n\n"),
    }
}

/// Строки подсказки из разметки: код из блоков ``` раскрашен по языку файла, текст остаётся
/// разметкой Markdown. Подряд идущие пустые строки схлопнуты.
pub fn lines(text: &str, language: Option<Language>) -> Vec<InfoLine> {
    let mut lines: Vec<InfoLine> = Vec::new();
    let mut code: Option<Vec<String>> = None;
    for raw in text.lines() {
        if raw.trim_start().starts_with("```") {
            match code.take() {
                Some(block) => lines.extend(highlight_block(&block, language)),
                None => code = Some(Vec::new()),
            }
            continue;
        }
        if let Some(block) = &mut code {
            block.push(raw.to_owned());
            continue;
        }
        // Разметку описания разбирает отрисовка.
        let plain = raw.to_owned();
        // Эмодзи (PHPantom ставит 📦 перед пакетом) в шрифте редактора нет.
        let plain: String = plain.chars().filter(|sign| !is_emoji(*sign)).collect();
        let plain = match raw.contains('\u{1F4E6}') {
            true => Phrase::Package(&plain.trim()).to_string(),
            false => plain,
        };
        let plain = plain.trim_end();
        if plain.is_empty() {
            if lines.last().is_some_and(|line| !line.text.is_empty()) {
                lines.push(InfoLine {
                    text: String::new(),
                    colors: Vec::new(),
                    code: false,
                });
            }
            continue;
        }
        // Текст переносит отрисовка по измеренной ширине.
        lines.push(InfoLine {
            text: plain.to_owned(),
            colors: Vec::new(),
            code: false,
        });
    }
    if let Some(block) = code {
        lines.extend(highlight_block(&block, language));
    }
    while lines.last().is_some_and(|line| line.text.is_empty()) {
        lines.pop();
    }

    lines
}

/// Строки кода с цветами: блок разбирается целиком, а показывается без обёртки, которую
/// сервер дописывает ради разбора: открывающего тега PHP, `namespace`, заголовка класса и
/// закрывающей скобки. Отступ оставшихся строк убран.
fn highlight_block(block: &[String], language: Option<Language>) -> Vec<InfoLine> {
    let php = language == Some(Language::Php);
    let typed: Vec<String> = match php {
        true => block.iter().map(|line| typed_const(line)).collect(),
        false => block.to_vec(),
    };
    let block = &typed[..];
    let colors = language.map(|language| snippet_colors(language, &block.join("\n")));
    let tag = |text: &str| text.trim() == "<?php";
    let wrapper = |text: &str| {
        let text = text.trim();
        text.starts_with("namespace ") || text.ends_with('{') || text == "}"
    };
    let kept = block
        .iter()
        .filter(|text| !tag(text) && !wrapper(text))
        .count();

    block
        .iter()
        .enumerate()
        // Без обёртки не остаётся ничего - блок показывается как есть, но без тега.
        .filter(|(_, text)| !tag(text) && (kept == 0 || !wrapper(text)))
        .map(|(index, text)| {
            let indent = text.len() - text.trim_start().len();
            let spans = (colors.as_ref()).and_then(|colors| colors.get(index));
            let spans = spans
                .into_iter()
                .flat_map(|spans| spans.iter())
                .filter(|&&(start, ..)| start as usize >= indent);
            let shift = indent as u32;

            InfoLine {
                text: text.trim_start().to_owned(),
                colors: spans
                    .map(|&(start, end, class)| (start - shift, end - shift, class))
                    .collect(),
                code: true,
            }
        })
        .collect()
}

/// Объявление константы PHP без типа с типом, выведенным из значения-литерала
/// (`const A = 'x';` - `const string A = 'x';`), как его показывает IDEA. Значение-выражение
/// (`self::B`, вызов) и константа с типом остаются как есть.
fn typed_const(line: &str) -> String {
    let Some(at) = line.find("const ") else {
        return line.to_owned();
    };
    let (head, rest) = line.split_at(at + "const ".len());
    let modifiers = ["public", "protected", "private", "final"];
    let before_ok = head[..at]
        .split_whitespace()
        .all(|word| modifiers.contains(&word));
    let Some((name, value)) = rest.split_once('=') else {
        return line.to_owned();
    };
    // Между `const` и `=` - одно имя: типа нет.
    let mut words = name.split_whitespace();
    let (Some(_), None) = (words.next(), words.next()) else {
        return line.to_owned();
    };
    let value = value.trim().trim_end_matches(';').trim();
    let lower = value.to_ascii_lowercase();
    let number = value.trim_start_matches('-');
    let kind = match () {
        _ if value.starts_with(['\'', '"']) => "string",
        _ if lower == "true" || lower == "false" => "bool",
        _ if lower == "null" => "null",
        _ if value.starts_with('[') || lower.starts_with("array(") => "array",
        _ if !number.is_empty()
            && number
                .chars()
                .all(|sign| sign.is_ascii_digit() || sign == '_') =>
        {
            "int"
        }
        _ if number.parse::<f64>().is_ok() => "float",
        _ => return line.to_owned(),
    };
    if !before_ok {
        return line.to_owned();
    }

    format!("{head}{kind} {}", rest.trim_start())
}

/// Знак эмодзи или пиктограммы: их нет в шрифте редактора.
fn is_emoji(sign: char) -> bool {
    matches!(sign as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0xFE0F)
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
        let lines = lines(&markdown(hover(answer).contents), None);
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

    /// Образцы `contents` из спецификации: `MarkedString` строкой и с языком, их список и
    /// `MarkupContent` простым текстом.
    #[test]
    fn hover_contents_are_read_in_all_their_shapes() {
        let text =
            |contents: serde_json::Value| markdown(hover(json!({"contents": contents})).contents);
        assert_eq!(text(json!("Находит")), "Находит");
        assert_eq!(
            text(json!({"language": "php", "value": "function find(): ?Model"})),
            "function find(): ?Model"
        );
        assert_eq!(
            text(json!(["a", {"language": "php", "value": "b"}])),
            "a\n\nb"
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
        let lines = highlight_block(&block, None);
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["public const MAX = 10;"]);
    }

    #[test]
    fn package_mark_is_spelled_out() {
        let package = lines_of("\u{1F4E6} symfony/validator");
        assert_eq!(package, ["пакет: symfony/validator"]);
    }

    fn lines_of(text: &str) -> Vec<String> {
        lines(text, None)
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    #[test]
    fn constant_gets_its_type_from_the_literal() {
        let typed = |line: &str| typed_const(line);
        assert_eq!(
            typed("    public const A = '30fb';"),
            "    public const string A = '30fb';"
        );
        assert_eq!(typed("const N = -42;"), "const int N = -42;");
        assert_eq!(typed("const F = 1.5;"), "const float F = 1.5;");
        assert_eq!(typed("const L = [1, 2];"), "const array L = [1, 2];");
        assert_eq!(typed("const B = FALSE;"), "const bool B = FALSE;");
        // Тип уже есть, значение - выражение, не объявление константы.
        assert_eq!(typed("const string A = 'x';"), "const string A = 'x';");
        assert_eq!(typed("const A = self::B;"), "const A = self::B;");
        assert_eq!(typed("$a = 1;"), "$a = 1;");
    }
}
