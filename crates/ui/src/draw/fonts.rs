//! Измерение текста и разложенные строки.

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

use super::{Face, FontDatabase, Scale};
use crate::draw::{
    code::inlay::shift_for_inlays,
    fonts::glyphs::{LaidOutLine, add_system, own_fonts, shape_at},
    work_counts::count_laid_line,
};

/// Сколько разложенных строк помнится; больше - уходят не нужные с прошлого кадра.
const LINES: usize = 4096;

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

    /// От верха строки до базовой линии.
    pub fn baseline(&self) -> f32 {
        self.laid.baseline
    }

    /// Левый край каждого символа и правый край последнего.
    pub fn stops(&self) -> &[f32] {
        &self.laid.char_edges
    }
}

impl Line {
    /// Та же строка, раздвинутая под подсказки `inlays` шириной в ячейках `cell`; `from` - номер
    /// символа строки файла, с которого она начинается.
    pub fn spread(&self, from: usize, inlays: &[pepe_core::Inlay], cell: f32) -> Line {
        let mut line = self.clone();
        shift_for_inlays(&mut line.laid, &self.text, from, inlays, cell);

        line
    }
}

/// Разложенное сравнивается по тексту и краям символов.
impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text && self.laid.char_edges == other.laid.char_edges
    }
}

impl Debug for Line {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        self.text.fmt(f)
    }
}

/// Вид строки: начертание, масштаб и размер кода.
type LineStyleKey = (Face, u32, u32);

/// Строка и кадр, которому она была нужна последнему.
type Lines = HashMap<Box<str>, (Arc<Line>, u64)>;

struct Inner {
    system: FontSystem,
    /// Разложенное по виду и содержимому.
    lines: HashMap<LineStyleKey, Lines>,
    frame: u64,
}

/// Шрифты: измерение текста и кэш разложенных строк. О модели не знает; чтение меняет только кэш, поэтому
/// он за `RefCell`, и наружу занятым не выходит.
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
                lines: HashMap::new(),
                frame: 0,
            }),
        }
    }

    /// Шрифты системы запасными: эмодзи, CJK и письменности, которых нет во встроенных.
    pub fn system(&mut self, base: &FontDatabase) {
        let inner = self.inner.get_mut();
        add_system(&mut inner.system, base);
        inner.lines.clear();
    }

    /// Начался кадр: лишние строки, не нужные с прошлого кадра, забываются.
    pub fn next_frame(&mut self) {
        let inner = self.inner.get_mut();
        let count: usize = inner.lines.values().map(HashMap::len).sum();
        if count > LINES {
            let last = inner.frame;
            for lines in inner.lines.values_mut() {
                lines.retain(|_, (_, used)| *used >= last);
            }
            inner.lines.retain(|_, lines| !lines.is_empty());
        }
        inner.frame += 1;
    }

    /// Строка `text`, разложенная начертанием `face`.
    pub fn lay(&self, face: Face, text: &str, scale: Scale) -> Arc<Line> {
        let Inner {
            system,
            lines,
            frame,
        } = &mut *self.inner.borrow_mut();
        let kind = (face, scale.ui.to_bits(), scale.code.to_bits());
        let lines = lines.entry(kind).or_default();
        if let Some((line, used)) = lines.get_mut(text) {
            *used = *frame;

            return Arc::clone(line);
        }
        count_laid_line();
        let line = Arc::new(Line {
            laid: shape_at(system, text, face, (scale.ui, scale.code)),
            text: text.into(),
        });
        lines.insert(text.into(), (Arc::clone(&line), *frame));

        line
    }

    pub fn width(&self, face: Face, text: &str, scale: Scale) -> f32 {
        self.lay(face, text, scale).width()
    }

    /// Строка `text`, укороченная с многоточием до ширины `room`; длина подбирается делением
    /// пополам.
    pub fn fit(&self, face: Face, text: &str, room: f32, scale: Scale) -> Arc<Line> {
        let whole = self.lay(face, text, scale);
        if whole.width() <= room {
            return whole;
        }
        let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let short = |count: usize| self.lay(face, &format!("{}…", &text[..ends[count]]), scale);
        let (mut fits, mut over) = (0, ends.len());
        while over - fits > 1 {
            let middle = (fits + over) / 2;
            match short(middle).width() <= room {
                true => fits = middle,
                false => over = middle,
            }
        }

        short(fits)
    }

    /// Строка `text`, укороченная с начала многоточием до ширины `room`: у пути важен конец.
    pub fn fit_start(&self, face: Face, text: &str, room: f32, scale: Scale) -> Arc<Line> {
        let whole = self.lay(face, text, scale);
        if whole.width() <= room {
            return whole;
        }
        let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let short = |from: usize| {
            let rest = starts.get(from).map_or("", |&at| &text[at..]);
            self.lay(face, &format!("…{rest}"), scale)
        };
        let (mut over, mut fits) = (0, starts.len());
        while fits - over > 1 {
            let middle = (fits + over) / 2;
            match short(middle).width() <= room {
                true => fits = middle,
                false => over = middle,
            }
        }

        short(fits)
    }

    /// Ширина символа кода.
    pub fn cell(&self, scale: Scale) -> f32 {
        self.width(Face::Code, "0", scale)
    }

    /// Шрифты - растру глифов.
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
        let usual = Scale::DEFAULT;
        let line = fonts.lay(Face::Code, "строка", usual);
        assert!(Arc::ptr_eq(&line, &fonts.lay(Face::Code, "строка", usual)));
        for scale in [Scale { ui: 2.0, ..usual }, Scale { code: 2.0, ..usual }] {
            let other = fonts.lay(Face::Code, "строка", scale);
            assert_eq!(other.width(), 2.0 * line.width());
        }
        // Шрифты системы могли дать символ, которого не было.
        fonts.system(&FontDatabase::new());
        assert!(!Arc::ptr_eq(&line, &fonts.lay(Face::Code, "строка", usual)));
    }

    #[test]
    fn crowded_cache_keeps_the_lines_of_the_last_frame() {
        let mut fonts = Fonts::new();
        let lay = |fonts: &Fonts, at: usize| fonts.lay(Face::Code, &at.to_string(), Scale::DEFAULT);
        let old = lay(&fonts, 0);
        fonts.next_frame();
        let used = lay(&fonts, 1);
        (0..LINES).for_each(|at| _ = lay(&fonts, at + 10));
        fonts.next_frame();
        assert!(Arc::ptr_eq(&used, &lay(&fonts, 1)));
        assert!(!Arc::ptr_eq(&old, &lay(&fonts, 0)));
    }

    #[test]
    fn long_label_is_cut_to_the_room() {
        let fonts = Fonts::new();
        let fit = |room| fonts.fit(Face::Body, "длинная подпись", room, Scale::DEFAULT);
        let whole = fit(1000.0);
        assert_eq!(whole.text(), "длинная подпись");
        let short = fit(whole.width() / 2.0);
        assert!(short.text().ends_with('…') && short.width() <= whole.width() / 2.0);
        assert!(short.text().chars().count() > 4);
        let tail = |room| fonts.fit_start(Face::Body, "src/длинный/путь.rs", room, Scale::DEFAULT);
        let whole = tail(1000.0);
        assert_eq!(whole.text(), "src/длинный/путь.rs");
        let short = tail(whole.width() / 2.0);
        assert!(short.text().starts_with('…') && short.text().ends_with("путь.rs"));
        assert!(short.width() <= whole.width() / 2.0);
        assert_eq!(tail(0.0).text(), "…");
    }
}
