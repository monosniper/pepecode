//! Markdown: подсветка исходного текста и блоки для предпросмотра. Разбор - pulldown-cmark
//! (CommonMark с таблицами, зачёркиванием и списками задач).

use std::sync::Arc;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::{picture::Picture, syntax::HighlightKind};

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Класс цвета каждого байта исходного текста: заголовки, выделение, код, ссылки, цитаты.
pub fn classes(text: &[u8]) -> Vec<Option<HighlightKind>> {
    let mut classes = vec![None; text.len()];
    let Ok(source) = std::str::from_utf8(text) else {
        return classes;
    };
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        let class = match event {
            Event::Start(Tag::Heading { .. }) => HighlightKind::Function,
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => HighlightKind::Type,
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => HighlightKind::String,
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => HighlightKind::Property,
            Event::Start(Tag::BlockQuote(_)) => HighlightKind::Comment,
            Event::Start(Tag::Item) => {
                // Маркер пункта списка - до первого пробела.
                let mark = source[range.clone()].find(char::is_whitespace).unwrap_or(0);
                classes[range.start..range.start + mark].fill(Some(HighlightKind::Keyword));
                continue;
            }
            Event::Html(_) | Event::InlineHtml(_) => HighlightKind::Tag,
            Event::Rule => HighlightKind::Keyword,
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
pub(crate) enum BlockKind {
    /// Заголовок уровня 1-6.
    Heading(u8),
    Paragraph,
    /// Строки блока кода: переносятся как есть, без склейки.
    Code,
    /// Пункт списка: глубина вложенности и маркер (`•`, `3.`, `☐`, `☑`).
    Item(usize, String),
    Rule,
    /// Строка таблицы: ячейки через `CELL`; `true` - строка заголовка.
    Row(bool),
    /// Картинка; текст блока - её подпись (`alt`).
    Image(Box<Image>),
}

/// Картинка блока: адрес из разметки, ссылка вокруг неё и растр, если файл прочитан.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Image {
    pub(crate) src: String,
    pub(crate) link: Option<String>,
    pub(crate) raster: Option<ImageRaster>,
}

impl Image {
    /// Адрес в сети: по нему не ходим, щелчок по заглушке открывает его браузером.
    pub(crate) fn remote(&self) -> bool {
        ["http://", "https://"]
            .iter()
            .any(|web| self.src.starts_with(web))
    }
}

/// Растр картинки и её натуральный размер в точках; равны, только если растр тот же.
#[derive(Clone, Debug)]
pub struct ImageRaster {
    pub picture: Arc<Picture>,
    pub natural: (usize, usize),
}

impl PartialEq for ImageRaster {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.picture, &other.picture) && self.natural == other.natural
    }
}

/// Граница ячеек в тексте строки таблицы.
pub(crate) const CELL: &str = "\u{1f}";

/// Блок предпросмотра: вид, глубина цитаты и куски текста.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub(crate) kind: BlockKind,
    pub(crate) quoted: usize,
    pub(crate) runs: Vec<Run>,
}

/// Блоки текста `source` без растров картинок: описания кода в подсказках.
pub fn blocks(source: &str) -> Vec<Block> {
    blocks_with(source, &mut |_| None)
}

/// Блоки предпросмотра текста `source` по порядку; растр картинки по её адресу даёт `load`.
/// Картинка - отдельный блок: текст абзаца после неё идёт новым абзацем.
pub fn blocks_with(source: &str, load: &mut dyn FnMut(&str) -> Option<ImageRaster>) -> Vec<Block> {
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
            kind: BlockKind::Paragraph,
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
    let image = |current: &mut Option<Block>,
                 blocks: &mut Vec<Block>,
                 (src, link): (String, &Option<String>),
                 quoted,
                 load: &mut dyn FnMut(&str) -> Option<ImageRaster>| {
        let shown = load(&src);
        let link = link.clone();
        start(
            current,
            blocks,
            BlockKind::Image(Box::new(Image {
                src,
                link,
                raster: shown,
            })),
            quoted,
        );
        push(current, "", Style::default(), &None);
    };
    for event in Parser::new_ext(source, options()) {
        match event {
            Event::Start(Tag::Image { dest_url, .. }) => {
                let src = dest_url.into_string();
                image(&mut current, &mut blocks, (src, &url), quoted, load);
            }
            Event::End(TagEnd::Image) => {
                start(&mut current, &mut blocks, BlockKind::Paragraph, quoted);
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                start(&mut current, &mut blocks, BlockKind::Heading(level), quoted);
            }
            Event::Start(Tag::Paragraph) => {
                // Текст пункта списка идёт абзацем внутри пункта: он остаётся в пункте.
                let in_item = current.as_ref().is_some_and(|block| {
                    matches!(block.kind, BlockKind::Item(..)) && block.runs.is_empty()
                });
                if !in_item {
                    start(&mut current, &mut blocks, BlockKind::Paragraph, quoted);
                }
            }
            Event::Start(Tag::CodeBlock(_)) => {
                start(&mut current, &mut blocks, BlockKind::Code, quoted);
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
                start(
                    &mut current,
                    &mut blocks,
                    BlockKind::Item(depth, mark),
                    quoted,
                );
            }
            Event::TaskListMarker(done) => {
                if let Some(Block {
                    kind: BlockKind::Item(_, mark),
                    ..
                }) = &mut current
                {
                    *mark = if done { "☑" } else { "☐" }.to_owned();
                }
            }
            Event::Start(Tag::TableHead) => {
                start(&mut current, &mut blocks, BlockKind::Row(true), quoted);
                cells = 0;
            }
            Event::Start(Tag::TableRow) => {
                start(&mut current, &mut blocks, BlockKind::Row(false), quoted);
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
                start(&mut current, &mut blocks, BlockKind::Rule, quoted);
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
            Event::Html(text) | Event::InlineHtml(text) => {
                let found = html_images(&text);
                if found.is_empty() {
                    push(&mut current, &text, style, &url);
                }
                for (src, alt) in found {
                    image(&mut current, &mut blocks, (src, &url), quoted, load);
                    push(&mut current, &alt, Style::default(), &None);
                    start(&mut current, &mut blocks, BlockKind::Paragraph, quoted);
                }
            }
            _ => {}
        }
    }
    if let Some(block) = current.filter(|block| !block.runs.is_empty()) {
        blocks.push(block);
    }

    blocks
}

/// Адрес и подпись каждого `<img>` в куске HTML `html`.
fn html_images(html: &str) -> Vec<(String, String)> {
    let lower = html.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<img") {
        let start = from + at + "<img".len();
        let end = lower[start..]
            .find('>')
            .map_or(lower.len(), |end| start + end);
        let tag = &html[start..end];
        if let Some(src) = attribute(tag, "src") {
            found.push((src, attribute(tag, "alt").unwrap_or_default()));
        }
        from = end;
    }

    found
}

/// Значение атрибута `name` в тексте тега `tag`: в двойных, одинарных кавычках или без них.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let at = from + at;
        from = at + name.len();
        let alone = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = lower[from..].trim_start();
        if !alone || !rest.starts_with('=') {
            continue;
        }
        let value = tag[tag.len() - rest.len() + 1..].trim_start();
        let quote = (value.chars().next()).filter(|sign| matches!(sign, '"' | '\''));
        let value = &value[quote.map_or(0, char::len_utf8)..];
        let end = value
            .find(|sign: char| quote.map_or(sign.is_whitespace(), |quote| sign == quote))
            .unwrap_or(value.len());

        return Some(value[..end].to_owned());
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_is_colored_by_markup() {
        let text = "# Заголовок\n\nтекст `код` и **жирный**\n\n- пункт\n";
        let classes = classes(text.as_bytes());
        let at = |part: &str| classes[text.find(part).unwrap()];
        assert_eq!(at("Заголовок"), Some(HighlightKind::Function));
        assert_eq!(at("код"), Some(HighlightKind::String));
        assert_eq!(at("жирный"), Some(HighlightKind::Type));
        assert_eq!(at("- пункт"), Some(HighlightKind::Keyword));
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
                BlockKind::Heading(1),
                BlockKind::Paragraph,
                BlockKind::Item(0, "1.".into()),
                BlockKind::Item(0, "2.".into()),
                BlockKind::Item(0, "☑".into()),
                BlockKind::Code,
                BlockKind::Paragraph,
                BlockKind::Row(true),
                BlockKind::Row(false),
            ]
        );
        assert_eq!(blocks[1].runs[1].text, "курсив");
        assert!(blocks[1].runs[1].style.emphasis);
        assert_eq!(blocks[6].quoted, 1);
        let row: String = blocks[8].runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(row, format!("1{CELL}2"));
    }

    #[test]
    fn pictures_are_blocks_with_their_alt_link_and_raster() {
        let text = "до ![Схема](img/a.png) после\n\n[![b](i.svg)](https://x.org)\n\n\
                    <p><img width=\"20\" src='h.png' alt=\"Логотип\"></p>\n";
        let mut asked = Vec::new();
        let blocks = blocks_with(text, &mut |src| {
            asked.push(src.to_owned());
            None
        });
        assert_eq!(asked, ["img/a.png", "i.svg", "h.png"]);
        let alt = |block: &Block| {
            block
                .runs
                .iter()
                .map(|run| run.text.as_str())
                .collect::<String>()
        };
        let images: Vec<(&Image, String)> = (blocks.iter())
            .filter_map(|block| match &block.kind {
                BlockKind::Image(image) => Some((&**image, alt(block))),
                _ => None,
            })
            .collect();
        assert_eq!(images.len(), 3);
        assert_eq!(
            (images[0].0.link.as_deref(), images[0].1.as_str()),
            (None, "Схема")
        );
        assert_eq!(images[1].0.link.as_deref(), Some("https://x.org"));
        assert_eq!(
            (images[2].0.src.as_str(), images[2].1.as_str()),
            ("h.png", "Логотип")
        );
        // Текст абзаца вокруг картинки - отдельными абзацами.
        assert_eq!(alt(&blocks[0]), "до ");
        assert_eq!(alt(&blocks[2]), " после");
        assert_eq!(
            attribute("src=a.png alt=x", "src").as_deref(),
            Some("a.png")
        );
        assert_eq!(attribute(" data-src=\"b\"", "src"), None);
    }
}
