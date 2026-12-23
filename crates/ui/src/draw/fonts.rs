//! Шрифты и кэш разложенных строк: по нему же измеряется ширина текста.

mod code_zoom;
pub(crate) mod face;
pub(crate) mod glyphs;

use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::{self, Debug, Formatter},
    sync::Arc,
};

use cosmic_text::FontSystem;
use pepe_core::TAB_WIDTH;

use super::{Face, FontDatabase, Scale};
use crate::draw::{
    code::inlay::shift_for_inlays,
    fonts::glyphs::{LaidOutLine, add_system, own_fonts, shape_at},
    work_counts::count_laid_line,
};

/// Сколько разложенных строк хранится. Когда их больше, забываются те, что не понадобились в
/// прошлом кадре.
const MAX_LINES: usize = 4096;

/// Разложенная строка текста.
#[derive(Clone)]
pub struct Line {
    pub(super) laid: LaidOutLine,
    text: Box<str>,
}

impl Line {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn width(&self) -> f32 {
        self.laid.width
    }

    /// Расстояние от верха строки до базовой линии.
    pub fn baseline(&self) -> f32 {
        self.laid.baseline
    }

    /// Левый край каждого символа и правый край последнего.
    pub fn stops(&self) -> &[f32] {
        &self.laid.char_edges
    }
}

impl Line {
    /// Копия строки, раздвинутая под подсказки `inlays` при ширине ячейки `cell`. `from` - номер
    /// символа строки файла, с которого она начинается.
    pub fn spread(&self, from: usize, inlays: &[pepe_core::Inlay], cell: f32) -> Line {
        let mut line = self.clone();
        shift_for_inlays(&mut line.laid, &self.text, from, inlays, cell);

        line
    }
}

/// Строки равны, если равны их текст, края символов и глифы: у заглушки и у глифа из шрифта системы
/// места в сетке кода одни и те же.
impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.laid.char_edges == other.laid.char_edges
            && self.laid.glyph_ids().eq(other.laid.glyph_ids())
    }
}

impl Debug for Line {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        self.text.fmt(f)
    }
}

/// Как разложена строка: начертание, ширина таба, масштаб интерфейса и размер кода.
type LineStyleKey = (Face, usize, u32, u32);

/// Разложенные строки по тексту: каждая с номером кадра, которому она понадобилась последней.
type Lines = HashMap<Box<str>, (Arc<Line>, u64)>;

struct Inner {
    system: FontSystem,
    /// Разложенные строки по виду, а внутри вида - по тексту.
    lines_by_style: HashMap<LineStyleKey, Lines>,
    frame: u64,
}

/// Шрифты: измеряют текст и хранят разложенные строки. Чтение меняет только кэш, поэтому он лежит в
/// `RefCell`; наружу занятый кэш не попадает.
pub struct Fonts {
    inner: RefCell<Inner>,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
    /// Встроенные шрифты.
    pub fn new() -> Self {
        Fonts {
            inner: RefCell::new(Inner {
                system: own_fonts(),
                lines_by_style: HashMap::new(),
                frame: 0,
            }),
        }
    }

    /// Добавляет шрифты системы запасными: в них ищутся эмодзи, CJK и письменности, которых нет во
    /// встроенных.
    pub fn system(&mut self, database: &FontDatabase) {
        let inner = self.inner.get_mut();
        add_system(&mut inner.system, database);
        inner.lines_by_style.clear();
    }

    /// Отмечает начало кадра. Если кэш переполнен, забывает строки, которые не понадобились в
    /// прошлом кадре.
    pub fn next_frame(&mut self) {
        let inner = self.inner.get_mut();
        let count: usize = inner.lines_by_style.values().map(HashMap::len).sum();
        if count > MAX_LINES {
            let last_frame = inner.frame;
            for lines in inner.lines_by_style.values_mut() {
                lines.retain(|_, (_, used_at)| *used_at >= last_frame);
            }
            inner.lines_by_style.retain(|_, lines| !lines.is_empty());
        }
        inner.frame += 1;
    }

    /// Строка `text`, разложенная начертанием `face`.
    pub fn lay(&self, face: Face, text: &str, scale: Scale) -> Arc<Line> {
        self.lay_with_tabs((face, TAB_WIDTH), text, scale)
    }

    /// Строка кода `text`; таб тянется до ячейки, кратной `tab_width`.
    pub fn lay_code(&self, text: &str, tab_width: usize, scale: Scale) -> Arc<Line> {
        self.lay_with_tabs((Face::Code, tab_width), text, scale)
    }

    fn lay_with_tabs(
        &self,
        (face, tab_width): (Face, usize),
        text: &str,
        scale: Scale,
    ) -> Arc<Line> {
        let Inner {
            system,
            lines_by_style,
            frame,
        } = &mut *self.inner.borrow_mut();
        let style = (face, tab_width, scale.ui.to_bits(), scale.code.to_bits());
        let lines = lines_by_style.entry(style).or_default();
        if let Some((line, used_at)) = lines.get_mut(text) {
            *used_at = *frame;

            return Arc::clone(line);
        }
        count_laid_line();
        let line = Arc::new(Line {
            laid: shape_at(system, text, (face, tab_width), (scale.ui, scale.code)),
            text: text.into(),
        });
        lines.insert(text.into(), (Arc::clone(&line), *frame));

        line
    }

    pub fn width(&self, face: Face, text: &str, scale: Scale) -> f32 {
        self.lay(face, text, scale).width()
    }

    /// Строка `text`, укороченная с многоточием на конце до ширины `max_width`. Подходящая длина
    /// ищется делением пополам.
    pub fn fit(&self, face: Face, text: &str, max_width: f32, scale: Scale) -> Arc<Line> {
        let full_line = self.lay(face, text, scale);
        if full_line.width() <= max_width {
            return full_line;
        }
        let char_starts: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
        let shortened =
            |count: usize| self.lay(face, &format!("{}…", &text[..char_starts[count]]), scale);
        let (mut fitting_count, mut excess_count) = (0, char_starts.len());
        while excess_count - fitting_count > 1 {
            let middle = (fitting_count + excess_count) / 2;
            match shortened(middle).width() <= max_width {
                true => fitting_count = middle,
                false => excess_count = middle,
            }
        }

        shortened(fitting_count)
    }

    /// Строка `text`, укороченная с начала до ширины `max_width`, с многоточием впереди: у пути
    /// важен конец.
    pub fn fit_start(&self, face: Face, text: &str, max_width: f32, scale: Scale) -> Arc<Line> {
        let full_line = self.lay(face, text, scale);
        if full_line.width() <= max_width {
            return full_line;
        }
        let char_starts: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
        let line_from = |from: usize| {
            let rest = char_starts.get(from).map_or("", |&byte| &text[byte..]);
            self.lay(face, &format!("…{rest}"), scale)
        };
        let (mut excess_start, mut fitting_start) = (0, char_starts.len());
        while fitting_start - excess_start > 1 {
            let middle = (fitting_start + excess_start) / 2;
            match line_from(middle).width() <= max_width {
                true => fitting_start = middle,
                false => excess_start = middle,
            }
        }

        line_from(fitting_start)
    }

    /// Ширина символа кода.
    pub fn cell(&self, scale: Scale) -> f32 {
        self.width(Face::Code, "0", scale)
    }

    /// Даёт `work` систему шрифтов: ею пользуется растр глифов.
    pub(super) fn with_font_system<R>(&self, work: impl FnOnce(&mut FontSystem) -> R) -> R {
        work(&mut self.inner.borrow_mut().system)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_kept_by_their_text_and_look() {
        let mut fonts = Fonts::new();
        let default_scale = Scale::DEFAULT;
        let line = fonts.lay(Face::Code, "строка", default_scale);
        assert!(Arc::ptr_eq(
            &line,
            &fonts.lay(Face::Code, "строка", default_scale)
        ));
        for scale in [
            Scale {
                ui: 2.0,
                ..default_scale
            },
            Scale {
                code: 2.0,
                ..default_scale
            },
        ] {
            let scaled_line = fonts.lay(Face::Code, "строка", scale);
            assert_eq!(scaled_line.width(), 2.0 * line.width());
        }
        // В шрифтах системы мог найтись символ, которого не было, поэтому строка разложена заново.
        fonts.system(&FontDatabase::new());
        assert!(!Arc::ptr_eq(
            &line,
            &fonts.lay(Face::Code, "строка", default_scale)
        ));
    }

    #[test]
    fn tab_of_the_code_is_as_wide_as_asked() {
        let fonts = Fonts::new();
        let cell = fonts.cell(Scale::DEFAULT);
        for text in ["a\tb", "я\tb"] {
            for tab_width in [2, 4, 8] {
                let line = fonts.lay_code(text, tab_width, Scale::DEFAULT);
                let cells: Vec<f32> = (line.stops().iter())
                    .map(|stop| (stop / cell).round())
                    .collect();
                let tab_end = tab_width as f32;
                assert_eq!(cells, [0.0, 1.0, tab_end, tab_end + 1.0], "{text:?}");
            }
        }
    }

    #[test]
    fn crowded_cache_keeps_the_lines_of_the_last_frame() {
        let mut fonts = Fonts::new();
        let lay_number = |fonts: &Fonts, number: usize| {
            fonts.lay(Face::Code, &number.to_string(), Scale::DEFAULT)
        };
        let unused = lay_number(&fonts, 0);
        fonts.next_frame();
        let recent = lay_number(&fonts, 1);
        (0..MAX_LINES).for_each(|number| _ = lay_number(&fonts, number + 10));
        fonts.next_frame();
        assert!(Arc::ptr_eq(&recent, &lay_number(&fonts, 1)));
        assert!(!Arc::ptr_eq(&unused, &lay_number(&fonts, 0)));
    }

    #[test]
    fn long_label_is_cut_to_the_room() {
        let fonts = Fonts::new();
        let fit_end =
            |max_width| fonts.fit(Face::Body, "длинная подпись", max_width, Scale::DEFAULT);
        let full = fit_end(1000.0);
        assert_eq!(full.text(), "длинная подпись");
        let cut = fit_end(full.width() / 2.0);
        assert!(cut.text().ends_with('…') && cut.width() <= full.width() / 2.0);
        assert!(cut.text().chars().count() > 4);
        let fit_start = |max_width| {
            fonts.fit_start(Face::Body, "src/длинный/путь.rs", max_width, Scale::DEFAULT)
        };
        let full = fit_start(1000.0);
        assert_eq!(full.text(), "src/длинный/путь.rs");
        let cut = fit_start(full.width() / 2.0);
        assert!(cut.text().starts_with('…') && cut.text().ends_with("путь.rs"));
        assert!(cut.width() <= full.width() / 2.0);
        assert_eq!(fit_start(0.0).text(), "…");
    }
}
