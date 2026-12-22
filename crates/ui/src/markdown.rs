//! Markdown: подсветка исходного текста и блоки для предпросмотра. Разбирает его pulldown-cmark:
//! CommonMark с таблицами, зачёркиванием и списками задач.

mod moved;

use std::sync::Arc;

pub use moved::moved_blocks;
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::{picture::Picture, syntax::HighlightKind};

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Класс цвета каждого байта исходного текста: у заголовков, выделения, кода, ссылок и цитат он
/// свой.
pub fn classes(text: &[u8]) -> Vec<Option<HighlightKind>> {
    let mut classes = vec![None; text.len()];
    let Ok(source) = std::str::from_utf8(text) else {
        return classes;
    };
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        let kind = match event {
            Event::Start(Tag::Heading { .. }) => HighlightKind::Function,
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => HighlightKind::Type,
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => HighlightKind::String,
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => HighlightKind::Property,
            Event::Start(Tag::BlockQuote(_)) => HighlightKind::Comment,
            Event::Start(Tag::Item) => {
                // Маркер пункта списка тянется до первого пробела.
                let marker_len = source[range.clone()].find(char::is_whitespace).unwrap_or(0);
                classes[range.start..range.start + marker_len].fill(Some(HighlightKind::Keyword));
                continue;
            }
            Event::Html(_) | Event::InlineHtml(_) => HighlightKind::Tag,
            Event::Rule => HighlightKind::Keyword,
            _ => continue,
        };
        classes[range].fill(Some(kind));
    }

    classes
}

/// Стиль куска текста в предпросмотре.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Style {
    pub(crate) strong: bool,
    pub(crate) emphasis: bool,
    pub(crate) code: bool,
    pub(crate) link: bool,
    pub(crate) strike: bool,
}

/// Кусок текста одного стиля; у ссылки есть её адрес.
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
    /// Блок кода: его строки остаются как есть и не склеиваются.
    Code,
    /// Пункт списка: глубина вложенности и маркер (`•`, `3.`, `☐`, `☑`).
    Item(usize, String),
    Rule,
    /// Строка таблицы, ячейки разделены `CELL`; `true` - строка заголовка.
    Row(bool),
    /// Картинка; текстом блока служит её подпись (`alt`).
    Image(Box<Image>),
}

/// Картинка блока: адрес из разметки, адрес ссылки вокруг неё и растр, если файл прочитан.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Image {
    pub(crate) src: String,
    pub(crate) link: Option<String>,
    pub(crate) raster: Option<ImageRaster>,
}

impl Image {
    /// Лежит ли картинка в сети. Такие картинки не загружаются: щелчок по заглушке открывает адрес
    /// в браузере.
    pub(crate) fn is_remote(&self) -> bool {
        ["http://", "https://"]
            .iter()
            .any(|scheme| self.src.starts_with(scheme))
    }
}

/// Растр картинки и её исходный размер в точках. Равны, только если это один и тот же растр.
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

/// Разделитель ячеек в тексте строки таблицы.
pub(crate) const CELL: &str = "\u{1f}";

/// Блок предпросмотра: вид, глубина цитаты и куски текста.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub(crate) kind: BlockKind,
    pub(crate) quoted: usize,
    pub(crate) runs: Vec<Run>,
}

/// Сколько первых блоков из `blocks` - строки одной таблицы.
pub(crate) fn table_len(blocks: &[Block]) -> usize {
    (blocks.iter())
        .take_while(|block| matches!(block.kind, BlockKind::Row(_)))
        .count()
}

/// Блоки текста `source` без растров картинок: так показываются описания в подсказках.
pub fn blocks(source: &str) -> Vec<Block> {
    blocks_with(source, &mut |_| None)
}

/// Блоки предпросмотра текста `source` по порядку. Растр картинки по её адресу даёт `load`.
/// Картинка становится отдельным блоком, а текст абзаца после неё - новым абзацем.
pub fn blocks_with(source: &str, load: &mut dyn FnMut(&str) -> Option<ImageRaster>) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut style = Style::default();
    let (mut quote_depth, mut list_numbers): (usize, Vec<Option<u64>>) = (0, Vec::new());
    let mut current: Option<Block> = None;
    let mut cell_count = 0;
    let start_block = |current: &mut Option<Block>, blocks: &mut Vec<Block>, kind, quote_depth| {
        if let Some(block) = current.take().filter(|block| !block.runs.is_empty()) {
            blocks.push(block);
        }
        *current = Some(Block {
            kind,
            quoted: quote_depth,
            runs: Vec::new(),
        });
    };
    let mut link_url: Option<String> = None;
    let push_text =
        |current: &mut Option<Block>, text: &str, style: Style, link_url: &Option<String>| {
            let block = current.get_or_insert_with(|| Block {
                kind: BlockKind::Paragraph,
                quoted: 0,
                runs: Vec::new(),
            });
            match block.runs.last_mut() {
                Some(run) if run.style == style && run.url == *link_url => run.text.push_str(text),
                _ => block.runs.push(Run {
                    text: text.to_owned(),
                    style,
                    url: link_url.clone(),
                }),
            }
        };
    let push_image = |current: &mut Option<Block>,
                      blocks: &mut Vec<Block>,
                      (src, link): (String, &Option<String>),
                      quote_depth,
                      load: &mut dyn FnMut(&str) -> Option<ImageRaster>| {
        let raster = load(&src);
        let link = link.clone();
        start_block(
            current,
            blocks,
            BlockKind::Image(Box::new(Image { src, link, raster })),
            quote_depth,
        );
        push_text(current, "", Style::default(), &None);
    };
    for event in Parser::new_ext(source, options()) {
        match event {
            Event::Start(Tag::Image { dest_url, .. }) => {
                let src = dest_url.into_string();
                push_image(
                    &mut current,
                    &mut blocks,
                    (src, &link_url),
                    quote_depth,
                    load,
                );
            }
            Event::End(TagEnd::Image) => {
                start_block(&mut current, &mut blocks, BlockKind::Paragraph, quote_depth);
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
                start_block(
                    &mut current,
                    &mut blocks,
                    BlockKind::Heading(level),
                    quote_depth,
                );
            }
            Event::Start(Tag::Paragraph) => {
                // Текст пункта списка разбор отдаёт абзацем внутри пункта. Нового блока для него не
                // нужно.
                let starts_item = current.as_ref().is_some_and(|block| {
                    matches!(block.kind, BlockKind::Item(..)) && block.runs.is_empty()
                });
                if !starts_item {
                    start_block(&mut current, &mut blocks, BlockKind::Paragraph, quote_depth);
                }
            }
            Event::Start(Tag::CodeBlock(_)) => {
                start_block(&mut current, &mut blocks, BlockKind::Code, quote_depth);
            }
            Event::Start(Tag::BlockQuote(_)) => quote_depth += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote_depth = quote_depth.saturating_sub(1),
            Event::Start(Tag::List(first_number)) => list_numbers.push(first_number),
            Event::End(TagEnd::List(_)) => {
                list_numbers.pop();
            }
            Event::Start(Tag::Item) => {
                let depth = list_numbers.len().saturating_sub(1);
                let marker = match list_numbers.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    _ => "•".to_owned(),
                };
                start_block(
                    &mut current,
                    &mut blocks,
                    BlockKind::Item(depth, marker),
                    quote_depth,
                );
            }
            Event::TaskListMarker(is_done) => {
                if let Some(Block {
                    kind: BlockKind::Item(_, marker),
                    ..
                }) = &mut current
                {
                    *marker = if is_done { "☑" } else { "☐" }.to_owned();
                }
            }
            Event::Start(Tag::TableHead) => {
                start_block(&mut current, &mut blocks, BlockKind::Row(true), quote_depth);
                cell_count = 0;
            }
            Event::Start(Tag::TableRow) => {
                start_block(
                    &mut current,
                    &mut blocks,
                    BlockKind::Row(false),
                    quote_depth,
                );
                cell_count = 0;
            }
            Event::Start(Tag::TableCell) => {
                if cell_count > 0 {
                    push_text(&mut current, CELL, Style::default(), &None);
                }
                cell_count += 1;
            }
            Event::Start(Tag::Emphasis) => style.emphasis = true,
            Event::End(TagEnd::Emphasis) => style.emphasis = false,
            Event::Start(Tag::Strong) => style.strong = true,
            Event::End(TagEnd::Strong) => style.strong = false,
            Event::Start(Tag::Strikethrough) => style.strike = true,
            Event::End(TagEnd::Strikethrough) => style.strike = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                style.link = true;
                link_url = Some(dest_url.into_string());
            }
            Event::End(TagEnd::Link) => (style.link, link_url) = (false, None),
            Event::Rule => {
                start_block(&mut current, &mut blocks, BlockKind::Rule, quote_depth);
                push_text(&mut current, "", Style::default(), &None);
            }
            Event::Text(text) => push_text(&mut current, &text, style, &link_url),
            Event::Code(text) => {
                let code_style = Style {
                    code: true,
                    ..style
                };
                push_text(&mut current, &text, code_style, &link_url);
            }
            Event::SoftBreak => push_text(&mut current, " ", style, &link_url),
            Event::HardBreak => push_text(&mut current, "\n", style, &link_url),
            Event::Html(text) | Event::InlineHtml(text) => {
                let images = html_images(&text);
                if images.is_empty() {
                    push_text(&mut current, &text, style, &link_url);
                }
                for (src, alt) in images {
                    push_image(
                        &mut current,
                        &mut blocks,
                        (src, &link_url),
                        quote_depth,
                        load,
                    );
                    push_text(&mut current, &alt, Style::default(), &None);
                    start_block(&mut current, &mut blocks, BlockKind::Paragraph, quote_depth);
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

/// Адрес и подпись каждого тега `<img>` в куске HTML `html`.
fn html_images(html: &str) -> Vec<(String, String)> {
    let lowercase = html.to_ascii_lowercase();
    let mut images = Vec::new();
    let mut search_start = 0;
    while let Some(tag_offset) = lowercase[search_start..].find("<img") {
        let start = search_start + tag_offset + "<img".len();
        let end = lowercase[start..]
            .find('>')
            .map_or(lowercase.len(), |end| start + end);
        let tag = &html[start..end];
        if let Some(src) = attribute(tag, "src") {
            images.push((src, attribute(tag, "alt").unwrap_or_default()));
        }
        search_start = end;
    }

    images
}

/// Значение атрибута `name` в тексте тега `tag`: оно бывает в двойных или одинарных кавычках или
/// без них.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lowercase = tag.to_ascii_lowercase();
    let mut search_start = 0;
    while let Some(offset) = lowercase[search_start..].find(name) {
        let name_start = search_start + offset;
        search_start = name_start + name.len();
        let is_separate =
            name_start == 0 || lowercase.as_bytes()[name_start - 1].is_ascii_whitespace();
        let after_name = lowercase[search_start..].trim_start();
        if !is_separate || !after_name.starts_with('=') {
            continue;
        }
        let value = tag[tag.len() - after_name.len() + 1..].trim_start();
        let quote = (value.chars().next()).filter(|ch| matches!(ch, '"' | '\''));
        let value = &value[quote.map_or(0, char::len_utf8)..];
        let end = value
            .find(|ch: char| quote.map_or(ch.is_whitespace(), |quote| ch == quote))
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
        let kind_of = |part: &str| classes[text.find(part).unwrap()];
        assert_eq!(kind_of("Заголовок"), Some(HighlightKind::Function));
        assert_eq!(kind_of("код"), Some(HighlightKind::String));
        assert_eq!(kind_of("жирный"), Some(HighlightKind::Type));
        assert_eq!(kind_of("- пункт"), Some(HighlightKind::Keyword));
        assert_eq!(kind_of("текст"), None);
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
        let mut loaded = Vec::new();
        let blocks = blocks_with(text, &mut |src| {
            loaded.push(src.to_owned());
            None
        });
        assert_eq!(loaded, ["img/a.png", "i.svg", "h.png"]);
        let alt_text = |block: &Block| {
            block
                .runs
                .iter()
                .map(|run| run.text.as_str())
                .collect::<String>()
        };
        let images: Vec<(&Image, String)> = (blocks.iter())
            .filter_map(|block| match &block.kind {
                BlockKind::Image(image) => Some((&**image, alt_text(block))),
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
        // Текст абзаца до и после картинки становится отдельными абзацами.
        assert_eq!(alt_text(&blocks[0]), "до ");
        assert_eq!(alt_text(&blocks[2]), " после");
        assert_eq!(
            attribute("src=a.png alt=x", "src").as_deref(),
            Some("a.png")
        );
        assert_eq!(attribute(" data-src=\"b\"", "src"), None);
    }
}
