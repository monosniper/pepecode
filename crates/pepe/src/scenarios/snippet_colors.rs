//! Сценарии цветов найденного по проекту: показанная часть строки раскрашена так же, как при
//! разборе всего файла.

use pepe_lib::lang::syntax::parse;
use pepe_ui::{
    draw::Item,
    syntax::{HighlightKind, SCOPES},
};

use super::harness::{Harness, in_both_orders};
use crate::{config::view::Language, search::view::INPUT_LINE};

/// Имя захвата, которому соответствует вид подсветки.
fn capture_name(kind: HighlightKind) -> &'static str {
    SCOPES
        .get(usize::from(kind.0))
        .map_or("text", |(name, _)| name)
}

/// Цвета нарисованной строки найденного `text`: её части и имена их захватов.
fn line_colors(h: &Harness, text: &str) -> Option<Vec<(String, &'static str)>> {
    let draw_list = h.exec.drawn(&INPUT_LINE).next()?;
    let tint = draw_list.items().iter().find_map(|item| match item {
        Item::Text {
            line,
            tint: Some(tint),
            ..
        } if line.text() == text => Some(tint.clone()),
        _ => None,
    })?;
    let text_offset = |byte: u32| (byte as usize).checked_sub(tint.base);
    let spans = tint.spans.iter().filter_map(|&(start, end, kind)| {
        let (start, end) = (
            text_offset(start).unwrap_or(0),
            text_offset(end)?.min(text.len()),
        );

        (start < end).then(|| (text[start..end].to_owned(), capture_name(kind)))
    });

    Some(spans.collect())
}

/// Включает PHP, ищет `text` по проекту и ждёт цветов найденных строк.
fn search_project(h: &mut Harness, text: &str) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = false;
    });
    h.open("c.txt", false);
    h.grep(text);
    h.settle();
}

/// Цвета строки `line` файла `source`, начиная с байта `from`, по разбору всего файла.
fn file_line_colors(
    language: Language,
    source: &str,
    line: usize,
    from: usize,
) -> Vec<(String, &'static str)> {
    let parsed = parse(&mut Default::default(), language, source.as_bytes()).unwrap();
    let text = source.lines().nth(line).unwrap();
    let spans = parsed.colors[line]
        .iter()
        .filter_map(|&(start, end, kind)| {
            let (start, end) = ((start as usize).max(from), end as usize);

            (start < end).then(|| (text[start..end].to_owned(), capture_name(kind)))
        });

    spans.collect()
}

/// Строка показана без отступа, а цвета у неё те же, что в этом месте файла.
#[test]
fn piece_takes_the_colours_of_its_place_in_the_line() {
    let source = "fn f() {\n    let s = \"ab\"; // c\n}\n";
    in_both_orders(&[("a.rs", source), ("c.txt", "shown\n")], |h| {
        search_project(h, "let s");
        let colors = line_colors(h, "let s = \"ab\"; // c").expect("строка найденного");
        assert_eq!(colors, file_line_colors(Language::Rust, source, 1, 4));
        let capture_of = |text: &str| colors.iter().find(|it| it.0 == text).map(|it| it.1);
        assert!(
            capture_of("let").is_some_and(|it| it.starts_with("keyword")),
            "{colors:?}"
        );
        assert!(
            capture_of("\"ab\"").is_some_and(|it| it.starts_with("string")),
            "{colors:?}"
        );
        assert!(
            capture_of("// c").is_some_and(|it| it.starts_with("comment")),
            "{colors:?}"
        );
    });
}

/// Строка PHP без своего `<?php` раскрашена как PHP, потому что разбирается весь файл.
#[test]
fn php_line_without_its_own_tag_is_coloured_as_php() {
    let source = "<?php\n\nfunction f()\n{\n    $y = 'b';\n}\n";
    in_both_orders(&[("a.php", source), ("c.txt", "shown\n")], |h| {
        search_project(h, "$y");
        let colors = line_colors(h, "$y = 'b';").expect("строка найденного");
        assert!(
            colors
                .iter()
                .any(|(text, capture)| text == "$y" && capture.starts_with("variable")),
            "{colors:?}"
        );
        let is_string =
            |(text, capture): &(String, &str)| text == "'b'" && capture.starts_with("string");
        assert!(colors.iter().any(is_string), "{colors:?}");
    });
}

/// Строка внутри блочного комментария целиком раскрашена как комментарий.
#[test]
fn piece_inside_a_block_comment_is_a_comment() {
    let source = "<?php\n/*\n * $x = 'a';\n */\n$y = 1;\n";
    in_both_orders(&[("a.php", source), ("c.txt", "shown\n")], |h| {
        search_project(h, "$x");
        let colors = line_colors(h, "* $x = 'a';").expect("строка найденного");
        let joined_text: String = colors.iter().map(|it| it.0.as_str()).collect();
        assert_eq!(joined_text, "* $x = 'a';", "{colors:?}");
        assert!(
            colors.iter().all(|it| it.1.starts_with("comment")),
            "{colors:?}"
        );
    });
}

/// Вторая строка многострочного литерала Rust раскрашена как строка, хотя в ней есть `//`.
#[test]
fn piece_inside_a_multiline_string_is_a_string() {
    let source = "fn f() {\n    let s = \"a\n    b // c\";\n}\n";
    in_both_orders(&[("a.rs", source), ("c.txt", "shown\n")], |h| {
        search_project(h, "b // c");
        let colors = line_colors(h, "b // c\";").expect("строка найденного");
        assert_eq!(colors[0].0, "b // c\"", "{colors:?}");
        assert!(colors[0].1.starts_with("string"), "{colors:?}");
    });
}
