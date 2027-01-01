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

/// Ссылки разметки по порядку: текст и адрес.
pub fn links(source: &str) -> Vec<(String, String)> {
    let mut links = Vec::new();
    let mut open_link: Option<(String, String)> = None;
    for event in Parser::new_ext(source, options()) {
        match (event, &mut open_link) {
            (Event::Start(Tag::Link { dest_url, .. }), _) => {
                open_link = Some((String::new(), dest_url.into_string()));
            }
            (Event::Text(part) | Event::Code(part), Some((text, _))) => text.push_str(&part),
            (Event::End(TagEnd::Link), _) => links.extend(open_link.take()),
            _ => {}
        }
    }

    links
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
    /// Пункт списка: глубина вложенности и маркер (`•`, `3.`, `☐`, `☑`). У продолжения пункта
    /// после картинки маркер пуст.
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
        let has_scheme = |scheme: &str| {
            (self.src.get(..scheme.len())).is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        };

        has_scheme("http://") || has_scheme("https://")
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
    let is_row = |(index, block): &(usize, &Block)| match block.kind {
        BlockKind::Row(is_header) => !is_header || *index == 0,
        _ => false,
    };

    blocks.iter().enumerate().take_while(is_row).count()
}

/// Блоки текста `source` без растров картинок: так показываются описания в подсказках.
pub fn blocks(source: &str) -> Vec<Block> {
    blocks_with(source, &mut |_| None)
}

/// Чем продолжается блок вида `kind` после картинки внутри него.
fn kind_after_image(kind: Option<&BlockKind>) -> BlockKind {
    match kind {
        Some(BlockKind::Heading(level)) => BlockKind::Heading(*level),
        Some(BlockKind::Item(depth, _)) => BlockKind::Item(*depth, String::new()),
        _ => BlockKind::Paragraph,
    }
}

/// Имя файла в адресе картинки `src`: им подписана картинка без `alt`.
pub(crate) fn image_name(src: &str) -> &str {
    src.rsplit('/').next().unwrap_or_default()
}

/// Блоки предпросмотра текста `source` по порядку. Растр картинки по её адресу даёт `load`.
/// Картинка становится отдельным блоком, а текст после неё - новым блоком того же вида. В ячейке
/// таблицы вместо картинки стоит её подпись.
pub fn blocks_with(source: &str, load: &mut dyn FnMut(&str) -> Option<ImageRaster>) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut style = Style::default();
    // Выделение бывает внутри такого же выделения: стиль снимает последний закрытый тег.
    let (mut emphasis_depth, mut strong_depth, mut strike_depth) = (0_usize, 0_usize, 0_usize);
    let close = |depth: &mut usize| {
        *depth = depth.saturating_sub(1);

        *depth > 0
    };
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
        // Маркер пункта, начатого картинкой, стоит перед ней.
        if let Some(Block {
            kind: BlockKind::Item(_, marker),
            runs,
            ..
        }) = current
            && !marker.is_empty()
            && runs.is_empty()
        {
            push_text(current, "", Style::default(), &None);
        }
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
    // Пробел в начале блока остаётся только от картинки, стоявшей перед текстом.
    let starts_block = |current: &Option<Block>| {
        (current.as_ref())
            .is_some_and(|block| block.runs.is_empty() && block.kind != BlockKind::Code)
    };
    let is_row = |current: &Option<Block>| {
        matches!(
            current,
            Some(Block {
                kind: BlockKind::Row(_),
                ..
            })
        )
    };
    let mut after_image = BlockKind::Paragraph;
    // Имя картинки в ячейке, пока подписи у неё не нашлось.
    let mut cell_image: Option<String> = None;
    for event in Parser::new_ext(source, options()) {
        match event {
            Event::Start(Tag::Image { dest_url, .. }) if is_row(&current) => {
                cell_image = Some(image_name(&dest_url).to_owned());
            }
            Event::End(TagEnd::Image) if is_row(&current) => {
                if let Some(name) = cell_image.take() {
                    push_text(&mut current, &name, style, &link_url);
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let src = dest_url.into_string();
                after_image = kind_after_image(current.as_ref().map(|block| &block.kind));
                push_image(
                    &mut current,
                    &mut blocks,
                    (src, &link_url),
                    quote_depth,
                    load,
                );
            }
            Event::End(TagEnd::Image) => {
                start_block(&mut current, &mut blocks, after_image.clone(), quote_depth);
            }
            // Продолжение, которому нечего показать, не достаётся следующему блоку.
            Event::End(TagEnd::Heading(_) | TagEnd::Item)
                if current.as_ref().is_some_and(|block| block.runs.is_empty()) =>
            {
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
            Event::Start(Tag::Emphasis) => {
                (style.emphasis, emphasis_depth) = (true, emphasis_depth + 1);
            }
            Event::End(TagEnd::Emphasis) => style.emphasis = close(&mut emphasis_depth),
            Event::Start(Tag::Strong) => {
                (style.strong, strong_depth) = (true, strong_depth + 1);
            }
            Event::End(TagEnd::Strong) => style.strong = close(&mut strong_depth),
            Event::Start(Tag::Strikethrough) => {
                (style.strike, strike_depth) = (true, strike_depth + 1);
            }
            Event::End(TagEnd::Strikethrough) => style.strike = close(&mut strike_depth),
            Event::Start(Tag::Link { dest_url, .. }) => {
                style.link = true;
                link_url = Some(dest_url.into_string());
            }
            Event::End(TagEnd::Link) => (style.link, link_url) = (false, None),
            Event::Rule => {
                start_block(&mut current, &mut blocks, BlockKind::Rule, quote_depth);
                push_text(&mut current, "", Style::default(), &None);
            }
            Event::Text(text) => {
                cell_image = None;
                let text = match starts_block(&current) {
                    true => text.trim_start_matches(' '),
                    false => &text,
                };
                if !text.is_empty() {
                    push_text(&mut current, text, style, &link_url);
                }
            }
            Event::Code(text) => {
                cell_image = None;
                let code_style = Style {
                    code: true,
                    ..style
                };
                push_text(&mut current, &text, code_style, &link_url);
            }
            Event::SoftBreak | Event::HardBreak if starts_block(&current) => {}
            Event::SoftBreak => push_text(&mut current, " ", style, &link_url),
            Event::HardBreak => push_text(&mut current, "\n", style, &link_url),
            Event::Html(text) | Event::InlineHtml(text) => {
                let images = html_images(&text);
                if images.is_empty() {
                    push_text(&mut current, &text, style, &link_url);
                }
                for (src, alt) in images {
                    if is_row(&current) {
                        let label = if alt.is_empty() {
                            image_name(&src)
                        } else {
                            &alt
                        };
                        push_text(&mut current, label, style, &link_url);
                        continue;
                    }
                    let after_image = kind_after_image(current.as_ref().map(|block| &block.kind));
                    push_image(
                        &mut current,
                        &mut blocks,
                        (src, &link_url),
                        quote_depth,
                        load,
                    );
                    push_text(&mut current, &alt, Style::default(), &None);
                    start_block(&mut current, &mut blocks, after_image, quote_depth);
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

    /// Закрытое внутреннее выделение не снимает такого же внешнего.
    #[test]
    fn nested_marks_keep_the_style_of_the_outer_one() {
        let styled = |text: &str, is_styled: fn(&Style) -> bool| -> String {
            let blocks = blocks(text);
            let runs = blocks[0].runs.iter().filter(|run| is_styled(&run.style));

            runs.map(|run| run.text.as_str()).collect()
        };
        assert_eq!(
            styled("**важно: **слово** и дальше** нет", |it| it.strong),
            "важно: слово и дальше"
        );
        assert_eq!(
            styled("_раз *два* три_ нет", |it| it.emphasis),
            "раз два три"
        );
        assert_eq!(
            styled("~~раз ~два~ три~~ нет", |it| it.strike),
            "раз два три"
        );
    }

    #[test]
    fn pictures_are_blocks_with_their_alt_link_and_raster() {
        let text = "до ![Схема](img/a.png) после\n\n[![b](i.svg)](https://x.org)\n\n\
                    <p><img width=\"20\" src='h.png' alt=\"Логотип\"></p>\n";
        let picture = Arc::new(Picture {
            width: 1,
            height: 1,
            pixels: vec![0],
            frames: Vec::new(),
        });
        let natural = (1, 1);
        let raster = ImageRaster { picture, natural };
        let mut loaded_sources = Vec::new();
        let blocks = blocks_with(text, &mut |src| {
            loaded_sources.push(src.to_owned());

            (src == "i.svg").then(|| raster.clone())
        });
        assert_eq!(loaded_sources, ["img/a.png", "i.svg", "h.png"]);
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
        let rasters: Vec<_> = images.iter().map(|(image, _)| &image.raster).collect();
        assert_eq!(rasters, [&None, &Some(raster), &None]);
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
        assert_eq!(alt_text(&blocks[2]), "после");
        assert_eq!(
            attribute("src=a.png alt=x", "src").as_deref(),
            Some("a.png")
        );
        assert_eq!(attribute(" data-src=\"b\"", "src"), None);
    }

    /// Виды и тексты блоков.
    fn kinds_and_texts(source: &str) -> Vec<(BlockKind, String)> {
        let text = |block: &Block| block.runs.iter().map(|run| run.text.as_str()).collect();

        (blocks(source).iter())
            .map(|block| (block.kind.clone(), text(block)))
            .collect()
    }

    #[test]
    fn picture_in_a_table_cell_is_its_label() {
        let table = "| a | b | c |\n|---|---|---|\n\
                     | [![сборка](b.svg)](https://x.org) | ![](img/c.png) | <img src=\"d.png\"> |\n";
        let expected = [
            (BlockKind::Row(true), format!("a{CELL}b{CELL}c")),
            (
                BlockKind::Row(false),
                format!("сборка{CELL}c.png{CELL}d.png"),
            ),
        ];
        assert_eq!(kinds_and_texts(table), expected);
        let badge = &blocks(table)[1].runs[0];
        assert_eq!(badge.url.as_deref(), Some("https://x.org"));
    }

    #[test]
    fn block_goes_on_after_a_picture_in_it() {
        let is_image = |kind: &BlockKind| matches!(kind, BlockKind::Image(_));
        let item = |marker: &str| BlockKind::Item(0, marker.into());
        let list = kinds_and_texts("3. ![x](a.png) текст\n4. далее\n\nабзац\n");
        assert_eq!(list[0], (item("3."), String::new()));
        assert!(is_image(&list[1].0));
        assert_eq!(list[2], (item(""), "текст".into()));
        assert_eq!(list[3], (item("4."), "далее".into()));
        assert_eq!(list[4], (BlockKind::Paragraph, "абзац".into()));
        let list = kinds_and_texts("- ![x](a.png)\n\nабзац\n");
        assert_eq!(list.len(), 3);
        assert_eq!(list[2], (BlockKind::Paragraph, "абзац".into()));
        let heading = kinds_and_texts("## ![x](a.png) имя\n\n# <img src=\"b.png\">\n\n<b>\n");
        assert!(is_image(&heading[0].0));
        assert_eq!(heading[1], (BlockKind::Heading(2), "имя".into()));
        assert!(is_image(&heading[2].0));
        assert_eq!(heading[3].0, BlockKind::Paragraph);
    }

    #[test]
    fn neighbour_tables_are_counted_apart() {
        let table = "| a |\n|---|\n| 1 |\n";
        let blocks = blocks(&format!("{table}\n{table}"));
        assert_eq!((blocks.len(), table_len(&blocks)), (4, 2));
        assert_eq!(table_len(&blocks[2..]), 2);
    }

    #[test]
    fn scheme_of_a_remote_picture_ignores_case() {
        let is_remote = |src: &str| {
            let image = Image {
                src: src.into(),
                link: None,
                raster: None,
            };

            image.is_remote()
        };
        assert!(is_remote("HTTPS://x.org/a.png") && is_remote("http://x.org/a.png"));
        assert!(!is_remote("img/http://a.png") && !is_remote("ht"));
    }
}
