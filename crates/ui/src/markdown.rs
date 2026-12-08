//! Markdown: подсветка исходного текста и блоки для предпросмотра. Разбор - pulldown-cmark
//! (CommonMark с таблицами, зачёркиванием и списками задач).

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::syntax::Class;

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Класс цвета каждого байта исходного текста: заголовки, выделение, код, ссылки, цитаты.
pub fn classes(text: &[u8]) -> Vec<Option<Class>> {
    let mut classes = vec![None; text.len()];
    let Ok(source) = std::str::from_utf8(text) else {
        return classes;
    };
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        let class = match event {
            Event::Start(Tag::Heading { .. }) => Class::Function,
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => Class::Type,
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => Class::String,
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => Class::Property,
            Event::Start(Tag::BlockQuote(_)) => Class::Comment,
            Event::Start(Tag::Item) => {
                // Знак пункта списка - до первого пробела.
                let mark = source[range.clone()].find(char::is_whitespace).unwrap_or(0);
                classes[range.start..range.start + mark].fill(Some(Class::Keyword));
                continue;
            }
            Event::Html(_) | Event::InlineHtml(_) => Class::Tag,
            Event::Rule => Class::Keyword,
            _ => continue,
        };
        classes[range].fill(Some(class));
    }

    classes
}

/// Как выглядит кусок текста в предпросмотре.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Style {
    pub(crate) strong: bool,
    pub(crate) emphasis: bool,
    pub(crate) code: bool,
    pub(crate) link: bool,
    pub(crate) strike: bool,
}

/// Кусок текста одного вида; у ссылки - её адрес.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    pub(crate) text: String,
    pub(crate) style: Style,
    pub(crate) url: Option<String>,
}

/// Вид блока предпросмотра.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kind {
    /// Заголовок уровня 1-6.
    Heading(u8),
    Paragraph,
    /// Строки блока кода: переносятся как есть, без склейки.
    Code,
    /// Пункт списка: глубина вложенности и знак (`•`, `3.`, `☐`, `☑`).
    Item(usize, String),
    Rule,
    /// Строка таблицы: ячейки через `CELL`; `true` - строка заголовка.
    Row(bool),
}

/// Граница ячеек в тексте строки таблицы.
pub(crate) const CELL: &str = "\u{1f}";

/// Блок предпросмотра: вид, глубина цитаты и куски текста.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub(crate) kind: Kind,
    pub(crate) quoted: usize,
    pub(crate) runs: Vec<Run>,
}

/// Блоки предпросмотра текста `source` по порядку.
pub fn blocks(source: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut style = Style::default();
    let (mut quoted, mut lists): (usize, Vec<Option<u64>>) = (0, Vec::new());
    let mut current: Option<Block> = None;
    let mut cells = 0;
    let start = |current: &mut Option<Block>, blocks: &mut Vec<Block>, kind, quoted| {
        if let Some(block) = current.take().filter(|block| !block.runs.is_empty()) {
            blocks.push(block);
        }
        *current = Some(Block {
            kind,
            quoted,
            runs: Vec::new(),
        });
    };
    let mut url: Option<String> = None;
    let push = |current: &mut Option<Block>, text: &str, style: Style, url: &Option<String>| {
        let block = current.get_or_insert_with(|| Block {
            kind: Kind::Paragraph,
            quoted: 0,
            runs: Vec::new(),
        });
        match block.runs.last_mut() {
            Some(run) if run.style == style && run.url == *url => run.text.push_str(text),
            _ => block.runs.push(Run {
                text: text.to_owned(),
                style,
                url: url.clone(),
            }),
        }
    };
    for event in Parser::new_ext(source, options()) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                start(&mut current, &mut blocks, Kind::Heading(level), quoted);
            }
            Event::Start(Tag::Paragraph) => {
                // Текст пункта списка идёт абзацем внутри пункта: он остаётся в пункте.
                let in_item = current.as_ref().is_some_and(|block| {
                    matches!(block.kind, Kind::Item(..)) && block.runs.is_empty()
                });
                if !in_item {
                    start(&mut current, &mut blocks, Kind::Paragraph, quoted);
                }
            }
            Event::Start(Tag::CodeBlock(_)) => {
                start(&mut current, &mut blocks, Kind::Code, quoted);
            }
            Event::Start(Tag::BlockQuote(_)) => quoted += 1,
            Event::End(TagEnd::BlockQuote(_)) => quoted = quoted.saturating_sub(1),
            Event::Start(Tag::List(first)) => lists.push(first),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                let depth = lists.len().saturating_sub(1);
                let mark = match lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    _ => "•".to_owned(),
                };
                start(&mut current, &mut blocks, Kind::Item(depth, mark), quoted);
            }
            Event::TaskListMarker(done) => {
                if let Some(Block {
                    kind: Kind::Item(_, mark),
                    ..
                }) = &mut current
                {
                    *mark = if done { "☑" } else { "☐" }.to_owned();
                }
            }
            Event::Start(Tag::TableHead) => {
                start(&mut current, &mut blocks, Kind::Row(true), quoted);
                cells = 0;
            }
            Event::Start(Tag::TableRow) => {
                start(&mut current, &mut blocks, Kind::Row(false), quoted);
                cells = 0;
            }
            Event::Start(Tag::TableCell) => {
                if cells > 0 {
                    push(&mut current, CELL, Style::default(), &None);
                }
                cells += 1;
            }
            Event::Start(Tag::Emphasis) => style.emphasis = true,
            Event::End(TagEnd::Emphasis) => style.emphasis = false,
            Event::Start(Tag::Strong) => style.strong = true,
            Event::End(TagEnd::Strong) => style.strong = false,
            Event::Start(Tag::Strikethrough) => style.strike = true,
            Event::End(TagEnd::Strikethrough) => style.strike = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                style.link = true;
                url = Some(dest_url.into_string());
            }
            Event::End(TagEnd::Link) => (style.link, url) = (false, None),
            Event::Rule => {
                start(&mut current, &mut blocks, Kind::Rule, quoted);
                push(&mut current, "", Style::default(), &None);
            }
            Event::Text(text) => push(&mut current, &text, style, &url),
            Event::Code(text) => {
                let code = Style {
                    code: true,
                    ..style
                };
                push(&mut current, &text, code, &url);
            }
            Event::SoftBreak => push(&mut current, " ", style, &url),
            Event::HardBreak => push(&mut current, "\n", style, &url),
            Event::Html(text) | Event::InlineHtml(text) => push(&mut current, &text, style, &url),
            _ => {}
        }
    }
    if let Some(block) = current.filter(|block| !block.runs.is_empty()) {
        blocks.push(block);
    }

    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_is_colored_by_markup() {
        let text = "# Заголовок\n\nтекст `код` и **жирный**\n\n- пункт\n";
        let classes = classes(text.as_bytes());
        let at = |part: &str| classes[text.find(part).unwrap()];
        assert_eq!(at("Заголовок"), Some(Class::Function));
        assert_eq!(at("код"), Some(Class::String));
        assert_eq!(at("жирный"), Some(Class::Type));
        assert_eq!(at("- пункт"), Some(Class::Keyword));
        assert_eq!(at("текст"), None);
    }

    #[test]
    fn preview_blocks_follow_the_document() {
        let text = "# Раз\n\nабзац *курсив*\nи дальше\n\n1. первый\n2. второй\n\n- [x] сделано\n\n```\ncode\n```\n\n> цитата\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let blocks = blocks(text);
        let kinds: Vec<_> = blocks.iter().map(|block| block.kind.clone()).collect();
        assert_eq!(
            kinds,
            [
                Kind::Heading(1),
                Kind::Paragraph,
                Kind::Item(0, "1.".into()),
                Kind::Item(0, "2.".into()),
                Kind::Item(0, "☑".into()),
                Kind::Code,
                Kind::Paragraph,
                Kind::Row(true),
                Kind::Row(false),
            ]
        );
        assert_eq!(blocks[1].runs[1].text, "курсив");
        assert!(blocks[1].runs[1].style.emphasis);
        assert_eq!(blocks[6].quoted, 1);
        let row: String = blocks[8].runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(row, format!("1{CELL}2"));
    }
}
