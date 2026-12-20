//! Предпросмотр Markdown справа от текста: документ на Onest по ДС, разложенный по измеренной
//! ширине слов; место под точкой, слово и абзац под ним, текст между двумя местами, ссылки.

mod lay;
mod select;

pub use select::Pointed;

use std::sync::Arc;

use super::Pen;
use crate::{
    draw::base::{
        Face, MarkdownSpot, Rect,
        viewers::markdown::{
            CODE_PAD, PAD_LEFT, PRE_RADIUS, QUOTE,
            image::{STAND_GAP, STAND_PAD, STAND_RADIUS},
        },
    },
    draw::{Area, Icon, Item, Size},
    markdown::{Block, Image, Kind, Style},
    theme::{BOLD, ITALIC, ROMAN},
};

/// Место предпросмотра под нажатием.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsideSpot {
    /// Текст или пусто: выделение.
    Text,
    /// Ссылка или картинка со ссылкой.
    Link,
    /// Граница между текстом и предпросмотром.
    Grip,
    /// Кнопка масштаба SVG.
    Zoom(crate::draw::base::ZoomButton),
    /// Картинка SVG: начало протяжки.
    Picture,
}

/// Кусок строки одного начертания и вида с левым краем от начала строки.
#[derive(Debug)]
struct TextRun {
    text: String,
    face: Face,
    style: Style,
    x: f32,
    /// Знак пункта: в текст документа не входит.
    mark: bool,
    /// Начало ячейки таблицы после первой: в скопированном тексте перед ним табуляция.
    cell: bool,
    url: Option<String>,
}

/// Строка документа: куски, левый край, верх от начала документа и высота в пикселях.
#[derive(Debug)]
struct Line {
    pieces: Vec<TextRun>,
    left: f32,
    top: f32,
    height: f32,
    /// Глубина цитаты: черты слева.
    quoted: usize,
    /// Блок строки и сколько символов его текста в строках выше.
    block: usize,
    start: usize,
    /// Что стоит в скопированном тексте перед строкой: пусто у переноса по ширине, `\n` у
    /// жёсткого переноса и следующего пункта, строки кода или таблицы, `\n\n` у нового блока.
    separator: &'static str,
}

/// Подложка под строками: блок кода, черта под строкой таблицы или линейка.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Plate {
    /// Блок кода на `inset` с кольцом.
    Pre,
    /// Строка таблицы: черта снизу, у шапки - заметнее.
    Row {
        head: bool,
    },
    Rule,
    /// Картинка блока с этим номером: растр или заглушка.
    Picture(usize),
    Stand(usize),
}

/// Документ, разложенный по ширине области.
#[derive(Debug, Default)]
pub struct Document {
    blocks: Arc<Vec<Block>>,
    lines: Vec<Line>,
    /// Подложки: вид, левый и правый край, верх и высота от начала документа.
    plates: Vec<(Plate, f32, f32, f32, f32)>,
    height: f32,
}

impl Pen<'_> {
    fn measured(&self, face: Face, text: &str) -> f32 {
        self.width(face, text)
    }

    fn line_of(&self, face: Face) -> f32 {
        self.look.scale.line(face) as f32
    }

    /// Предпросмотр по документу `document` в области `room`, сдвинутый на `shift` точек;
    /// выделенное между `chosen` - на подложке выделения.
    pub fn markdown(
        &mut self,
        room: (usize, usize),
        document: &Document,
        shift: f32,
        chosen: Option<(MarkdownSpot, MarkdownSpot)>,
    ) {
        let chosen = chosen.map(|(a, b)| (a.min(b), a.max(b)));
        let theme = self.look.theme;
        let scale = self.look.scale.ui;
        let (width, height) = room;
        self.out
            .fill((0.0, width as f32), 0, height, theme.background);
        let hair = scale.max(1.0);
        // Черта между текстом и предпросмотром.
        self.out.fill((0.0, hair), 0, height, theme.hair);
        let at = |top: f32| (top - shift).round() as i32;
        for &(plate, left, right, top, tall) in &document.plates {
            let (y, tall_px) = (at(top), tall.round() as usize);
            if y + tall_px as i32 <= 0 || y >= height as i32 {
                continue;
            }
            match plate {
                Plate::Pre => {
                    let radius = PRE_RADIUS * scale;
                    self.out
                        .round((left, right), (y, tall_px), radius, theme.hair);
                    let inner = (left + hair, right - hair);
                    let ring = hair as usize;
                    let rest = tall_px.saturating_sub(2 * ring);
                    let place = (y + ring as i32, rest);
                    self.out.round(inner, place, radius - hair, theme.inset);
                }
                Plate::Row { head } => {
                    let color = if head { theme.strong } else { theme.hair };
                    let below = y + tall_px as i32 - hair as i32;
                    self.out.fill((left, right), below, hair as usize, color);
                }
                Plate::Rule => {
                    let middle = y + tall_px as i32 / 2;
                    self.out
                        .fill((left, right), middle, hair as usize, theme.hair);
                }
                Plate::Picture(block) | Plate::Stand(block) => {
                    let rect = Rect {
                        left,
                        top: y,
                        width: right - left,
                        height: tall_px,
                    };
                    self.markdown_picture(&document.blocks[block], rect, height);
                }
            }
        }
        let above = |line: &Line| at(line.top) + line.height as i32 <= 0;
        let start = document.lines.partition_point(above);
        for line in &document.lines[start..] {
            let top = at(line.top);
            if top >= height as i32 {
                break;
            }
            for depth in 0..line.quoted {
                let bar = PAD_LEFT * scale + depth as f32 * QUOTE * scale;
                let tall = line.height.round() as usize;
                self.out
                    .fill((bar, bar + 2.0 * hair), top, tall, theme.hair);
            }
            let part = chosen.and_then(|chosen| line.part(chosen));
            let mut count = 0;
            for piece in &line.pieces {
                let laid = self.fonts.lay(piece.face, &piece.text, self.look.scale);
                let font_line = self.line_of(piece.face);
                let y = top + ((line.height - font_line) / 2.0).round() as i32;
                let mut x = line.left + piece.x;
                let style = piece.style;
                if piece.face == Face::ProseCode {
                    let pad = CODE_PAD * scale;
                    let (high, tall) =
                        (y + (2.0 * scale) as i32, (font_line - 4.0 * scale) as usize);
                    let fill = self.look.on_frame(0x0d);
                    let edges = (x, x + laid.width() + 2.0 * pad);
                    self.out.round(edges, (high, tall), 4.0 * scale, fill);
                    x += pad;
                }
                if !piece.mark {
                    let size = piece.text.chars().count();
                    if let Some((from, to)) = part
                        && from < count + size
                        && to > count
                    {
                        let stop = |at: usize| x + stop(laid.stops(), at);
                        let (left, right) = (stop(from.saturating_sub(count)), stop(to - count));
                        let tall = line.height.round() as usize;
                        self.out.fill((left, right), top, tall, theme.selection);
                    }
                    count += size;
                }
                let color = match () {
                    _ if style.link => theme.info,
                    _ if style.strike => theme.dim,
                    _ if piece.face == Face::TableHead => theme.muted,
                    _ => theme.text,
                };
                let slant = match () {
                    _ if style.emphasis => ITALIC,
                    _ if style.strong && piece.face == Face::Body => BOLD,
                    _ => ROMAN,
                };
                self.out.push(Item::Text {
                    line: Arc::clone(&laid),
                    at: (x, y),
                    color,
                    slant,
                    tint: None,
                });
                if style.link || style.strike {
                    let under = match style.link {
                        true => y + font_line as i32 - (4.0 * scale) as i32,
                        false => y + font_line as i32 / 2,
                    };
                    self.out
                        .fill((x, x + laid.width()), under, hair as usize, color);
                }
            }
        }
    }

    /// Картинка блока `block` в месте `rect` области высотой `height`: растр или заглушка со
    /// значком и подписью.
    fn markdown_picture(&mut self, block: &Block, rect: Rect, height: usize) {
        let Kind::Image(image) = &block.kind else {
            return;
        };
        let theme = self.look.theme;
        let scale = self.look.scale.ui;
        let right = rect.left + rect.width;
        match &image.shown {
            Some(shown) => self.out.push(Item::Shrunk {
                picture: Arc::clone(&shown.picture),
                size: (rect.width as usize, rect.height),
                at: (rect.left.round() as usize, i64::from(rect.top)),
            }),
            None => {
                let hair = scale.max(1.0);
                let place = (rect.top, rect.height);
                let rounded = (STAND_RADIUS * scale, hair);
                self.ringed(
                    (rect.left, right),
                    place,
                    rounded,
                    (theme.hair, theme.inset),
                );
                let x = rect.left + STAND_PAD * scale;
                let icon = (x, rect.top, rect.height);
                self.icon(Icon::Image, Size::S16, icon, theme.dim);
                let line = self.line_of(Face::Prose);
                let x = x + Size::S16.width(scale) + STAND_GAP * scale;
                let y = rect.top + ((rect.height as f32 - line) / 2.0).round() as i32;
                // Подпись шире места обрезается у правого поля заглушки.
                let inside = (right - STAND_PAD * scale).max(0.0) as usize;
                let caption = caption(block, image);
                let clip = Area {
                    left: 0,
                    top: 0,
                    width: inside,
                    height,
                };
                self.part(clip, |pen| {
                    pen.write(Face::Prose, &caption, (x, y), theme.muted);
                });
            }
        }
    }
}

/// Подпись заглушки: текст `alt`, без него - имя файла из адреса.
fn caption(block: &Block, image: &Image) -> String {
    let alt: String = block.runs.iter().map(|run| run.text.as_str()).collect();
    match alt.trim() {
        "" => (image.src.rsplit('/').next())
            .unwrap_or_default()
            .to_owned(),
        alt => alt.to_owned(),
    }
}

/// Граница символа `index` по границам `stops` разложенного куска; за концом - его конец.
fn stop(stops: &[f32], index: usize) -> f32 {
    stops
        .get(index)
        .or(stops.last())
        .copied()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        draw::base::tests::editor,
        draw::pen::tests::same_in,
        markdown::{ImageRaster, blocks, blocks_with},
        picture::Picture,
    };

    const EVERY: &str = "# Заголовок\n\n## Второй\n\nАбзац с **жирным**, *курсивом* и `кодом`, \
                         [ссылкой](https://example.org) и ~~зачёркнутым~~.\n\n\
                         - пункт\n  - вложенный\n1. первый\n2. второй\n\n- [x] сделано\n- [ ] нет\n\n\
                         ```rust\nfn main() {}\n```\n\n> цитата\n\n| a | **b** |\n|---|---|\n| 1 | 2 |\n\n\
                         ---\n\n### Третий\n\nконец\n";

    /// Документ по `text` рисуется точка в точку как `Painter::markdown` на прокрутке `top`
    /// текста и с выделением `chosen`.
    fn same_as_painter(text: &'static str, top: f64, chosen: Option<(MarkdownSpot, MarkdownSpot)>) {
        let size = (420, 300);
        let mut load = |src: &str| {
            let picture = Picture {
                width: 30,
                height: 20,
                pixels: vec![0x80ff_0000; 600],
                frames: Vec::new(),
            };
            (src == "a.png").then(|| ImageRaster {
                picture: Arc::new(picture),
                natural: (30, 20),
            })
        };
        let found = Arc::new(blocks_with(text, &mut load));
        let mut text_editor = editor("a.md", text);
        text_editor.apply(pepe_core::Command::Scroll(top));
        let rows = (text_editor.rows().saturating_sub(1)).max(1) as f32;
        let share = (top as f32 / rows).clamp(0.0, 1.0);
        same_in(
            size,
            |painter, canvas, ui| {
                painter.markdown(canvas, ui, (&text_editor, chosen), &found);
            },
            |pen| {
                let document = pen.markdown_layout(&found, size.0);
                let shift = document.shift(size.1, share);
                pen.markdown(size, &document, shift, chosen);
            },
        );
    }

    #[test]
    fn every_kind_of_block_is_drawn_as_by_the_painter() {
        same_as_painter(EVERY, 0.0, None);
        same_as_painter(EVERY, 9.0, None);
        let chosen = (
            MarkdownSpot {
                block: 0,
                offset: 3,
            },
            MarkdownSpot {
                block: 7,
                offset: 2,
            },
        );
        same_as_painter(EVERY, 0.0, Some(chosen));
        let pictures =
            "до\n\n![a](a.png)\n\n![Схема](missing.png)\n\n![](https://e.org/l.png)\n\nпосле\n";
        same_as_painter(pictures, 0.0, None);
    }

    #[test]
    fn spot_word_paragraph_and_text_follow_the_painter() {
        let text = "# Заголовок\n\nАбзац со [ссылкой](https://example.org) и словом.\n\n- пункт\n";
        let found = Arc::new(blocks(text));
        let (mut out, fonts) = (crate::draw::Display::default(), crate::draw::Fonts::new());
        let look = crate::draw::USUAL.clone();
        let pen = Pen {
            out: &mut out,
            look: &look,
            fonts: &fonts,
        };
        let document = pen.markdown_layout(&found, 600);
        let spot = document.spot((10_000.0, 50.0), 0.0, &pen).unwrap();
        assert_eq!(spot.block, 1);
        let word = document.word(MarkdownSpot {
            block: 1,
            offset: 22,
        });
        assert_eq!(document.text(word.0, word.1), "словом");
        let (from, to) = document.paragraph(spot);
        assert_eq!(document.text(from, to), "Абзац со ссылкой и словом.");
        let all = (
            MarkdownSpot::default(),
            MarkdownSpot {
                block: usize::MAX,
                offset: 0,
            },
        );
        assert_eq!(
            document.text(all.0, all.1),
            "Заголовок\n\nАбзац со ссылкой и словом.\n\nпункт"
        );
    }
}
