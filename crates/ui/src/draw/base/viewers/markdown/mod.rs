//! Предпросмотр Markdown справа от редактора: документ на Onest по ДС, разложенный по
//! измеренной ширине слов.

use std::{collections::HashMap, sync::Arc};

use pepe_core::Editor;

use crate::draw::base::{
    Font, LaidOutLines, Link, Painter, Rect, Target, Zone, draw_slanted,
    kit::{Area, Canvas, Role},
    shape_font,
};
use crate::{
    markdown::{Block, Kind, Style},
    theme::{BOLD, ITALIC, ROMAN},
};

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
/// Слов в кэше ширин, после которого он сбрасывается.
const WIDTHS: usize = 20_000;

/// Шрифты предпросмотра по токенам ДС.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Type {
    /// `ui-prose`: Onest 14/22.
    Prose,
    /// Жирное в тексте: Onest 14/22, 600.
    Strong,
    /// Код в строке: JetBrains Mono 12.
    Code,
    /// Блок кода: JetBrains Mono 12/18.
    Pre,
    /// `ui-title-l`, `ui-subheading`, третий уровень и ниже - `ui-dialog`.
    H1,
    H2,
    H3,
    /// Шапка таблицы: Onest 12/18, 560; ячейка: Onest 13/18.
    Head,
    Cell,
}

impl Type {
    fn font(self, scale: f32) -> Font {
        let (family, size, line, weight) = match self {
            Type::Prose => ("Onest", 14.0, 22.0, 400),
            Type::Strong => ("Onest", 14.0, 22.0, 600),
            Type::Code => ("JetBrains Mono", 12.0, 22.0, 400),
            Type::Pre => ("JetBrains Mono", 12.0, 18.0, 400),
            Type::H1 => ("Onest", 22.0, 28.0, 600),
            Type::H2 => ("Onest", 18.0, 26.0, 600),
            Type::H3 => ("Onest", 16.0, 22.0, 600),
            Type::Head => ("Onest", 12.0, 18.0, 560),
            Type::Cell => ("Onest", 13.0, 18.0, 400),
        };

        Font {
            family,
            size: size * scale,
            line: (line * scale).round(),
            weight,
        }
    }
}

pub(crate) mod image;
mod select;
mod table;

pub use select::MarkdownSpot;

/// Кусок строки одного шрифта и вида с левым краем от начала строки.
struct TextRun {
    text: String,
    kind: Type,
    style: Style,
    x: f32,
    /// Знак пункта: в текст документа не входит.
    mark: bool,
    /// Начало ячейки таблицы после первой: в скопированном тексте перед ним табуляция.
    cell: bool,
    url: Option<String>,
}

/// Строка документа: куски, левый край, верх от начала документа и высота в пикселях.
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
#[derive(Clone, Copy, PartialEq)]
enum BlockBackground {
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

/// Разложенный документ.
#[derive(Default)]
pub(crate) struct Document {
    /// Блоки, ширина и масштаб, по которым разложен документ: блоки держатся, чтобы их адрес
    /// не занял новый разбор.
    key: Option<(Arc<Vec<Block>>, usize, u32)>,
    lines: Vec<Line>,
    /// Подложки: вид, левый и правый край, верх и высота от начала документа.
    backgrounds: Vec<(BlockBackground, f32, f32, f32, f32)>,
    /// Куски строк, разложенные шейпером, когда строка впервые попала в окно.
    shaped: Vec<Option<Vec<LaidOutLines>>>,
    height: f32,
    /// Ширины слов по шрифту при масштабе `widths_scale`: живут между раскладками, правка
    /// документа меряет только новые слова.
    widths: HashMap<(Type, String), f32>,
    widths_scale: u32,
    pictures: image::ScaledImages,
    /// Прокрутка документа и левый верхний угол области в окне на последнем кадре.
    shift: f32,
    origin: (f64, f64),
}

impl Document {
    fn width(
        &mut self,
        fonts: &mut cosmic_text::FontSystem,
        kind: Type,
        text: &str,
        scale: f32,
    ) -> f32 {
        if self.widths_scale != scale.to_bits() || self.widths.len() > WIDTHS {
            self.widths.clear();
            self.widths_scale = scale.to_bits();
        }
        if let Some(width) = self.widths.get(&(kind, text.to_owned())) {
            return *width;
        }
        let width = shape_font(fonts, text, kind.font(scale)).width;
        self.widths.insert((kind, text.to_owned()), width);

        width
    }
}

impl Painter {
    /// Рисует предпросмотр Markdown файла `editor` по его блокам `found`, разобранным в фоне,
    /// в области `canvas`: прокручен вместе с текстом - доля прокрутки документа та же, что
    /// у редактора. Раскладка блоков по ширине повторяется, только когда сменились блоки,
    /// ширина или масштаб; шейпер раскладывает только строки, попавшие в окно. Выделенное
    /// между `chosen` - на подложке выделения; строки текста оставляют в карте кадра место
    /// выделения, ссылки - свои места.
    pub fn markdown(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (editor, chosen): (&Editor, Option<(MarkdownSpot, MarkdownSpot)>),
        found: &Arc<Vec<Block>>,
    ) {
        let chosen = chosen.map(|(a, b)| (a.min(b), a.max(b)));
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        let hair = scale.max(1.0);
        // Черта между текстом и предпросмотром.
        canvas.fill(0.0, hair, 0, height, theme.hair);
        let same = (self.document.key.as_ref()).is_some_and(|(blocks, known, size)| {
            Arc::ptr_eq(blocks, found) && *known == width && *size == scale.to_bits()
        });
        if !same {
            let mut document = std::mem::take(&mut self.document);
            lay_out_blocks(&mut document, &mut self.fonts, found, width as f32, scale);
            document.key = Some((Arc::clone(found), width, scale.to_bits()));
            document.shaped = (0..document.lines.len()).map(|_| None).collect();
            document.pictures.keep(found);
            self.document = document;
        }
        let Self {
            document,
            fonts,
            glyphs,
            icons,
            ..
        } = self;
        let view = height as f32;
        let rows = (editor.rows().saturating_sub(1)).max(1) as f32;
        let share = (editor.top() as f32 / rows).clamp(0.0, 1.0);
        let shift = share * (document.height - view).max(0.0);
        document.shift = shift;
        document.origin = (canvas.area.left as f64, canvas.area.top as f64);
        let at = |top: f32| (top - shift).round() as i32;
        let (mut texts, mut links) = (Vec::new(), Vec::new());
        for index in 0..document.backgrounds.len() {
            let (plate, left, right, top, tall) = document.backgrounds[index];
            let (y, tall_px) = (at(top), tall.round() as usize);
            if y + tall_px as i32 <= 0 || y >= height as i32 {
                continue;
            }
            match plate {
                BlockBackground::Pre => {
                    let radius = PRE_RADIUS * scale;
                    canvas.round((left, right), y, tall_px, radius, theme.hair);
                    let inner = (left + hair, right - hair);
                    let ring = hair as usize;
                    let rest = tall_px.saturating_sub(2 * ring);
                    canvas.round(inner, y + ring as i32, rest, radius - hair, theme.inset);
                }
                BlockBackground::Row { head } => {
                    let color = if head { theme.strong } else { theme.hair };
                    let below = y + tall_px as i32 - hair as i32;
                    canvas.fill(left, right, below, hair as usize, color);
                }
                BlockBackground::Rule => {
                    canvas.fill(
                        left,
                        right,
                        y + tall_px as i32 / 2,
                        hair as usize,
                        theme.hair,
                    );
                }
                BlockBackground::Picture(block) | BlockBackground::Stand(block) => {
                    let rect = Rect {
                        left,
                        top: y,
                        width: right - left,
                        height: tall_px,
                    };
                    let tools = (
                        &mut *fonts,
                        &mut *glyphs,
                        &mut *icons,
                        &mut document.pictures,
                    );
                    let goal = image::draw(canvas, tools, (&theme, scale), &found[block], rect);
                    if let Some(url) = goal {
                        links.push((left, right - left, y, tall, url));
                    }
                }
            }
        }
        let above = |line: &Line| at(line.top) + line.height as i32 <= 0;
        let start = document.lines.partition_point(above);
        for (line, shaped) in document.lines[start..]
            .iter()
            .zip(&mut document.shaped[start..])
        {
            let top = at(line.top);
            if top >= height as i32 {
                break;
            }
            for depth in 0..line.quoted {
                let bar = PAD_LEFT * scale + depth as f32 * QUOTE * scale;
                let tall = line.height.round() as usize;
                canvas.fill(bar, bar + 2.0 * hair, top, tall, theme.hair);
            }
            let shaped = shaped.get_or_insert_with(|| {
                (line.pieces.iter())
                    .map(|piece| shape_font(fonts, &piece.text, piece.kind.font(scale)))
                    .collect()
            });
            let part = chosen.and_then(|chosen| line.part(chosen));
            let (mut count, mut edges) = (0, None::<(f32, f32)>);
            for (piece, laid) in line.pieces.iter().zip(shaped.iter()) {
                let font = piece.kind.font(scale);
                let y = top + ((line.height - font.line) / 2.0).round() as i32;
                let mut x = line.left + piece.x;
                let style = piece.style;
                if piece.kind == Type::Code {
                    let pad = CODE_PAD * scale;
                    let (high, tall) =
                        (y + (2.0 * scale) as i32, (font.line - 4.0 * scale) as usize);
                    let fill = crate::draw::base::on_frame(&theme, 0x0d);
                    canvas.round(
                        (x, x + laid.width + 2.0 * pad),
                        high,
                        tall,
                        4.0 * scale,
                        fill,
                    );
                    x += pad;
                }
                if !piece.mark {
                    let size = piece.text.chars().count();
                    if let Some((from, to)) = part
                        && from < count + size
                        && to > count
                    {
                        let stop = |at: usize| x + select::stop(&laid.stops, at);
                        let (left, right) = (stop(from.saturating_sub(count)), stop(to - count));
                        let tall = line.height.round() as usize;
                        canvas.fill(left, right, top, tall, theme.selection);
                    }
                    count += size;
                    let (left, right) = edges.unwrap_or((x, x));
                    edges = Some((left.min(x), right.max(x + laid.width)));
                }
                if let Some(url) = &piece.url {
                    links.push((x, laid.width, top, line.height, url.clone()));
                }
                let color = match () {
                    _ if style.link => theme.info,
                    _ if style.strike => theme.dim,
                    _ if piece.kind == Type::Head => theme.muted,
                    _ => theme.text,
                };
                let slant = match () {
                    _ if style.emphasis => ITALIC,
                    _ if style.strong && piece.kind == Type::Cell => BOLD,
                    _ => ROMAN,
                };
                draw_slanted(canvas, (fonts, glyphs), laid, (x, y), (color, slant));
                if style.link || style.strike {
                    let under = match style.link {
                        true => y + font.line as i32 - (4.0 * scale) as i32,
                        false => y + font.line as i32 / 2,
                    };
                    canvas.fill(x, x + laid.width, under, hair as usize, color);
                }
            }
            if let Some((left, right)) = edges {
                texts.push((left, right - left, top, line.height));
            }
        }
        let rect = |left, width, top, tall: f32| Rect {
            left,
            top,
            width,
            height: tall.round() as usize,
        };
        for (left, width, top, tall) in texts {
            let target = Target::Zone(Zone::Aside);
            self.hit(canvas, rect(left, width, top, tall), target, Role::Text);
        }
        for (left, width, top, tall, url) in links {
            let target = Target::Link(self.links.len());
            self.hit(canvas, rect(left, width, top, tall), target, Role::Link);
            self.links.push(Link { url, doc: None });
        }
    }
}

/// Шрифт куска вида `style` в блоке вида `kind`.
fn type_of(kind: &Kind, style: Style) -> Type {
    match kind {
        Kind::Heading(1) => Type::H1,
        Kind::Heading(2) => Type::H2,
        Kind::Heading(_) => Type::H3,
        Kind::Code => Type::Pre,
        _ if style.code => Type::Code,
        Kind::Row(true) => Type::Head,
        Kind::Row(false) => Type::Cell,
        _ if style.strong => Type::Strong,
        _ => Type::Prose,
    }
}

/// Раскладывает блоки по строкам документа шириной `width` пикселей.
fn lay_out_blocks(
    document: &mut Document,
    fonts: &mut cosmic_text::FontSystem,
    blocks: &[Block],
    width: f32,
    scale: f32,
) {
    document.lines.clear();
    document.backgrounds.clear();
    let (left, right) = (PAD_LEFT * scale, width - PAD_RIGHT * scale);
    let mut top = PAD_TOP * scale;
    let mut index = 0;
    while index < blocks.len() {
        let block = &blocks[index];
        let quote = block.quoted as f32 * QUOTE * scale;
        let start = left + quote;
        if matches!(block.kind, Kind::Heading(_)) && index > 0 {
            top += BEFORE_HEADING * scale;
        }
        match &block.kind {
            Kind::Row(_) => {
                let rows = blocks[index..]
                    .iter()
                    .take_while(|block| matches!(block.kind, Kind::Row(_)))
                    .count();
                top = table::table(
                    document,
                    fonts,
                    (&blocks[index..index + rows], index),
                    (start, right),
                    top,
                    scale,
                );
                index += rows;
                top += GAP * scale;
                continue;
            }
            Kind::Code => {
                let (above, side) = (PRE_PAD.0 * scale, PRE_PAD.1 * scale);
                let font = Type::Pre.font(scale);
                let text: String = block.runs.iter().map(|run| run.text.as_str()).collect();
                let first = top;
                top += above;
                for code in text.trim_end_matches('\n').split('\n') {
                    document.lines.push(Line {
                        pieces: vec![TextRun {
                            text: code.to_owned(),
                            kind: Type::Pre,
                            style: Style::default(),
                            x: 0.0,
                            mark: false,
                            cell: false,
                            url: None,
                        }],
                        left: start + side,
                        top,
                        height: font.line,
                        quoted: block.quoted,
                        block: index,
                        start: 0,
                        separator: "\n",
                    });
                    top += font.line;
                }
                top += above;
                document
                    .backgrounds
                    .push((BlockBackground::Pre, start, right, first, top - first));
            }
            Kind::Image(image) => {
                let place = (block, index, &**image);
                top += image::lay_out_image(document, fonts, place, (start, right), top, scale);
            }
            Kind::Rule => {
                let tall = RULE * scale;
                document
                    .backgrounds
                    .push((BlockBackground::Rule, start, right, top, tall));
                top += tall;
            }
            kind => {
                let (indent, mark) = match kind {
                    Kind::Item(depth, mark) => ((*depth + 1) as f32 * ITEM * scale, Some(mark)),
                    _ => (0.0, None),
                };
                let line_left = start + indent;
                let room = (right - line_left).max(40.0 * scale);
                let height = type_of(kind, Style::default()).font(scale).line;
                let lines = wrap(document, fonts, block, room, scale);
                for (number, (mut pieces, joint)) in lines.into_iter().enumerate() {
                    // Знак пункта - перед первой строкой, в отступе пункта.
                    if let (0, Some(mark)) = (number, mark) {
                        let size = document.width(fonts, Type::Prose, mark, scale);
                        pieces.insert(
                            0,
                            TextRun {
                                text: mark.clone(),
                                kind: Type::Prose,
                                style: Style::default(),
                                x: -size - MARK_GAP * scale,
                                mark: true,
                                cell: false,
                                url: None,
                            },
                        );
                    }
                    document.lines.push(Line {
                        pieces,
                        left: line_left,
                        top,
                        height,
                        quoted: block.quoted,
                        block: index,
                        start: 0,
                        separator: joint,
                    });
                    top += height;
                }
            }
        }
        top += match &block.kind {
            Kind::Heading(1) => GAP,
            Kind::Heading(_) => AFTER_HEADING,
            Kind::Item(..)
                if matches!(
                    blocks.get(index + 1).map(|next| &next.kind),
                    Some(Kind::Item(..))
                ) =>
            {
                ITEM_GAP
            }
            _ => GAP,
        } * scale;
        index += 1;
    }
    document.height = top - GAP * scale + PAD_BOTTOM * scale;
    select::join(&mut document.lines, blocks);
}

/// Переносит куски блока по словам на строки не шире `room` пикселей; `\n` - жёсткий
/// перенос. Код в строке не рвётся. У строки - что стоит перед ней в скопированном тексте.
fn wrap(
    document: &mut Document,
    fonts: &mut cosmic_text::FontSystem,
    block: &Block,
    room: f32,
    scale: f32,
) -> Vec<(Vec<TextRun>, &'static str)> {
    let pad = 2.0 * CODE_PAD * scale;
    let mut lines: Vec<(Vec<TextRun>, &'static str)> = vec![(Vec::new(), "")];
    let mut x = 0.0;
    for run in &block.runs {
        let kind = type_of(&block.kind, run.style);
        for (part, piece) in run.text.split('\n').enumerate() {
            if part > 0 {
                lines.push((Vec::new(), "\n"));
                x = 0.0;
            }
            let words: Vec<&str> = match kind {
                Type::Code => vec![piece],
                _ => piece.split_inclusive(' ').collect(),
            };
            for word in words.into_iter().filter(|word| !word.is_empty()) {
                let extra = if kind == Type::Code { pad } else { 0.0 };
                let size = document.width(fonts, kind, word, scale) + extra;
                if x + size > room && x > 0.0 {
                    lines.push((Vec::new(), ""));
                    x = 0.0;
                }
                let line = &mut lines.last_mut().expect("строк всегда хотя бы одна").0;
                match line.last_mut() {
                    Some(last)
                        if last.kind == kind
                            && last.style == run.style
                            && last.url == run.url
                            && kind != Type::Code =>
                    {
                        last.text.push_str(word);
                    }
                    _ => line.push(TextRun {
                        text: word.to_owned(),
                        kind,
                        style: run.style,
                        x,
                        mark: false,
                        cell: false,
                        url: run.url.clone(),
                    }),
                }
                x += size;
            }
        }
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_block_is_drawn() {
        let text = "# Заголовок\n\n## Второй\n\nАбзац с **жирным**, *курсивом* и `кодом`.\n\n\
                    - пункт\n  - вложенный\n1. первый\n2. второй\n\n- [x] сделано\n- [ ] нет\n\n\
                    ```rust\nfn main() {}\n```\n\n> цитата\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n\
                    ---\n\nконец\n";
        let editor = crate::draw::base::tests::editor("preview.md", text);
        let mut painter = Painter::new();
        let mut pixels = vec![0; 600 * 400];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, 600);
        let found = Arc::new(crate::markdown::blocks(text));
        painter.markdown(&mut canvas, 1.0, (&editor, None), &found);
        // Та же ширина и те же блоки - без новой раскладки; новые блоки - новая.
        let laid = painter.document.shaped.as_ptr();
        painter.markdown(&mut canvas, 1.0, (&editor, None), &found);
        assert_eq!(painter.document.shaped.as_ptr(), laid);
        let again = Arc::new(crate::markdown::blocks(text));
        painter.markdown(&mut canvas, 1.0, (&editor, None), &again);
        let key = painter
            .document
            .key
            .as_ref()
            .map(|(blocks, ..)| Arc::clone(blocks));
        assert!(key.is_some_and(|blocks| Arc::ptr_eq(&blocks, &again)));
        // Заголовок первого уровня - строка 28, абзац - 22, строка таблицы - 30.
        let heights: Vec<f32> = painter
            .document
            .lines
            .iter()
            .map(|line| line.height)
            .collect();
        assert_eq!(heights[0], 28.0);
        assert!(heights.contains(&22.0) && heights.contains(&30.0));
        assert_eq!(
            painter
                .document
                .backgrounds
                .iter()
                .filter(|plate| plate.0 == BlockBackground::Pre)
                .count(),
            1
        );
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
    }

    #[test]
    fn words_wrap_by_measured_width_and_keep_their_style() {
        let mut document = Document::default();
        let mut painter = Painter::new();
        let fonts = &mut painter.fonts;
        let block = Block {
            kind: Kind::Paragraph,
            quoted: 0,
            runs: vec![
                crate::markdown::Run {
                    text: "раз два ".into(),
                    style: Style::default(),
                    url: None,
                },
                crate::markdown::Run {
                    text: "три".into(),
                    style: Style {
                        strong: true,
                        ..Style::default()
                    },
                    url: None,
                },
            ],
        };
        let wide = document.width(fonts, Type::Prose, "раз два ", 1.0);
        let lines = wrap(&mut document, fonts, &block, wide + 1.0, 1.0);
        let texts: Vec<Vec<&str>> = lines
            .iter()
            .map(|line| line.0.iter().map(|piece| piece.text.as_str()).collect())
            .collect();
        assert_eq!(texts, [vec!["раз два "], vec!["три"]]);
        assert_eq!(lines[1].0[0].kind, Type::Strong);
        // Узкие буквы Onest: "iii" уже "ШШШ", ширина не по числу знаков.
        let narrow = document.width(fonts, Type::Prose, "iii", 1.0);
        let broad = document.width(fonts, Type::Prose, "ШШШ", 1.0);
        assert!(narrow * 2.0 < broad);
    }

    #[test]
    fn table_wider_than_the_preview_is_cut_at_its_edge() {
        // Строка таблицы из ARCHITECTURE.md: код в строке ложится и у правого края
        // предпросмотра, и за ним.
        let text = "| Компонент | Роль |\n|---|---|\n| `softbuffer` | вывод кадра, отрисовка \
                    на процессоре; фичи `wayland`, `wayland-dlopen` |\n";
        let editor = crate::draw::base::tests::editor("table.md", text);
        let found = Arc::new(crate::markdown::blocks(text));
        let mut painter = Painter::new();
        for width in 100..500 {
            let mut pixels = vec![0; width * 80];
            let mut canvas = crate::draw::base::tests::whole(&mut pixels, width);
            painter.markdown(&mut canvas, 1.0, (&editor, None), &found);
        }
    }
}
