//! Цвета кусков строк: строки найденного по проекту окрашены по разбору всего своего файла с
//! места куска в строке.

use pepe_lib::lang::syntax::colors;
use pepe_ui::{
    draw::Item,
    syntax::{HighlightKind, SCOPES},
};

use super::harness::{Harness, in_both_orders};
use crate::{config::view::Language, layout::view::PROMPT};

/// Вид подсветки класса: имя захвата.
fn scope(class: HighlightKind) -> &'static str {
    SCOPES
        .get(usize::from(class.0))
        .map_or("text", |(name, _)| name)
}

/// Нарисованная строка найденного с текстом `text`: куски её текста одного цвета и их виды.
fn painted(h: &Harness, text: &str) -> Option<Vec<(String, &'static str)>> {
    let list = h.exec.drawn(&PROMPT).next()?;
    let tint = list.items().iter().find_map(|item| match item {
        Item::Text {
            line,
            tint: Some(tint),
            ..
        } if line.text() == text => Some(tint.clone()),
        _ => None,
    })?;
    let shown = |byte: u32| (byte as usize).checked_sub(tint.base);
    let spans = tint.spans.iter().filter_map(|&(from, to, class)| {
        let (from, to) = (shown(from).unwrap_or(0), shown(to)?.min(text.len()));

        (from < to).then(|| (text[from..to].to_owned(), scope(class)))
    });

    Some(spans.collect())
}

/// Поиск по проекту нашёл `text`, цвета строк пришли; PHP включён.
fn found(h: &mut Harness, text: &str) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = false;
    });
    h.open("c.txt", false);
    h.grep(text);
    h.settle();
}

/// Цвета строки `line` всего текста `source`, разобранного отдельно, с байта `from` строки.
fn whole(
    language: Language,
    source: &str,
    line: usize,
    from: usize,
) -> Vec<(String, &'static str)> {
    let parsed = colors(&mut Default::default(), language, source.as_bytes()).unwrap();
    let text = source.lines().nth(line).unwrap();
    let spans = parsed.colors[line]
        .iter()
        .filter_map(|&(start, end, class)| {
            let (start, end) = ((start as usize).max(from), end as usize);

            (start < end).then(|| (text[start..end].to_owned(), scope(class)))
        });

    spans.collect()
}

/// Строка с отступом показана без него: цвета куска - цвета этой части строки по разбору файла.
#[test]
fn piece_takes_the_colours_of_its_place_in_the_line() {
    let rust = "fn f() {\n    let s = \"ab\"; // c\n}\n";
    in_both_orders(&[("a.rs", rust), ("c.txt", "shown\n")], |h| {
        found(h, "let s");
        let piece = painted(h, "let s = \"ab\"; // c").expect("строка найденного");
        assert_eq!(piece, whole(Language::Rust, rust, 1, 4));
        let kind = |text: &str| piece.iter().find(|it| it.0 == text).map(|it| it.1);
        assert!(
            kind("let").is_some_and(|it| it.starts_with("keyword")),
            "{piece:?}"
        );
        assert!(
            kind("\"ab\"").is_some_and(|it| it.starts_with("string")),
            "{piece:?}"
        );
        assert!(
            kind("// c").is_some_and(|it| it.starts_with("comment")),
            "{piece:?}"
        );
    });
}

/// Строка PHP без своего `<?php` окрашена как PHP: разбирается весь файл.
#[test]
fn php_line_without_its_own_tag_is_coloured_as_php() {
    let php = "<?php\n\nfunction f()\n{\n    $y = 'b';\n}\n";
    in_both_orders(&[("a.php", php), ("c.txt", "shown\n")], |h| {
        found(h, "$y");
        let piece = painted(h, "$y = 'b';").expect("строка найденного");
        assert!(
            piece
                .iter()
                .any(|(text, kind)| text == "$y" && kind.starts_with("variable")),
            "{piece:?}"
        );
        let string = |(text, kind): &(String, &str)| text == "'b'" && kind.starts_with("string");
        assert!(piece.iter().any(string), "{piece:?}");
    });
}

/// Кусок из середины блочного комментария - комментарий целиком.
#[test]
fn piece_inside_a_block_comment_is_a_comment() {
    let php = "<?php\n/*\n * $x = 'a';\n */\n$y = 1;\n";
    in_both_orders(&[("a.php", php), ("c.txt", "shown\n")], |h| {
        found(h, "$x");
        let piece = painted(h, "* $x = 'a';").expect("строка найденного");
        let text: String = piece.iter().map(|it| it.0.as_str()).collect();
        assert_eq!(text, "* $x = 'a';", "{piece:?}");
        assert!(
            piece.iter().all(|it| it.1.starts_with("comment")),
            "{piece:?}"
        );
    });
}

/// Кусок второй строки многострочной строки Rust - строка: `// c` в ней не комментарий.
#[test]
fn piece_inside_a_multiline_string_is_a_string() {
    let rust = "fn f() {\n    let s = \"a\n    b // c\";\n}\n";
    in_both_orders(&[("a.rs", rust), ("c.txt", "shown\n")], |h| {
        found(h, "b // c");
        let piece = painted(h, "b // c\";").expect("строка найденного");
        assert_eq!(piece[0].0, "b // c\"", "{piece:?}");
        assert!(piece[0].1.starts_with("string"), "{piece:?}");
    });
}
