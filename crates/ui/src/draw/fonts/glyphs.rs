//! Раскладывает строки в глифы - код по сетке ячеек, подписи полным шейпингом - и рисует их на
//! холсте.

use std::{
    borrow::Cow,
    collections::HashMap,
    hash::BuildHasherDefault,
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
};

use cosmic_text::{
    Attrs, AttrsList, CacheKey, CacheKeyFlags, Family, FontSystem, Hinting, LayoutGlyph,
    LayoutLine, ShapeLine, Shaping, SwashContent, Wrap, fontdb,
};
use pepe_core::{
    TAB_WIDTH,
    bidi::{Direction, PlacedGrapheme, mirrored, place, without_paragraph_breaks},
    cells,
};

use swash::{
    scale::{Render, ScaleContext, Source, StrikeWith, image::Image},
    zeno::{Angle, Format, Transform, Vector},
};

use crate::{
    draw::{
        BUILT_IN_CODE_FONT, Face, FontDatabase, Scale,
        canvas::{Canvas, blend},
        fonts::{
            code_font::CodeFace,
            face::Typeface,
            visual_order::{
                OrderedPlaces, VisualOrder, move_glyphs, order_of_glyphs, reorder_grid,
            },
        },
        placed::Fingerprint,
    },
    syntax::Span,
    theme::{BOLD, ITALIC, Theme},
};

const CODE_FONT: &[u8] = include_bytes!("../../../assets/JetBrainsMono.ttf");
const UI_FONT: &[u8] = include_bytes!("../../../assets/Onest.ttf");
/// Семейство шрифта интерфейса.
pub(super) const UI_FAMILY: &str = "Onest";

#[derive(Clone)]
pub(crate) struct LaidOutLine {
    pub(in crate::draw) glyphs: Vec<LayoutGlyph>,
    /// Расстояние от верха строки до базовой линии.
    pub(crate) baseline: f32,
    pub width: f32,
    /// Место курсора перед каждым символом и после последнего, в порядке символов строки. Слева
    /// направо это левые края символов и правый край последнего.
    pub(crate) char_edges: Arc<Vec<f32>>,
    /// `None` - символы стоят слева направо в своём порядке.
    pub(crate) visual_order: Option<VisualOrder>,
    pub(in crate::draw) ink: InkExtent,
    /// Есть ли лигатуры: рисунок такого глифа выходит далеко за его ячейку.
    has_ligatures: bool,
    /// Шрифты строки, у которых другого веса нет: их полужирное рисуется утолщением.
    pub(super) fixed_weight_fonts: Vec<fontdb::ID>,
    /// Текст, семейство, вес и высота строки: они нужны журналу нарисованного.
    #[cfg(any(test, feature = "drawn"))]
    drawn: (String, Arc<str>, u16, f32),
}

impl LaidOutLine {
    #[cfg(test)]
    pub(super) fn drawn_family(&self) -> Arc<str> {
        Arc::clone(&self.drawn.1)
    }

    /// Шрифт и номер каждого глифа.
    pub(in crate::draw) fn glyph_ids(&self) -> impl Iterator<Item = (fontdb::ID, u16)> {
        self.glyphs
            .iter()
            .map(|glyph| (glyph.font_id, glyph.glyph_id))
    }
}

/// Насколько рисунок глифов выходит за место строки: влево от начала и вправо от конца, вверх и вниз
/// от базовой линии.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::draw) struct InkExtent {
    pub(in crate::draw) left: f32,
    pub(in crate::draw) right: f32,
    pub(in crate::draw) ascent: f32,
    pub(in crate::draw) descent: f32,
}

/// Подъём и спуск самых высоких глифов в долях кегля: у встроенных шрифтов - из их таблицы `head`, у
/// шрифтов системы - с запасом.
const OWN_FONT_INK: (f32, f32) = (1.02, 0.305);
const SYSTEM_FONT_INK: (f32, f32) = (2.0, 1.0);
/// Сглаживание и округление места глифа, в пикселях.
const INK_MARGIN: f32 = 2.0;

impl InkExtent {
    /// Измеряет рисунок глифов `glyphs` строки шириной `width`.
    fn of(fonts: &FontSystem, glyphs: &[LayoutGlyph], width: f32) -> Self {
        let mut extent = InkExtent::default();
        let mut last_font = None;
        for glyph in glyphs {
            let (_, (ascent, descent)) = match last_font {
                Some(known @ (font_id, _)) if font_id == glyph.font_id => known,
                _ => {
                    let ink = match is_own_font(fonts, glyph.font_id) {
                        true => OWN_FONT_INK,
                        false => SYSTEM_FONT_INK,
                    };

                    *last_font.insert((glyph.font_id, ink))
                }
            };
            let size = glyph.font_size;
            let baseline_shift = glyph.y_offset * size - glyph.y;
            let side = size.max(glyph.w) + (glyph.x_offset * size).abs();
            extent.ascent = extent.ascent.max(ascent * size + baseline_shift);
            extent.descent = extent.descent.max(descent * size - baseline_shift);
            extent.left = extent.left.max(side - glyph.x);
            extent.right = extent.right.max(glyph.x + glyph.w + side - width);
        }

        InkExtent {
            left: extent.left + INK_MARGIN,
            right: extent.right + INK_MARGIN,
            ascent: extent.ascent + INK_MARGIN,
            descent: extent.descent + INK_MARGIN,
        }
    }
}

fn is_own_font(fonts: &FontSystem, font_id: fontdb::ID) -> bool {
    let face = fonts.db().face(font_id);

    face.is_some_and(|face| is_own_family(&face.families[0].0))
}

fn is_own_family(name: &str) -> bool {
    name == BUILT_IN_CODE_FONT || name == UI_FAMILY
}

/// Встроенные шрифты: JetBrains Mono и Onest.
pub(crate) fn own_fonts() -> FontSystem {
    let mut db = fontdb::Database::new();
    db.load_font_source(fontdb::Source::Binary(Arc::new(CODE_FONT)));
    db.load_font_source(fontdb::Source::Binary(Arc::new(UI_FONT)));

    FontSystem::new_with_locale_and_db("en-US".into(), db)
}

/// Ширина таба в ячейках и сколько ячеек от края таба до начала текста: в строке, разложенной не с
/// начала, до первого таба ближе, чем полная его ширина.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Tabs {
    pub(crate) width: usize,
    pub(crate) start_cell: usize,
}

/// Раскладывает строку начертанием `face` при масштабе `scale` и размере кода `code`; табы -
/// `tabs`. `direction` - направление строки, в которой есть письмо справа налево; `None` -
/// символы ставятся в своём порядке. Код пишется шрифтом `code_face`, с лигатурами при
/// `has_ligatures`.
pub(super) fn shape_at(
    fonts: &mut FontSystem,
    text: &str,
    (face, tabs, direction): (Face, Tabs, Option<Direction>),
    (code_face, has_ligatures): (&CodeFace, bool),
    scale: Scale,
) -> LaidOutLine {
    let (typeface, size, _, weight) = face.spec();
    let font = Font {
        code_face: (typeface == Typeface::Code).then_some(code_face),
        has_ligatures,
        size: size * scale.ui * face.zoom(scale.code),
        line: face.line_at(scale) as f32,
        weight: match typeface {
            Typeface::Code => code_face.weight.0,
            Typeface::Interface => weight,
        },
        tabs,
    };

    shape_font(fonts, text, font, direction)
}

/// Шрифт строки в пикселях: кегль, высота строки, вес - и табы.
#[derive(Clone, Copy)]
pub(super) struct Font<'a> {
    /// `None` - шрифт интерфейса.
    pub(super) code_face: Option<&'a CodeFace>,
    pub(super) has_ligatures: bool,
    pub(super) size: f32,
    pub(super) line: f32,
    pub(super) weight: u16,
    pub(super) tabs: Tabs,
}

/// Раскладывает строку шрифтом `font`. Onest раскладывается полным шейпингом: у вариативного шрифта
/// простой берёт ширины исходного начертания, без учёта веса. Моноширинные раскладываются простым,
/// а строки не из ASCII и
/// с табами - ещё и по сетке ячеек (`lay_on_grid`): табы простого шейпинга сбиваются от
/// округления. Лигатуры заменяют глифы на уже найденных местах (`CodeFace::ligate`); в строке с
/// письмом справа налево их нет.
pub(super) fn shape_font(
    fonts: &mut FontSystem,
    text: &str,
    font: Font,
    direction: Option<Direction>,
) -> LaidOutLine {
    let text = without_paragraph_breaks(text);
    let family = font.code_face.map_or(UI_FAMILY, |face| &face.family);
    let attrs = Attrs::new()
        .family(Family::Name(family))
        .weight(cosmic_text::Weight(font.weight));
    let attrs = AttrsList::new(&attrs);
    let is_monospace = font.code_face.is_some();
    let shaping = match is_monospace {
        true => Shaping::Basic,
        false => Shaping::Advanced,
    };
    let attrs = match is_monospace {
        true => attrs,
        false => with_emoji_font(fonts, &text, &attrs),
    };
    // Рисунок парных знаков справа налево отражён. Полный шейпинг отражает их сам.
    let shaped_text = match direction.filter(|_| is_monospace) {
        Some(direction) => with_mirrored_signs(&text, direction),
        None => Cow::Borrowed(&text[..]),
    };
    let line = shape_line(
        fonts,
        &shaped_text,
        &attrs,
        shaping,
        (font.size, font.tabs.width),
    );
    let is_on_grid = is_monospace && (!text.is_ascii() || text.contains('\t'));
    let (mut glyphs, char_edges, width, ascent_and_descent) = match is_on_grid {
        true => lay_on_grid(fonts, &text, &attrs, (font.size, font.tabs), line.glyphs),
        false => {
            let char_edges = char_edges(&text, &line.glyphs, line.w);
            let ascent_and_descent = (line.max_ascent, line.max_descent);

            (line.glyphs, char_edges, line.w, ascent_and_descent)
        }
    };
    let ligated_glyphs = (font.code_face)
        .filter(|_| font.has_ligatures && direction.is_none())
        .map(|face| face.ligate(&text, &glyphs));
    let has_ligatures = ligated_glyphs.as_ref().is_some_and(|ligated| {
        let glyph_id = |glyph: &LayoutGlyph| glyph.glyph_id;

        !ligated.iter().map(glyph_id).eq(glyphs.iter().map(glyph_id))
    });
    if let Some(ligated) = ligated_glyphs.filter(|_| has_ligatures) {
        glyphs = ligated;
    }
    let mut visual_order = None;
    let mut char_edges = Arc::new(char_edges);
    if let Some(direction) = direction {
        let (order, caret_edges) = match is_monospace {
            true => {
                let cell = shape_line(fonts, "0", &attrs, shaping, (font.size, font.tabs.width)).w;

                reorder_grid(&text, &mut glyphs, (cell, font.tabs.width), direction)
            }
            false => order_of_glyphs(&text, &glyphs, width, direction),
        };
        (visual_order, char_edges) = (Some(order), caret_edges);
    }
    // У таба нет глифа в шрифте, и вместо него нарисовалась бы заглушка.
    glyphs.retain(|glyph| text.as_bytes()[glyph.start] != b'\t');
    let fixed_weight_fonts = fixed_weight_fonts(fonts, &glyphs);

    LaidOutLine {
        ink: InkExtent::of(fonts, &glyphs, width),
        glyphs,
        baseline: (font.line + ascent_and_descent.0 - ascent_and_descent.1) / 2.0,
        width,
        char_edges,
        visual_order,
        has_ligatures,
        fixed_weight_fonts,
        #[cfg(any(test, feature = "drawn"))]
        drawn: (text.into_owned(), family.into(), font.weight, font.line),
    }
}

/// Шрифты глифов `glyphs`, в которых вес не меняется: основной или запасной, из которого взяты
/// знаки, каких в основном нет.
fn fixed_weight_fonts(fonts: &mut FontSystem, glyphs: &[LayoutGlyph]) -> Vec<fontdb::ID> {
    let mut last_font = None;
    let mut fixed_weight_fonts = Vec::new();
    for glyph in glyphs {
        if last_font.replace(glyph.font_id) == Some(glyph.font_id)
            || fixed_weight_fonts.contains(&glyph.font_id)
        {
            continue;
        }
        let font = fonts.get_font(glyph.font_id, fontdb::Weight::NORMAL);
        if font.is_some_and(|font| !has_weights(&font)) {
            fixed_weight_fonts.push(glyph.font_id);
        }
    }

    fixed_weight_fonts
}

/// Меняется ли в шрифте вес.
pub(super) fn has_weights(font: &cosmic_text::Font) -> bool {
    let variations = font.as_swash().variations();

    variations.find_by_tag(WEIGHT_AXIS).is_some()
}

/// Ось веса в изменяемых шрифтах.
const WEIGHT_AXIS: u32 = u32::from_be_bytes(*b"wght");

/// Раскладывает видимую в ячейках `cells` часть строки кода, места символов которой - `places`.
/// Глифы стоят на тех же местах, что и в разложенной целиком.
pub(super) fn shape_visible(
    fonts: &mut FontSystem,
    places: &OrderedPlaces,
    cells: &Range<usize>,
    code_face: &CodeFace,
    scale: Scale,
) -> LaidOutLine {
    let size = Face::Code.spec().1 * scale.ui * Face::Code.zoom(scale.code);
    let line_height = Face::Code.line_at(scale) as f32;
    let attrs = Attrs::new()
        .family(Family::Name(&code_face.family))
        .weight(code_face.weight);
    let attrs = AttrsList::new(&attrs);
    let (order, cell) = (&places.order, places.cell);
    let (placed_graphemes, tab_width) = (&order.placed_graphemes, order.tab_width);
    let zero_line = shape_line(fonts, "0", &attrs, Shaping::Basic, (size, tab_width));
    let mut glyphs = Vec::new();
    #[cfg(any(test, feature = "drawn"))]
    let mut drawn_text = String::new();
    for part in order.visible_parts(cells) {
        let end = placed_graphemes
            .get(part.end)
            .map(|next| next.byte as usize);
        let part = &placed_graphemes[part];
        let start = part[0].byte as usize;
        let text = without_paragraph_breaks(&order.text[start..end.unwrap_or(order.text.len())]);
        let shown_text = mirror_signs(&text, part);
        let simple = shape_line(
            fonts,
            &shown_text,
            &attrs,
            Shaping::Basic,
            (size, tab_width),
        );
        let start_cell = part[0].cell as usize;
        let tabs = Tabs {
            width: tab_width,
            start_cell,
        };
        let (part_glyphs, ..) = lay_on_grid(fonts, &text, &attrs, (size, tabs), simple.glyphs);
        // У таба нет глифа в шрифте, и вместо него нарисовалась бы заглушка.
        let visible_glyphs = (part_glyphs.into_iter())
            .filter(|glyph| text.as_bytes()[glyph.start] != b'\t')
            .map(|glyph| LayoutGlyph {
                start: glyph.start + start,
                end: glyph.end + start,
                x: glyph.x + start_cell as f32 * cell,
                ..glyph
            });
        let first = glyphs.len();
        glyphs.extend(visible_glyphs);
        move_glyphs(&mut glyphs[first..], placed_graphemes, cell);
        #[cfg(any(test, feature = "drawn"))]
        drawn_text.push_str(&text);
    }
    let width = placed_graphemes
        .last()
        .map_or(0, |last| last.cell + last.width) as f32
        * cell;
    let fixed_weight_fonts = fixed_weight_fonts(fonts, &glyphs);

    LaidOutLine {
        ink: InkExtent::of(fonts, &glyphs, width),
        glyphs,
        baseline: (line_height + zero_line.max_ascent - zero_line.max_descent) / 2.0,
        width,
        char_edges: Arc::clone(&places.caret_edges),
        visual_order: Some(places.visual_order.clone()),
        has_ligatures: false,
        fixed_weight_fonts,
        #[cfg(any(test, feature = "drawn"))]
        drawn: (
            drawn_text,
            Arc::clone(&code_face.family),
            code_face.weight.0,
            line_height,
        ),
    }
}

/// Строка, в которой парные знаки внутри письма справа налево заменены отражёнными.
fn with_mirrored_signs(text: &str, direction: Direction) -> Cow<'_, str> {
    if !text.chars().any(|ch| mirrored(ch) != ch) {
        return text.into();
    }

    mirror_signs(text, &place(text, TAB_WIDTH, direction))
}

/// Текст графем `placed_graphemes`, в котором парные знаки внутри письма справа налево заменены отражёнными.
fn mirror_signs<'a>(text: &'a str, placed_graphemes: &[PlacedGrapheme]) -> Cow<'a, str> {
    if !text.chars().any(|ch| mirrored(ch) != ch) {
        return text.into();
    }
    let is_right_to_left = placed_graphemes
        .iter()
        .flat_map(|grapheme| (grapheme.column..grapheme.next).map(|_| grapheme.is_right_to_left));

    (text.chars().zip(is_right_to_left))
        .map(|(ch, is_right_to_left)| if is_right_to_left { mirrored(ch) } else { ch })
        .collect::<String>()
        .into()
}

/// Семейство цветных эмодзи, если такой шрифт есть.
fn emoji_family(fonts: &FontSystem) -> Option<String> {
    let names = fonts.db().faces().flat_map(|face| &face.families);

    (names.map(|(name, _)| name))
        .find(|name| {
            name.ends_with("Color Emoji") || *name == "Segoe UI Emoji" || *name == "Twemoji"
        })
        .cloned()
}

/// Начертание `attrs` для строки `text`, в которой эмодзи берутся из цветного шрифта. Без этого
/// запасным оказался бы любой шрифт, где есть их чёрно-белый рисунок.
fn with_emoji_font(fonts: &FontSystem, text: &str, base: &AttrsList) -> AttrsList {
    let mut attrs = AttrsList::new(&base.defaults());
    if text.is_ascii() {
        return attrs;
    }
    let mut emoji = cells::graphemes(text, 0, TAB_WIDTH)
        .filter(|grapheme| cells::is_emoji(grapheme.text))
        .peekable();
    let family = emoji.peek().and_then(|_| emoji_family(fonts));
    if let Some(family) = family {
        let emoji_attrs = base.defaults().family(Family::Name(&family));
        for grapheme in emoji {
            let bytes = grapheme.byte..grapheme.byte + grapheme.text.len();
            attrs.add_span(bytes, &emoji_attrs);
        }
    }

    attrs
}

/// Раскладывает строку `text` в один ряд.
fn shape_line(
    fonts: &mut FontSystem,
    text: &str,
    attrs: &AttrsList,
    shaping: Shaping,
    (size, tab_width): (f32, usize),
) -> LayoutLine {
    ShapeLine::new(fonts, text, attrs, shaping, tab_width as u16)
        .layout(size, None, Wrap::None, None, None, Hinting::Disabled)
        .swap_remove(0)
}

/// Левые края символов `text` и правый край последнего по глифам `glyphs`. Символ внутри кластера
/// (эмодзи из нескольких символов, лигатуры) получает край кластера.
fn char_edges(text: &str, glyphs: &[LayoutGlyph], width: f32) -> Vec<f32> {
    let edges: Vec<f32> = match glyphs.len() == text.chars().count() {
        true => glyphs.iter().map(|glyph| glyph.x).collect(),
        false => (text.char_indices())
            .scan(0.0, |last_left, (byte, _)| {
                let cluster = glyphs
                    .iter()
                    .find(|glyph| (glyph.start..glyph.end).contains(&byte));
                *last_left = cluster.map_or(*last_left, |glyph| glyph.x);

                Some(*last_left)
            })
            .collect(),
    };

    [edges, vec![width]].concat()
}

/// Разложенное по сетке: глифы, края символов, ширина строки, подъём и спуск.
type Grid = (Vec<LayoutGlyph>, Vec<f32>, f32, (f32, f32));

/// Раскладывает по сетке ячеек (`cells`) моноширинную строку, в которой есть символы не из ASCII.
/// Глиф шрифта кода встаёт в свою ячейку. Графема, которой нет в шрифте кода или которая занимает
/// не одну ячейку (эмодзи, CJK, символ с ударением), раскладывается полным шейпингом с запасными
/// шрифтами и встаёт посередине своих ячеек. Остальная строка от неё не сдвигается. `simple_glyphs`
/// - глифы строки после простого шейпинга.
fn lay_on_grid(
    fonts: &mut FontSystem,
    text: &str,
    attrs: &AttrsList,
    (size, tabs): (f32, Tabs),
    mut simple_glyphs: Vec<LayoutGlyph>,
) -> Grid {
    let zero_line = shape_line(fonts, "0", attrs, Shaping::Basic, (size, tabs.width));
    let (cell, code_font) = (zero_line.glyphs.first())
        .map_or((zero_line.w, None), |glyph| (glyph.w, Some(glyph.font_id)));
    simple_glyphs.sort_by_key(|glyph| glyph.start);
    let mut simple_glyphs = simple_glyphs.into_iter().peekable();
    let (mut glyphs, mut char_edges, mut complex_run) = (Vec::new(), Vec::new(), Vec::new());
    let mut end_cell = tabs.start_cell;
    let left_of = |cell_index: usize| (cell_index - tabs.start_cell) as f32 * cell;
    for grapheme in cells::graphemes(text, tabs.start_cell, tabs.width) {
        let grapheme_end = grapheme.byte + grapheme.text.len();
        let grapheme_glyphs: Vec<LayoutGlyph> =
            std::iter::from_fn(|| simple_glyphs.next_if(|glyph| glyph.start < grapheme_end))
                .collect();
        let left = left_of(grapheme.cell);
        char_edges.extend(std::iter::repeat_n(left, grapheme.next() - grapheme.column));
        end_cell = grapheme.end;
        let is_single_cell = match &grapheme_glyphs[..] {
            [glyph] => {
                grapheme.end - grapheme.cell == 1
                    && grapheme.text.chars().nth(1).is_none()
                    && glyph.glyph_id != 0
                    && Some(glyph.font_id) == code_font
            }
            _ => false,
        };
        if is_single_cell || grapheme.text == "\t" {
            push_centered(
                fonts,
                (text, attrs, size, &left_of),
                &complex_run,
                &mut glyphs,
            );
            complex_run.clear();
        }
        match (is_single_cell, grapheme_glyphs.into_iter().next()) {
            (true, Some(mut glyph)) => {
                glyph.x = left;
                glyphs.push(glyph);
            }
            _ if grapheme.text == "\t" => {}
            _ => complex_run.push(grapheme),
        }
    }
    push_centered(
        fonts,
        (text, attrs, size, &left_of),
        &complex_run,
        &mut glyphs,
    );
    char_edges.push(left_of(end_cell));

    (
        glyphs,
        char_edges,
        left_of(end_cell),
        (zero_line.max_ascent, zero_line.max_descent),
    )
}

/// Раскладывает подряд идущие графемы `graphemes` строки `text` полным шейпингом и ставит глифы
/// каждой посередине её ячеек; `left_of` - левый край ячейки.
fn push_centered(
    fonts: &mut FontSystem,
    (text, attrs, size, left_of): (&str, &AttrsList, f32, &dyn Fn(usize) -> f32),
    graphemes: &[cells::Grapheme],
    out: &mut Vec<LayoutGlyph>,
) {
    let (Some(first), Some(last)) = (graphemes.first(), graphemes.last()) else {
        return;
    };
    let run_start = first.byte;
    let run_text = &text[run_start..last.byte + last.text.len()];
    let attrs = with_emoji_font(fonts, run_text, attrs);
    let mut shaped_glyphs = shape_line(
        fonts,
        run_text,
        &attrs,
        Shaping::Advanced,
        (size, TAB_WIDTH),
    )
    .glyphs;
    shaped_glyphs.sort_by_key(|glyph| glyph.start);
    let mut shaped_glyphs = shaped_glyphs.into_iter().peekable();
    for (index, grapheme) in graphemes.iter().enumerate() {
        let grapheme_end = grapheme.byte - run_start + grapheme.text.len();
        let mut grapheme_glyphs: Vec<LayoutGlyph> =
            std::iter::from_fn(|| shaped_glyphs.next_if(|glyph| glyph.start < grapheme_end))
                .collect();
        let left = grapheme_glyphs
            .iter()
            .map(|glyph| glyph.x)
            .fold(f32::INFINITY, f32::min);
        let right = grapheme_glyphs
            .iter()
            .map(|glyph| glyph.x + glyph.w)
            .fold(f32::NEG_INFINITY, f32::max);
        // Лигатура из нескольких графем занимает ячейки каждой.
        let glyphs_end = grapheme_glyphs.iter().map(|glyph| glyph.end).max();
        let covered = (graphemes[index..].iter())
            .take_while(|it| Some(it.byte - run_start) < glyphs_end)
            .last();
        let end_cell = covered.map_or(grapheme.end, |last| last.end);
        let cells_width = left_of(end_cell) - left_of(grapheme.cell);
        let offset = left_of(grapheme.cell) + (cells_width - (right - left)) / 2.0 - left;
        for glyph in &mut grapheme_glyphs {
            glyph.x += offset;
            (glyph.start, glyph.end) = (glyph.start + run_start, glyph.end + run_start);
        }
        out.extend(grapheme_glyphs);
    }
}

/// Добавляет шрифты системы `system` запасными. Одноимённые встроенным пропускаются.
pub(crate) fn add_system(fonts: &mut FontSystem, system: &FontDatabase) {
    let database = fonts.db_mut();
    for face in system.faces() {
        let is_built_in = (face.families.iter()).any(|(name, _)| is_own_family(name));
        if !is_built_in {
            database.push_face_info(face.clone());
        }
    }
}

/// Система шрифтов, общая у потоков растра: она нужна только глифу, которого ещё нет в кэше.
pub(crate) type SharedFonts<'a> = Mutex<&'a mut FontSystem>;

/// Сколько байтов занимают растры глифов в кэше одного потока. Когда их больше, кэш набирается
/// заново: в нём остались глифы прежних масштабов и текстов.
const MAX_GLYPH_BYTES: usize = 16 << 20;
/// Во сколько байтов обходится сама запись кэша: у пробела растра нет.
const GLYPH_ENTRY_BYTES: usize = size_of::<(CacheKey, Option<Image>)>();

/// Растры глифов.
pub(crate) struct GlyphCache {
    /// Готовые растры; `None` - рисовать нечего.
    images: HashMap<CacheKey, Option<Image>, BuildHasherDefault<Fingerprint>>,
    context: ScaleContext,
    /// Сколько байтов занято растрами.
    used_bytes: usize,
}

impl Default for GlyphCache {
    fn default() -> Self {
        GlyphCache {
            images: HashMap::default(),
            context: ScaleContext::new(),
            used_bytes: 0,
        }
    }
}

impl GlyphCache {
    /// Растр глифа `key`; `None` - рисовать нечего.
    fn image(&mut self, fonts: &SharedFonts, key: CacheKey) -> Option<&Image> {
        if !self.images.contains_key(&key) {
            // Общие шрифты заняты, только пока ищется нужный: рисуют потоки одновременно, иначе
            // первый кадр нового шрифта ждал бы каждого глифа по очереди.
            let mut fonts = fonts.lock().unwrap_or_else(PoisonError::into_inner);
            let font = fonts.get_font(key.font_id, key.font_weight);
            drop(fonts);
            let image = font.and_then(|font| glyph_image(&mut self.context, &font, key));
            self.insert(key, image);
        }

        self.images.get(&key)?.as_ref()
    }

    fn insert(&mut self, key: CacheKey, image: Option<Image>) {
        let bytes = GLYPH_ENTRY_BYTES + image.as_ref().map_or(0, |image| image.data.len());
        if self.used_bytes + bytes > MAX_GLYPH_BYTES {
            self.images.clear();
            self.used_bytes = 0;
        }
        self.used_bytes += bytes;
        self.images.insert(key, image);
    }
}

/// Рисует глиф `key` шрифтом `font`.
fn glyph_image(
    context: &mut ScaleContext,
    font: &cosmic_text::Font,
    key: CacheKey,
) -> Option<Image> {
    let swash = font.as_swash();
    let mut scaler = (context.builder(swash))
        .size(f32::from_bits(key.font_size_bits))
        .hint(!key.flags.contains(CacheKeyFlags::DISABLE_HINTING));
    if let Some(axis) = swash.variations().find_by_tag(WEIGHT_AXIS) {
        let weight = f32::from(key.font_weight.0).clamp(axis.min_value(), axis.max_value());
        scaler = scaler.variations([(WEIGHT_AXIS, weight)]);
    }
    let skew = (key.flags)
        .contains(CacheKeyFlags::FAKE_ITALIC)
        .then(|| Transform::skew(Angle::from_degrees(ITALIC_ANGLE), Angle::ZERO));

    Render::new(&[
        Source::ColorOutline(0),
        Source::ColorBitmap(StrikeWith::BestFit),
        Source::Outline,
    ])
    .format(Format::Alpha)
    .offset(Vector::new(key.x_bin.as_float(), key.y_bin.as_float()))
    .transform(skew)
    .render(&mut scaler.build(), key.glyph_id)
}

/// Наклон курсива у шрифта, который рисуется прямым, в градусах.
const ITALIC_ANGLE: f32 = 14.0;

/// Сколько самое большее ячеек занимает лигатура.
const MAX_LIGATURE_CELLS: f32 = 8.0;

pub(crate) fn draw_glyphs(
    canvas: &mut Canvas,
    (fonts, glyphs): (&SharedFonts, &mut GlyphCache),
    line_layout: &LaidOutLine,
    (left, top): (f32, i32),
    (color, base_style): (u32, u8),
    tint: Option<(&[Span], usize, &Theme)>,
) {
    #[cfg(any(test, feature = "drawn"))]
    if crate::draw::draw_log::is_recording() {
        let (text, family, weight, line_height) = line_layout.drawn.clone();
        let kind = crate::draw::draw_log::Kind::Text {
            text,
            family,
            weight,
        };
        let bounds = (
            left,
            top as f32,
            left + line_layout.width,
            top as f32 + line_height,
        );
        crate::draw::draw_log::log_drawn(kind, canvas.rect, bounds, color);
    }
    let mut span_index = 0;
    let visible_columns = canvas.columns(0..canvas.rect.width);
    for glyph in &line_layout.glyphs {
        // Участок цвета под глифом ищется дальше с прошлого места: в тексте слева направо глифы
        // идут по порядку байтов.
        let (color, font_style) = tint.map_or((color, base_style), |(spans, base, theme)| {
            let byte = (base + glyph.start) as u32;
            while spans
                .get(span_index)
                .is_some_and(|&(_, end, _)| end <= byte)
            {
                span_index += 1;
            }
            match spans.get(span_index) {
                Some(&(start, _, kind)) if start <= byte => {
                    (theme.syntax[kind.index()], theme.font_style[kind.index()])
                }
                _ => (color, base_style),
            }
        });
        // Глифы левее и правее столбцов, в которых меняются точки, пропускаются, чтобы не искать их
        // в кэше растров. Запас нужен для частей, которые выступают за свою ячейку; он не меньше
        // кегля: у надстрочного знака своей ширины нет. Лигатура бывает нарисована одним глифом на
        // месте нескольких, поэтому запас у неё больше.
        let reach = match line_layout.has_ligatures {
            true => glyph.w * MAX_LIGATURE_CELLS,
            false => glyph.w,
        }
        .max(glyph.font_size);
        if left + glyph.x + glyph.w + reach < visible_columns.start as f32
            || left + glyph.x - reach >= visible_columns.end as f32
        {
            continue;
        }
        let mut physical = glyph.physical((left, top as f32 + line_layout.baseline), 1.0);
        let has_fixed_weight = line_layout.fixed_weight_fonts.contains(&glyph.font_id);
        match font_style {
            ITALIC => physical.cache_key.flags |= CacheKeyFlags::FAKE_ITALIC,
            BOLD if !has_fixed_weight => {
                physical.cache_key.font_weight = fontdb::Weight::BOLD;
            }
            _ => {}
        }
        let Some(image) = glyphs.image(fonts, physical.cache_key) else {
            continue;
        };
        // В маске байт на пиксель - степень покрытия. У цветного глифа (эмодзи) и маски по
        // субпикселям - четыре байта на пиксель.
        let bytes_per_pixel = match image.content {
            SwashContent::Mask => 1,
            SwashContent::Color | SwashContent::SubpixelMask => 4,
        };
        // Утолщённый глиф рисуется дважды, со сдвигом.
        let thickening = (glyph.font_size / 16.0).round().max(1.0) as i32;
        let is_thickened =
            font_style == BOLD && has_fixed_weight && image.content == SwashContent::Mask;
        let shifts: &[i32] = match is_thickened {
            true => &[0, thickening],
            false => &[0],
        };
        for shift in shifts {
            let width = image.placement.width as usize;
            let left = physical.x + image.placement.left + shift;
            let top = physical.y - image.placement.top;
            let columns = left.max(0) as usize..(left + width as i32).max(0) as usize;
            if columns.is_empty() || columns.start >= canvas.rect.width {
                continue;
            }
            #[cfg(any(test, feature = "drawn"))]
            if image.content == SwashContent::Color {
                let (x, y) = (left as f32, top as f32);
                let height = image.placement.height as f32;
                let bounds = (x, y, x + width as f32, y + height);
                crate::draw::draw_log::log_drawn(
                    crate::draw::draw_log::Kind::ColorGlyph,
                    canvas.rect,
                    bounds,
                    0,
                );
            }
            let columns = canvas.columns(columns);
            if columns.is_empty() {
                continue;
            }
            let first_column = (columns.start as i32 - left) as usize;
            let bytes_per_row = width * bytes_per_pixel;
            for y in canvas.rows(top..top + image.placement.height as i32) {
                let row_start = (y as i32 - top) as usize * bytes_per_row;
                let coverage =
                    &image.data[row_start..][..bytes_per_row][first_column * bytes_per_pixel..];
                let pixels = canvas.row(y, columns.clone());
                match image.content {
                    SwashContent::Mask => {
                        for (pixel, &alpha) in pixels.iter_mut().zip(coverage) {
                            *pixel = blend(*pixel, color, u32::from(alpha));
                        }
                    }
                    // У глифа свой цвет и своя прозрачность, цвет текста не участвует.
                    SwashContent::Color => {
                        for (pixel, &[red, green, blue, alpha]) in
                            pixels.iter_mut().zip(coverage.as_chunks().0)
                        {
                            let glyph_color = u32::from_be_bytes([0, red, green, blue]);
                            *pixel = blend(*pixel, glyph_color, u32::from(alpha));
                        }
                    }
                    // У каждого канала своё покрытие.
                    SwashContent::SubpixelMask => {
                        for (pixel, &[red, green, blue, _]) in
                            pixels.iter_mut().zip(coverage.as_chunks().0)
                        {
                            let background = *pixel;
                            let blend_channel = |mask: u32, alpha: u8| {
                                blend(background, color, u32::from(alpha)) & mask
                            };
                            *pixel = blend_channel(0xff0000, red)
                                | blend_channel(0x00ff00, green)
                                | blend_channel(0x0000ff, blue);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_take_the_color_font_of_the_system() {
        let mut fonts = own_fonts();
        let text = "a😀b🇺🇿漢";
        let base = AttrsList::new(&Attrs::new().family(Family::Name(BUILT_IN_CODE_FONT)));
        let emoji_ranges = |fonts: &FontSystem| -> Vec<(usize, usize)> {
            let attrs = with_emoji_font(fonts, text, &base);
            let spans = attrs
                .spans_iter()
                .filter(|(_, attrs)| attrs.as_attrs().family == Family::Name("Noto Color Emoji"));

            spans.map(|(range, _)| (range.start, range.end)).collect()
        };
        assert_eq!(emoji_ranges(&fonts), [], "цветного шрифта нет");
        let mut face = fonts.db().faces().next().unwrap().clone();
        for name in [
            "Apple Color Emoji",
            "Segoe UI Emoji",
            "Twemoji",
            "Noto Emoji",
        ] {
            let mut fonts = own_fonts();
            face.families[0].0 = name.into();
            fonts.db_mut().push_face_info(face.clone());
            let is_color = name != "Noto Emoji";
            assert_eq!(emoji_family(&fonts).as_deref(), is_color.then_some(name));
        }
        face.families[0].0 = "Noto Color Emoji".into();
        let mut system = FontDatabase::new();
        system.push_face_info(face);
        add_system(&mut fonts, &system);
        assert_eq!(emoji_ranges(&fonts), [(1, 5), (6, 14)]);
    }

    #[test]
    fn glyph_images_do_not_grow_without_bound() {
        let fonts = own_fonts();
        let font_id = fonts.db().faces().next().unwrap().id;
        let mut cache = GlyphCache::default();
        let image = Image {
            data: vec![0; MAX_GLYPH_BYTES / 4],
            ..Image::new()
        };
        for size in 1..=20 {
            let position = (0.0, 0.0);
            let weight = fontdb::Weight::NORMAL;
            let flags = CacheKeyFlags::empty();
            let (key, ..) = CacheKey::new(font_id, 5, size as f32, position, weight, flags);
            cache.insert(key, Some(image.clone()));
            let cached_glyphs = cache.images.values().flatten();
            let bytes: usize = cached_glyphs.map(|image| image.data.len()).sum();
            assert!(bytes <= MAX_GLYPH_BYTES);
            assert!(cache.images.contains_key(&key), "новый глиф на месте");
        }
    }
}
