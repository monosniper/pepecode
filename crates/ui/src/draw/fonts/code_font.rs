//! Шрифт кода: находит выбранное семейство среди моноширинных, знает его высоту строки и лигатуры.

use std::{cell::OnceCell, collections::BTreeSet, sync::Arc};

use cosmic_text::{Font, FontSystem, LayoutGlyph, Weight, fontdb};
use harfrust::{Direction, Feature, GlyphBuffer, ShapePlan, Tag, UnicodeBuffer, script};

use crate::draw::{
    FontDatabase,
    fonts::{
        face::{FONT_SIZE, LINE_HEIGHT},
        glyphs::{UI_FAMILY, has_weights},
    },
};

/// Семейство встроенного шрифта кода.
pub const BUILT_IN_CODE_FONT: &str = "JetBrains Mono";

const REGULAR: Weight = Weight(400);

/// Знаки, которые бывают слитными. Шрифт с лигатурами заменяет глифы хотя бы в одном из них.
const LIGATURE_SAMPLES: [&str; 8] = ["=>", "!=", "->", "==", "===", ">=", "::", "&&"];

/// Знаки, по которым видно, что шрифтом можно писать код: они есть, и ширина у них одна.
const WIDTH_SAMPLES: [char; 5] = ['0', 'i', 'M', '=', ' '];

/// Шрифт кода из настроек.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeFontChoice {
    pub family: String,
    pub has_ligatures: bool,
}

impl Default for CodeFontChoice {
    fn default() -> Self {
        CodeFontChoice {
            family: BUILT_IN_CODE_FONT.into(),
            has_ligatures: false,
        }
    }
}

/// Что известно о действующем шрифте кода.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CodeFontStatus {
    /// Выбранного шрифта в системе нет, и вместо него действует встроенный.
    pub is_missing: bool,
    /// Умеет ли действующий шрифт лигатуры.
    pub supports_ligatures: bool,
}

/// Моноширинный шрифт в списке выбора.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeFontInfo {
    pub family: String,
    pub supports_ligatures: bool,
}

/// Поиск моноширинных шрифтов системы для списка выбора. Читает файл каждого, поэтому идёт в фоне.
pub struct CodeFontSearch {
    database: FontDatabase,
}

impl CodeFontSearch {
    pub(super) fn new(fonts: &FontSystem) -> Self {
        let mut database = FontDatabase::new();
        for face in fonts.db().faces().filter(|face| face.monospaced) {
            database.push_face_info(face.clone());
        }

        CodeFontSearch { database }
    }

    /// Шрифты по алфавиту; встроенный - первый.
    pub fn run(&self) -> Vec<CodeFontInfo> {
        let families: BTreeSet<(String, String)> = (self.database.faces())
            .filter_map(|face| face.families.first())
            .map(|(name, _)| (name.to_lowercase(), name.clone()))
            .filter(|(_, name)| name != BUILT_IN_CODE_FONT)
            .collect();
        let mut fonts = FontSystem::new_with_locale_and_db("en-US".into(), self.database.clone());
        let found = families.into_iter().filter_map(|(_, family)| {
            let face = CodeFace::find(&mut fonts, &family)?;

            Some(CodeFontInfo {
                family,
                supports_ligatures: face.supports_ligatures(),
            })
        });
        let built_in = CodeFontInfo {
            family: BUILT_IN_CODE_FONT.into(),
            supports_ligatures: true,
        };

        [built_in].into_iter().chain(found).collect()
    }
}

/// Начертание, которым пишется код.
pub(super) struct CodeFace {
    pub(super) family: Arc<str>,
    /// Вес, с которым семейство находится: у невариативного шрифта - его собственный.
    pub(super) weight: Weight,
    /// Высота строки при кегле `FONT_SIZE`.
    pub(super) line_height: f32,
    id: fontdb::ID,
    font: Arc<Font>,
    ligature_plan: OnceCell<ShapePlan>,
    supports_ligatures: OnceCell<bool>,
}

impl CodeFace {
    pub(super) fn built_in(fonts: &mut FontSystem) -> Self {
        Self::find(fonts, BUILT_IN_CODE_FONT).expect("встроенный шрифт кода на месте")
    }

    /// Прямое начертание семейства `family`, самое близкое к обычному весу. `None` - такого
    /// семейства нет или им нельзя писать по сетке ячеек.
    pub(super) fn find(fonts: &mut FontSystem, family: &str) -> Option<Self> {
        let query = fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight: REGULAR,
            ..fontdb::Query::default()
        };
        let id = fonts.db().query(&query)?;
        let face = fonts.db().face(id)?;
        if family == UI_FAMILY || !face.monospaced || face.style != fontdb::Style::Normal {
            return None;
        }
        let own_weight = face.weight;
        let font = fonts.get_font(id, REGULAR)?;
        let swash = font.as_swash();
        let is_variable = has_weights(&font);
        let (charmap, widths) = (swash.charmap(), swash.glyph_metrics(&[]));
        let glyph_width = |ch| {
            Some(charmap.map(ch))
                .filter(|&id| id != 0)
                .map(|id| widths.advance_width(id))
        };
        let cell = glyph_width(WIDTH_SAMPLES[0]).filter(|&cell| cell > 0.0)?;
        if !WIDTH_SAMPLES
            .iter()
            .all(|&ch| glyph_width(ch) == Some(cell))
        {
            return None;
        }
        let metrics = font.metrics();
        let own_height =
            (metrics.ascent - metrics.descent + metrics.leading) / f32::from(metrics.units_per_em);

        Some(CodeFace {
            family: family.into(),
            weight: if is_variable { REGULAR } else { own_weight },
            // Строка не ниже, чем у шрифта: иначе высокие буквы задевали бы соседние строки.
            line_height: LINE_HEIGHT.max(own_height * FONT_SIZE),
            id,
            font,
            ligature_plan: OnceCell::new(),
            supports_ligatures: OnceCell::new(),
        })
    }

    /// Есть ли в шрифте лигатуры. Одной таблицы `GSUB` для ответа мало: в ней бывают только
    /// варианты букв, поэтому проверяется, что знаки действительно заменяются.
    pub(super) fn supports_ligatures(&self) -> bool {
        *self.supports_ligatures.get_or_init(|| {
            let charmap = self.font.as_swash().charmap();

            LIGATURE_SAMPLES.iter().any(|sample| {
                let shaped = self.shape(UnicodeBuffer::new(), sample);
                let glyphs = shaped.glyph_infos().iter().map(|glyph| glyph.glyph_id);

                !glyphs.eq(sample.chars().map(|ch| u32::from(charmap.map(ch))))
            })
        })
    }

    /// Раскладывает `text` с лигатурами.
    fn shape(&self, mut buffer: UnicodeBuffer, text: &str) -> GlyphBuffer {
        let features =
            [b"calt", b"liga"].map(|name| Feature::new(Tag::new(name), 1, 0..usize::MAX));
        let direction = Direction::LeftToRight;
        // Знаки кода общие у всех письменностей, поэтому правила берутся одни - латинские.
        let plan = self.ligature_plan.get_or_init(|| {
            let script = Some(script::LATIN);

            ShapePlan::new(self.font.shaper(), direction, script, None, &features)
        });
        buffer.set_direction(direction);
        buffer.set_script(script::LATIN);
        buffer.push_str(text);

        (self.font.shaper()).shape_with_plan(plan, buffer, &features)
    }

    /// Заменяет глифы строки `text` лигатурами. Каждый глиф остаётся в своей ячейке, поэтому места
    /// символов прежние. Глифы стоят слева направо в порядке символов.
    pub(super) fn ligate(&self, text: &str, glyphs: &[LayoutGlyph]) -> Vec<LayoutGlyph> {
        let is_own = |glyph: &LayoutGlyph| glyph.font_id == self.id && glyph.glyph_id != 0;
        let mut out = Vec::with_capacity(glyphs.len());
        let mut buffer = UnicodeBuffer::new();
        for run in glyphs.chunk_by(|a, b| is_own(a) && is_own(b) && a.end == b.start) {
            let (first, last) = (&run[0], &run[run.len() - 1]);
            if run.len() < 2 {
                out.push(first.clone());
                continue;
            }
            let shaped = self.shape(buffer, &text[first.start..last.end]);
            self.push_shaped(run, &shaped, &mut out);
            buffer = shaped.clear();
        }

        out
    }

    /// Ставит разложенные с лигатурами глифы `shaped` на места глифов `run`.
    fn push_shaped(&self, run: &[LayoutGlyph], shaped: &GlyphBuffer, out: &mut Vec<LayoutGlyph>) {
        let units_per_em = f32::from(self.font.metrics().units_per_em);
        let place_of = |cluster: u32| {
            let start = run[0].start + cluster as usize;

            run.partition_point(|glyph| glyph.start < start)
        };
        let mut positions = shaped.glyph_positions().iter();
        let clusters = shaped.glyph_infos().chunk_by(|a, b| a.cluster == b.cluster);
        let mut clusters = clusters.peekable();
        while let Some(cluster) = clusters.next() {
            // Знаки, слитые в один глиф, занимают ячейки каждого.
            let next = clusters
                .peek()
                .map_or(run.len(), |next| place_of(next[0].cluster));
            let (first, last) = (&run[place_of(cluster[0].cluster)], &run[next - 1]);
            let mut pen = 0.0;
            for (info, position) in cluster.iter().zip(&mut positions) {
                out.push(LayoutGlyph {
                    end: last.end,
                    glyph_id: info.glyph_id as u16,
                    x: first.x + pen,
                    w: last.x + last.w - first.x,
                    x_offset: position.x_offset as f32 / units_per_em,
                    y_offset: position.y_offset as f32 / units_per_em,
                    ..first.clone()
                });
                pen += position.x_advance as f32 / units_per_em * first.font_size;
            }
        }
    }
}

#[cfg(test)]
pub(in crate::draw) mod tests {
    use super::*;
    use crate::draw::{Face, Fonts, Line, Scale};

    pub(in crate::draw) const PLAIN: &str = "Test Plain Mono";
    pub(in crate::draw) const TALL: &str = "Test Tall Mono";

    /// База шрифтов тестов.
    fn test_fonts() -> FontDatabase {
        let mut database = FontDatabase::new();
        database
            .load_font_data(include_bytes!("../../../assets/test-fonts/TestPlainMono.ttf").into());
        database
            .load_font_data(include_bytes!("../../../assets/test-fonts/TestTallMono.ttf").into());

        database
    }

    pub(in crate::draw) fn fonts_with(family: &str, has_ligatures: bool) -> Fonts {
        let mut fonts = Fonts::new();
        fonts.system(&test_fonts());
        fonts.choose_code_font(CodeFontChoice {
            family: family.into(),
            has_ligatures,
        });

        fonts
    }

    fn glyph_ids(line: &Line) -> Vec<u16> {
        line.layout.glyph_ids().map(|(_, glyph)| glyph).collect()
    }

    /// Знак, которого нет в шрифте кода, берётся из запасного, и утолщать ли его, решает тот.
    #[test]
    fn weight_is_known_for_every_font_of_the_line() {
        let fonts = fonts_with(PLAIN, false);
        let line = fonts.lay(Face::Code, "код λ", Scale::DEFAULT);
        let own_font = line.layout.glyph_ids().next().unwrap().0;
        let last_font = line.layout.glyph_ids().last().unwrap().0;
        assert_ne!(own_font, last_font);
        assert_eq!(line.layout.fixed_weight_fonts, [own_font]);
    }

    #[test]
    fn chosen_font_sets_the_cell_and_the_line_height() {
        let built_in = Fonts::new();
        assert_eq!(built_in.code_line(), LINE_HEIGHT);
        let scale = Scale::DEFAULT;
        for family in [PLAIN, TALL] {
            let fonts = fonts_with(family, false);
            assert!(!fonts.code_font_status().is_missing);
            assert_ne!(fonts.cell(scale), built_in.cell(scale), "{family}");
            for face in [
                Face::Code,
                Face::Mono,
                Face::Small,
                Face::Query,
                Face::Inlay,
            ] {
                let line = fonts.lay(face, "код abc", scale);
                assert_eq!(&*line.layout.drawn_family(), family);
            }
            assert_eq!(
                &*fonts.lay(Face::Body, "abc", scale).layout.drawn_family(),
                UI_FAMILY
            );
        }
        assert_eq!(fonts_with(PLAIN, false).code_line(), LINE_HEIGHT);
        // (2800 + 900) / 2048 кегля 13.
        assert_eq!(
            fonts_with(TALL, false).code_line(),
            3700.0 / 2048.0 * FONT_SIZE
        );
    }

    #[test]
    fn missing_font_gives_way_to_the_built_in_until_it_comes() {
        let mut fonts = Fonts::new();
        let cell = fonts.cell(Scale::DEFAULT);
        let choice = CodeFontChoice {
            family: PLAIN.into(),
            has_ligatures: false,
        };
        assert!(fonts.choose_code_font(choice.clone()));
        assert!(!fonts.choose_code_font(choice), "выбор прежний");
        assert!(
            !fonts.code_font_status().is_missing,
            "шрифты системы ещё не пришли"
        );
        fonts.system(&FontDatabase::new());
        assert!(fonts.code_font_status().is_missing);
        assert_eq!(fonts.cell(Scale::DEFAULT), cell);
        fonts.system(&test_fonts());
        assert!(!fonts.code_font_status().is_missing);
        assert_ne!(fonts.cell(Scale::DEFAULT), cell);
    }

    /// Сетку ячеек держит только шрифт, все знаки которого одной ширины.
    #[test]
    fn proportional_font_is_not_a_code_font() {
        let mut database = FontDatabase::new();
        let mut face = own_font_face(UI_FAMILY);
        for (name, is_monospaced) in [("Proportional", false), ("False Mono", true)] {
            face.families[0].0 = name.into();
            face.monospaced = is_monospaced;
            database.push_face_info(face.clone());
        }
        let mut fonts = Fonts::new();
        fonts.system(&database);
        for family in ["Proportional", "False Mono", UI_FAMILY] {
            fonts.choose_code_font(CodeFontChoice {
                family: family.into(),
                has_ligatures: false,
            });
            assert!(fonts.code_font_status().is_missing, "{family}");
        }
        let families = fonts.code_font_search().run();
        assert_eq!(families.len(), 1, "{families:?}");
    }

    fn own_font_face(family: &str) -> fontdb::FaceInfo {
        let fonts = crate::draw::fonts::glyphs::own_fonts();
        let mut faces = fonts.db().faces();

        faces
            .find(|face| face.families[0].0 == family)
            .unwrap()
            .clone()
    }

    #[test]
    fn search_lists_fonts_and_tells_which_have_ligatures() {
        let found = fonts_with(PLAIN, false).code_font_search().run();
        let found: Vec<_> = (found.iter())
            .map(|font| (&*font.family, font.supports_ligatures))
            .collect();
        assert_eq!(
            found,
            [(BUILT_IN_CODE_FONT, true), (PLAIN, false), (TALL, true)]
        );
        for (family, supports_ligatures) in found {
            let status = fonts_with(family, true).code_font_status();
            assert_eq!(status.supports_ligatures, supports_ligatures, "{family}");
        }
    }

    /// Лигатура меняет рисунок, а места символов остаются в своих ячейках.
    #[test]
    fn ligatures_replace_glyphs_and_keep_the_grid() {
        for (family, changes) in [(BUILT_IN_CODE_FONT, true), (PLAIN, false), (TALL, true)] {
            let (plain, ligated) = (fonts_with(family, false), fonts_with(family, true));
            for text in ["a => b != c", "я => b", "\ta =>", "漢 => 漢 != e\u{301}"] {
                let lay = |fonts: &Fonts| fonts.lay_code(text, (4, 0, None), Scale::DEFAULT);
                let (old, new) = (lay(&plain), lay(&ligated));
                assert_eq!(old.stops(), new.stops(), "{family} {text:?}");
                assert_eq!(old.width(), new.width());
                assert_eq!(
                    glyph_ids(&old) != glyph_ids(&new),
                    changes,
                    "{family} {text:?}"
                );
                let cell = plain.cell(Scale::DEFAULT);
                for glyph in &new.layout.glyphs {
                    let column = text[..glyph.start].chars().count();
                    let shift = (glyph.x - new.stops()[column]).abs();
                    assert!(shift < 2.0 * cell, "{family} {text:?}: {shift}");
                }
            }
            let arrow = ligated.lay(Face::Code, "x =>", Scale::DEFAULT);
            let is_merged = family == TALL;
            assert_eq!(arrow.layout.glyphs.len(), if is_merged { 3 } else { 4 });
            if is_merged {
                let glyph = &arrow.layout.glyphs[2];
                assert_eq!((glyph.start, glyph.end), (2, 4));
                assert_eq!(glyph.x, arrow.stops()[2]);
                assert!((glyph.x + glyph.w - arrow.width()).abs() < 0.01);
            }
        }
    }

    /// В строке с письмом справа налево знаки стоят не по порядку, и лигатур в ней нет.
    #[test]
    fn right_to_left_line_has_no_ligatures() {
        let lay = |has_ligatures| {
            let fonts = fonts_with(BUILT_IN_CODE_FONT, has_ligatures);

            glyph_ids(&fonts.lay(Face::Code, "אב => a", Scale::DEFAULT))
        };
        assert_eq!(lay(true), lay(false));
    }

    #[test]
    fn choice_forgets_the_code_lines_and_keeps_the_interface_ones() {
        let mut fonts = Fonts::new();
        fonts.system(&test_fonts());
        let lay = |fonts: &Fonts, face| fonts.lay(face, "ab", Scale::DEFAULT);
        let (code, label) = (lay(&fonts, Face::Code), lay(&fonts, Face::Body));
        let version = fonts.version();
        fonts.choose_code_font(CodeFontChoice {
            family: PLAIN.into(),
            has_ligatures: false,
        });
        assert_ne!(fonts.version(), version);
        assert_ne!(lay(&fonts, Face::Code), code);
        assert!(Arc::ptr_eq(&lay(&fonts, Face::Body), &label));
    }

    #[test]
    fn sample_is_written_in_its_own_font() {
        let fonts = fonts_with(BUILT_IN_CODE_FONT, false);
        let sample = |family: &str| fonts.sample_line(family, (12.0, 16.0), "a =>", Scale::DEFAULT);
        let tall = sample(TALL);
        assert_eq!(&*tall.layout.drawn_family(), TALL);
        assert_eq!(tall.layout.glyphs.len(), 3, "образец - с лигатурами");
        assert!(Arc::ptr_eq(&tall, &sample(TALL)));
        assert_eq!(
            &*sample("Нет такого").layout.drawn_family(),
            BUILT_IN_CODE_FONT
        );
    }
}
