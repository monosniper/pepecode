//! Предпросмотр Markdown справа от текста: документ на Onest по дизайн-системе, разложенный по измеренной
//! ширине слов; место под точкой, слово и абзац под ним, текст между двумя местами, ссылки.

mod layout;
pub(crate) mod select;

pub use select::DocumentSpot;

use std::sync::Arc;

use super::Painter;
use crate::{
    draw::{
        Face, Icon, Item, PixelRect, Rect, Size,
        parts::{field::char_edge, markdown::select::MarkdownPosition},
    },
    markdown::{Block, BlockKind, Image, Style},
    theme::{BOLD, ITALIC, ROMAN},
};

/// Место предпросмотра под нажатием.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewSpot {
    /// Текст или пусто: выделение.
    Text,
    /// Ссылка или картинка со ссылкой.
    Link,
    /// Граница между текстом и предпросмотром.
    Grip,
    /// Кнопка масштаба SVG.
    Zoom(crate::draw::buttons::ZoomButton),
    /// Картинка SVG: начало перетаскивания.
    Picture,
}

/// Кусок строки одного начертания и вида с левым краем от начала строки.
#[derive(Debug)]
struct TextRun {
    text: String,
    face: Face,
    style: Style,
    x: f32,
    /// Маркер пункта: в текст документа не входит.
    is_list_marker: bool,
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
enum BlockDecoration {
    /// Блок кода на `inset` с кольцом.
    Pre,
    /// Строка таблицы: черта снизу, у шапки - заметнее.
    Row {
        head: bool,
    },
    Rule,
    /// Картинка блока с этим номером: растр или заглушка.
    Picture(usize),
    ImagePlaceholder(usize),
}

/// Документ, разложенный по ширине области.
#[derive(Debug, Default)]
pub struct Document {
    blocks: Arc<Vec<Block>>,
    lines: Vec<Line>,
    /// Подложки: вид, левый и правый край, верх и высота от начала документа.
    plates: Vec<(BlockDecoration, f32, f32, f32, f32)>,
    height: f32,
}

impl Painter<'_> {
    fn text_width(&self, face: Face, text: &str) -> f32 {
        self.width(face, text)
    }

    fn line_of(&self, face: Face) -> f32 {
        self.style.scale.line(face) as f32
    }

    /// Предпросмотр по документу `document` в области `room`, сдвинутый на `shift` точек;
    /// выделенное между `chosen` - на подложке выделения.
    pub fn markdown(
        &mut self,
        room: (usize, usize),
        document: &Document,
        shift: f32,
        chosen: Option<(MarkdownPosition, MarkdownPosition)>,
    ) {
        let chosen = chosen.map(|(a, b)| (a.min(b), a.max(b)));
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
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
                BlockDecoration::Pre => {
                    let radius = PRE_RADIUS * scale;
                    self.out
                        .round((left, right), (y, tall_px), radius, theme.hair);
                    let inner = (left + hair, right - hair);
                    let ring = hair as usize;
                    let rest = tall_px.saturating_sub(2 * ring);
                    let place = (y + ring as i32, rest);
                    self.out.round(inner, place, radius - hair, theme.inset);
                }
                BlockDecoration::Row { head } => {
                    let color = if head { theme.strong } else { theme.hair };
                    let below = y + tall_px as i32 - hair as i32;
                    self.out.fill((left, right), below, hair as usize, color);
                }
                BlockDecoration::Rule => {
                    let middle = y + tall_px as i32 / 2;
                    self.out
                        .fill((left, right), middle, hair as usize, theme.hair);
                }
                BlockDecoration::Picture(block) | BlockDecoration::ImagePlaceholder(block) => {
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
                let laid = self.fonts.lay(piece.face, &piece.text, self.style.scale);
                let font_line = self.line_of(piece.face);
                let y = top + ((line.height - font_line) / 2.0).round() as i32;
                let mut x = line.left + piece.x;
                let style = piece.style;
                if piece.face == Face::ProseCode {
                    let pad = CODE_PAD * scale;
                    let (high, tall) =
                        (y + (2.0 * scale) as i32, (font_line - 4.0 * scale) as usize);
                    let fill = self.style.on_chrome(0x0d);
                    let edges = (x, x + laid.width() + 2.0 * pad);
                    self.out.round(edges, (high, tall), 4.0 * scale, fill);
                    x += pad;
                }
                if !piece.is_list_marker {
                    let size = piece.text.chars().count();
                    if let Some((from, to)) = part
                        && from < count + size
                        && to > count
                    {
                        let stop = |at: usize| x + char_edge(laid.stops(), at);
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
                let font_style = match () {
                    _ if style.emphasis => ITALIC,
                    _ if style.strong && piece.face == Face::Body => BOLD,
                    _ => ROMAN,
                };
                self.out.push(Item::Text {
                    line: Arc::clone(&laid),
                    at: (x, y),
                    color,
                    font_style,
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
        let BlockKind::Image(image) = &block.kind else {
            return;
        };
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        let right = rect.left + rect.width;
        match &image.raster {
            Some(shown) => self.out.push(Item::ScaledPicture {
                picture: Arc::clone(&shown.picture),
                size: (rect.width as usize, rect.height),
                at: (rect.left.round() as usize, i64::from(rect.top)),
            }),
            None => {
                let hair = scale.max(1.0);
                let place = (rect.top, rect.height);
                let rounded = (PLACEHOLDER_RADIUS * scale, hair);
                self.bordered_rect(
                    (rect.left, right),
                    place,
                    rounded,
                    (theme.hair, theme.inset),
                );
                let x = rect.left + PLACEHOLDER_PAD * scale;
                let icon = (x, rect.top, rect.height);
                self.icon(Icon::Image, Size::S16, icon, theme.dim);
                let line = self.line_of(Face::Prose);
                let x = x + Size::S16.width(scale) + PLACEHOLDER_GAP * scale;
                let y = rect.top + ((rect.height as f32 - line) / 2.0).round() as i32;
                // Подпись шире места обрезается у правого поля заглушки.
                let inside = (right - PLACEHOLDER_PAD * scale).max(0.0) as usize;
                let caption = caption(block, image);
                let clip = PixelRect {
                    left: 0,
                    top: 0,
                    width: inside,
                    height,
                };
                self.part(clip, |painter| {
                    painter.write(Face::Prose, &caption, (x, y), theme.muted);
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

/// Поля документа (`.md`: 8 32 24 24), отступ пункта и цитаты, поля кода, ячейки и строки
/// таблицы, промежутки между блоками - при масштабе 1.
pub(crate) const PAD_TOP: f32 = 8.0;
pub(crate) const PAD_RIGHT: f32 = 32.0;
pub(crate) const PAD_BOTTOM: f32 = 24.0;
pub(crate) const PAD_LEFT: f32 = 24.0;
pub(crate) const ITEM: f32 = 24.0;
pub(crate) const QUOTE: f32 = 16.0;
pub(crate) const MARK_GAP: f32 = 6.0;
pub(crate) const CODE_PAD: f32 = 4.0;
pub(crate) const PRE_PAD: (f32, f32) = (12.0, 16.0);
pub(crate) const PRE_RADIUS: f32 = 10.0;
pub(crate) const CELL_PAD: f32 = 12.0;
pub(crate) const ROW: f32 = 30.0;
pub(crate) const RULE: f32 = 16.0;
pub(crate) const GAP: f32 = 12.0;
pub(crate) const ITEM_GAP: f32 = 4.0;
pub(crate) const AFTER_HEADING: f32 = 8.0;
pub(crate) const BEFORE_HEADING: f32 = 12.0;

/// Заглушка: высота, поля, промежуток после значка, радиус - при масштабе 1.
pub(crate) const PLACEHOLDER_SIZE: f32 = 36.0;
pub(crate) const PLACEHOLDER_PAD: f32 = 12.0;
pub(crate) const PLACEHOLDER_GAP: f32 = 8.0;
pub(crate) const PLACEHOLDER_RADIUS: f32 = 6.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::blocks;

    #[test]
    fn spot_word_paragraph_and_text_follow_the_painter() {
        let text = "# Заголовок\n\nАбзац со [ссылкой](https://example.org) и словом.\n\n- пункт\n";
        let found = Arc::new(blocks(text));
        let (mut out, fonts) = (crate::draw::DrawList::default(), crate::draw::Fonts::new());
        let style = crate::draw::DEFAULT_STYLE.clone();
        let painter = Painter {
            out: &mut out,
            style: &style,
            fonts: &fonts,
        };
        let document = painter.markdown_layout(&found, 600);
        let spot = document
            .position_at((10_000.0, 50.0), 0.0, &painter)
            .unwrap();
        assert_eq!(spot.block, 1);
        let word = document.word(MarkdownPosition {
            block: 1,
            offset: 22,
        });
        assert_eq!(document.text(word.0, word.1), "словом");
        let (from, to) = document.paragraph(spot);
        assert_eq!(document.text(from, to), "Абзац со ссылкой и словом.");
        let all = (
            MarkdownPosition::default(),
            MarkdownPosition {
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
