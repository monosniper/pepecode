//! Предпросмотр Markdown справа от текста: рисует документ, разложенный по измеренной ширине слов.
//! Раскладывает его `layout`, выделение, ссылки и место под точкой определяет `select`, а блоки шире
//! колонки описывает `wide`.

mod layout;
pub(crate) mod select;
mod wide;

pub use select::DocumentSpot;
pub use wide::WideBlock;

use std::sync::Arc;

use super::Painter;
use crate::{
    draw::{Face, Fit, Icon, Item, Label, Rect, Size, parts::markdown::select::MarkdownPosition},
    markdown::{Block, BlockKind, Image, Style, image_name},
    theme::{ITALIC, ROMAN},
};

/// Что в предпросмотре под нажатием.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewSpot {
    /// Текст или пустое место: здесь начинается выделение.
    Text,
    /// Ссылка или картинка со ссылкой.
    Link,
    /// Граница между текстом и предпросмотром.
    Grip,
    /// Кнопка масштаба SVG.
    Zoom(crate::draw::buttons::ZoomButton),
    /// Картинка SVG: за неё можно тянуть.
    Picture,
    /// Полоса прокрутки вбок у широкого блока, который начинается с блока с этим номером.
    Scrollbar(usize),
}

/// Кусок строки одного начертания и стиля; `x` - левый край его текста от начала строки.
#[derive(Debug)]
struct TextRun {
    text: String,
    face: Face,
    style: Style,
    x: f32,
    /// Это маркер пункта: в текст документа он не входит.
    is_list_marker: bool,
    /// Начинает ячейку таблицы, кроме первой: в скопированном тексте перед ним ставится табуляция.
    cell: bool,
    url: Option<String>,
}

/// Строка документа: куски, левый и правый край места под них, верх от начала документа и высота в
/// пикселях.
#[derive(Debug)]
struct Line {
    runs: Vec<TextRun>,
    left: f32,
    right: f32,
    top: f32,
    height: f32,
    /// Глубина цитаты: столько черт слева.
    quoted: usize,
    /// Блок строки и сколько символов его текста стоит в строках выше.
    block: usize,
    start: usize,
    /// Что ставится в скопированном тексте перед строкой: ничего, если это перенос по ширине; `\n`
    /// перед строкой после жёсткого переноса, следующим пунктом, строкой кода или таблицы; `\n\n`
    /// перед новым блоком.
    separator: &'static str,
}

/// Что рисуется под строками.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BlockDecoration {
    /// Подложка блока кода: цвет `inset`, обведённый линией.
    Pre,
    /// Черта под строкой таблицы; под шапкой она заметнее.
    Row {
        head: bool,
    },
    Rule,
    /// Картинка блока с этим номером, если она загружена, или заглушка вместо неё.
    Picture(usize),
    ImagePlaceholder(usize),
}

/// Документ, разложенный по ширине области.
#[derive(Debug, Default)]
pub struct Document {
    blocks: Arc<Vec<Block>>,
    lines: Vec<Line>,
    /// Подложки: вид, левый и правый край, верх и высота от начала документа.
    decorations: Vec<(BlockDecoration, f32, f32, f32, f32)>,
    /// Блоки шире колонки сверху вниз.
    wide_blocks: Vec<WideBlock>,
    height: f32,
}

impl Painter<'_> {
    fn text_width(&self, face: Face, text: &str) -> f32 {
        self.width(face, text)
    }

    fn line_of(&self, face: Face) -> f32 {
        self.style.scale.line(face) as f32
    }

    /// Рисует документ `document` в области размера `size`, прокрученный на `scroll_top` точек.
    /// Текст между местами `selection` стоит на подложке выделения.
    pub fn markdown(
        &mut self,
        size: (usize, usize),
        document: &Document,
        scroll_top: f32,
        selection: Option<(MarkdownPosition, MarkdownPosition)>,
    ) {
        let theme = self.style.theme;
        let (width, height) = size;
        self.out
            .fill((0.0, width as f32), 0, height, theme.background);
        let border = self.style.scale.ui.max(1.0);
        // Черта между текстом и предпросмотром.
        self.out.fill((0.0, border), 0, height, theme.hair);
        self.markdown_page(size, document, scroll_top, selection);
    }

    /// То же, что `markdown`, без черты и фона: документ занимает всю вкладку.
    pub fn markdown_page(
        &mut self,
        size: (usize, usize),
        document: &Document,
        scroll_top: f32,
        selection: Option<(MarkdownPosition, MarkdownPosition)>,
    ) {
        let selection = selection.map(|(a, b)| (a.min(b), a.max(b)));
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        let height = size.1;
        let border = scale.max(1.0);
        let y_at = |top: f32| (top - scroll_top).round() as i32;
        for &(decoration, left, right, top, block_height) in &document.decorations {
            let (y, pixel_height) = (y_at(top), block_height.round() as usize);
            if y + pixel_height as i32 <= 0 || y >= height as i32 {
                continue;
            }
            match decoration {
                BlockDecoration::Pre => {
                    let radius = PRE_RADIUS * scale;
                    self.out
                        .round((left, right), (y, pixel_height), radius, theme.hair);
                    let inner_edges = (left + border, right - border);
                    let border_px = border as usize;
                    let inner_height = pixel_height.saturating_sub(2 * border_px);
                    let inner_rows = (y + border_px as i32, inner_height);
                    self.out
                        .round(inner_edges, inner_rows, radius - border, theme.inset);
                }
                BlockDecoration::Row { head: is_header } => {
                    let color = if is_header { theme.strong } else { theme.hair };
                    let rule_top = y + pixel_height as i32 - border as i32;
                    self.out
                        .fill((left, right), rule_top, border as usize, color);
                }
                BlockDecoration::Rule => {
                    let rule_top = y + pixel_height as i32 / 2;
                    self.out
                        .fill((left, right), rule_top, border as usize, theme.hair);
                }
                BlockDecoration::Picture(block) | BlockDecoration::ImagePlaceholder(block) => {
                    let rect = Rect {
                        left,
                        top: y,
                        width: right - left,
                        height: pixel_height,
                    };
                    self.markdown_picture(&document.blocks[block], rect);
                }
            }
        }
        let is_above = |line: &Line| y_at(line.top) + line.height as i32 <= 0;
        let first_visible = document.lines.partition_point(is_above);
        for line in &document.lines[first_visible..] {
            let top = y_at(line.top);
            if top >= height as i32 {
                break;
            }
            for depth in 0..line.quoted {
                let bar_left = PAD_LEFT * scale + depth as f32 * QUOTE * scale;
                let line_height_px = line.height.round() as usize;
                self.out.fill(
                    (bar_left, bar_left + 2.0 * border),
                    top,
                    line_height_px,
                    theme.hair,
                );
            }
            match document.wide_block_of(line.block) {
                Some(wide_block) => {
                    let clip = wide_block.clip(height);
                    let left = line.left - wide_block.shift - clip.left as f32;
                    self.viewport(clip, |painter| {
                        let size = Some((clip.width, clip.height));
                        painter.markdown_line(line, (left, top), size, selection);
                    });
                }
                None => self.markdown_line(line, (line.left, top), None, selection),
            }
        }
    }

    /// Рисует куски строки `line` от точки `(line_left, top)`. `viewport` - размер окна прокрутки
    /// блока, если он сдвигается вбок.
    fn markdown_line(
        &mut self,
        line: &Line,
        (line_left, top): (f32, i32),
        viewport: Option<(usize, usize)>,
        selection: Option<(MarkdownPosition, MarkdownPosition)>,
    ) {
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        let border = scale.max(1.0);
        let selected = selection.and_then(|selection| line.selected_chars(selection));
        let mut char_count = 0;
        for run in &line.runs {
            let laid_run = self.fonts.lay(run.face, &run.text, self.style.scale);
            let line_height = self.line_of(run.face);
            let y = top + ((line.height - line_height) / 2.0).round() as i32;
            let x = line_left + run.x;
            let style = run.style;
            let is_code = run.face == Face::ProseCode;
            if is_code {
                let padding = self.run_padding(run.face);
                let (code_top, code_height) = (
                    y + (2.0 * scale) as i32,
                    (line_height - 4.0 * scale) as usize,
                );
                let fill = self.style.on_chrome(0x0d);
                let edges = (x - padding, x + laid_run.width() + padding);
                self.out
                    .round(edges, (code_top, code_height), 4.0 * scale, fill);
            }
            if !run.is_list_marker {
                let run_len = run.text.chars().count();
                if let Some((start, end)) = selected
                    && start < char_count + run_len
                    && end > char_count
                {
                    let line_height_px = line.height.round() as usize;
                    let range = (start.saturating_sub(char_count), end - char_count);
                    for (left, right) in laid_run.char_ranges(range.0, range.1) {
                        let edges = (x + left, x + right);
                        self.out.fill(edges, top, line_height_px, theme.selection);
                    }
                }
                char_count += run_len;
            }
            let color = match () {
                _ if style.link => theme.info,
                _ if style.strike => theme.dim,
                _ if run.face == Face::TableHead => theme.muted,
                _ => theme.text,
            };
            let font_style = match () {
                _ if style.emphasis => ITALIC,
                _ => ROMAN,
            };
            let label = match viewport {
                Some(size) => {
                    let baseline_shift = match is_code {
                        true => {
                            let baseline = self.fonts.baseline(Face::Prose, self.style.scale);

                            (baseline - laid_run.baseline()).round() as i32
                        }
                        false => 0,
                    };

                    Label::scrolled(&laid_run, (x, y + baseline_shift), size)
                }
                None => {
                    let line_right = line_left + line.right - line.left;
                    let frame = Rect {
                        left: x,
                        top: y,
                        width: line_right - x,
                        height: line_height as usize,
                    };
                    let (text, scale) = (run.text.trim_end(), self.style.scale);
                    match is_code {
                        // Строка у них одной высоты.
                        true => {
                            let faces = (run.face, Face::Prose);

                            self.fonts.code_in_text(faces, text, frame, scale)
                        }
                        false => (self.fonts).label(run.face, text, frame, Fit::CutEnd, scale),
                    }
                }
            };
            (self.out).text_runs(&label, |_| (color, font_style));
            if style.link || style.strike {
                let rule_top = match style.link {
                    true => y + line_height as i32 - (4.0 * scale) as i32,
                    false => y + line_height as i32 / 2,
                };
                self.out
                    .fill((x, x + laid_run.width()), rule_top, border as usize, color);
            }
        }
    }

    /// Рисует картинку блока `block` в месте `rect`. Если она не загружена,
    /// вместо неё рисуется заглушка со значком и подписью.
    fn markdown_picture(&mut self, block: &Block, rect: Rect) {
        let BlockKind::Image(image) = &block.kind else {
            return;
        };
        let theme = self.style.theme;
        let scale = self.style.scale.ui;
        let right = rect.left + rect.width;
        match &image.raster {
            Some(raster) => self.out.push(Item::ScaledPicture {
                picture: Arc::clone(&raster.picture),
                size: (rect.width as usize, rect.height),
                at: (rect.left.round() as usize, i64::from(rect.top)),
            }),
            None => {
                let border = scale.max(1.0);
                let rows = (rect.top, rect.height);
                let radius_and_border = (PLACEHOLDER_RADIUS * scale, border);
                self.bordered_rect(
                    (rect.left, right),
                    rows,
                    radius_and_border,
                    (theme.hair, theme.inset),
                );
                let icon_left = rect.left + PLACEHOLDER_PAD * scale;
                let icon_place = (icon_left, rect.top, rect.height);
                self.icon(Icon::Image, Size::S16, icon_place, theme.dim);
                let text_left = icon_left + Size::S16.width(scale) + PLACEHOLDER_GAP * scale;
                let text_right = right - PLACEHOLDER_PAD * scale;
                let caption = caption(block, image);
                let row = ((text_left, text_right), rect.top, rect.height);
                self.write_row((Face::Prose, &caption), row, Fit::CutEnd, theme.muted);
            }
        }
    }
}

/// Подпись заглушки: текст `alt`, а если его нет - имя файла из адреса.
fn caption(block: &Block, image: &Image) -> String {
    let alt: String = block.runs.iter().map(|run| run.text.as_str()).collect();
    match alt.trim() {
        "" => image_name(&image.src).to_owned(),
        alt => alt.to_owned(),
    }
}

/// Размеры документа при масштабе 1 (`.md`): поля 8 32 24 24, отступы пункта и цитаты, поля кода,
/// ячейки и строки таблицы, промежутки между блоками.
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

/// Размеры заглушки при масштабе 1: высота, поля, промежуток после значка, скругление.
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
        let document_blocks = Arc::new(blocks(text));
        let (mut out, fonts) = (crate::draw::DrawList::default(), crate::draw::Fonts::new());
        let style = crate::draw::DEFAULT_STYLE.clone();
        let painter = Painter {
            out: &mut out,
            style: &style,
            fonts: &fonts,
        };
        let document = painter.markdown_layout(&document_blocks, 600);
        let position = document
            .position_at((10_000.0, 50.0), 0.0, &painter)
            .unwrap();
        assert_eq!(position.block, 1);
        let word = document.word(MarkdownPosition {
            block: 1,
            offset: 22,
        });
        assert_eq!(document.text(word.0, word.1), "словом");
        let (start, end) = document.paragraph(position);
        assert_eq!(document.text(start, end), "Абзац со ссылкой и словом.");
        let full_selection = (
            MarkdownPosition::default(),
            MarkdownPosition {
                block: usize::MAX,
                offset: 0,
            },
        );
        assert_eq!(
            document.text(full_selection.0, full_selection.1),
            "Заголовок\n\nАбзац со ссылкой и словом.\n\nпункт"
        );
    }

    /// Код стоит на базовой линии текста, каким бы высоким ни был его шрифт: и в абзаце, и в таблице
    /// шире колонки, которая сдвигается вбок.
    #[test]
    fn inline_code_shares_the_baseline_of_the_text() {
        use crate::draw::fonts::code_font::tests::{TALL, fonts_with};

        let wide_cell = "слово ".repeat(30);
        let table = format!("| текст `код` | {wide_cell} |\n|---|---|\n| a | b |\n");
        let fonts_of_code = [crate::draw::Fonts::new(), fonts_with(TALL, false)];
        for (fonts, text) in fonts_of_code
            .iter()
            .flat_map(|fonts| ["текст `код`\n", &table].map(|text| (fonts, text)))
        {
            let mut out = crate::draw::DrawList::default();
            let mut painter = Painter {
                out: &mut out,
                style: &crate::draw::DEFAULT_STYLE,
                fonts,
            };
            let document = painter.markdown_layout(&Arc::new(blocks(text)), 400);
            painter.markdown_page((400, 200), &document, 0.0, None);
            let baseline = |text: &str| {
                let rows = out.items().iter().filter_map(|item| match item {
                    Item::Text(row) => Some(row),
                    _ => None,
                });
                let mut rows = rows.filter(|row| row.line().text().trim() == text);
                let row = rows.next().expect("надпись нарисована");

                row.at().1 as f32 + row.line().baseline()
            };
            let (code, prose) = (baseline("код"), baseline("текст"));
            assert!((code - prose).abs() <= 1.0, "{text}: {code}, {prose}");
        }
    }

    /// Жирное в ячейке таблицы раскладывается своим начертанием и занимает свою ширину.
    #[test]
    fn strong_cell_is_laid_by_its_own_face() {
        let (mut out, fonts) = (crate::draw::DrawList::default(), crate::draw::Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &crate::draw::DEFAULT_STYLE,
            fonts: &fonts,
        };
        let text = "| a | b |\n|---|---|\n| **жирное** | обычное |\n";
        let document = painter.markdown_layout(&Arc::new(blocks(text)), 600);
        let faces: Vec<Face> = document.lines[1].runs.iter().map(|run| run.face).collect();
        assert_eq!(faces, [Face::Strong, Face::Body]);
    }

    /// Две таблицы через пустую строку - два широких блока, а в скопированном тексте между ними
    /// пустая строка.
    #[test]
    fn neighbour_tables_are_laid_out_apart() {
        let wide_cell = "слово ".repeat(60);
        let text = format!(
            "| {wide_cell} | b |\n|---|---|\n| 1 | 2 |\n\n| c | d |\n|---|---|\n| 3 | 4 |\n"
        );
        let (mut out, fonts) = (crate::draw::DrawList::default(), crate::draw::Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &crate::draw::DEFAULT_STYLE,
            fonts: &fonts,
        };
        let document = painter.markdown_layout(&Arc::new(blocks(&text)), 600);
        assert_eq!(document.wide_blocks().len(), 1);
        assert!(document.wide_block_of(1).is_some() && document.wide_block_of(2).is_none());
        let second_column = |line: usize| document.lines[line].runs[1].x;
        assert!(second_column(2) < second_column(0));
        let end = MarkdownPosition {
            block: usize::MAX,
            offset: 0,
        };
        let copied = document.text(MarkdownPosition::default(), end);
        assert!(copied.contains("1\t2\n\nc\td"), "{copied:?}");
    }
}
