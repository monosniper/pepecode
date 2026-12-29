//! Шрифты и кэш разложенных строк: по нему же измеряется ширина текста.

pub(crate) mod code_font;
pub(crate) mod face;
pub(crate) mod glyphs;
pub(crate) mod visual_order;

use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::HashMap,
    fmt::{self, Debug, Formatter},
    ops::Range,
    sync::Arc,
};

use cosmic_text::{FontSystem, LayoutGlyph};
use pepe_core::{
    TAB_WIDTH,
    bidi::{Direction, LineOrder, line_direction},
    cells,
};

use super::{Face, FontDatabase, Scale};
use crate::draw::{
    fonts::{
        code_font::{CodeFace, CodeFontChoice, CodeFontSearch, CodeFontStatus},
        glyphs::{
            Font, LaidOutLine, Tabs, add_system, own_fonts, shape_at, shape_font, shape_visible,
        },
        visual_order::OrderedPlaces,
    },
    work_counts::count_laid_line,
};

/// Сколько разложенных строк хранится. Когда их больше, забываются те, что не понадобились в
/// прошлом кадре.
const MAX_LINES: usize = 4096;

/// Разложенная строка текста.
#[derive(Clone)]
pub struct Line {
    pub(super) layout: LaidOutLine,
    text: Arc<str>,
}

impl Line {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn width(&self) -> f32 {
        self.layout.width
    }

    /// Сколько в строке глифов: у лигатуры их бывает меньше, чем знаков.
    #[cfg(any(test, feature = "drawn"))]
    pub fn glyph_count(&self) -> usize {
        self.layout.glyphs.len()
    }

    /// Участки, занятые буквами, слева направо: пробелы и раздвинутые места (`Fonts::spread`) в них
    /// не входят, а соседние буквы стоят в одном участке.
    #[cfg(any(test, feature = "drawn"))]
    pub(super) fn letter_spans(&self) -> Vec<(f32, f32)> {
        let glyphs = self.layout.glyphs.iter();
        let letters = glyphs.filter(|glyph| !self.text[glyph.start..glyph.end].trim().is_empty());
        let mut spans: Vec<(f32, f32)> = Vec::new();
        for glyph in letters {
            let (left, right) = (glyph.x, glyph.x + glyph.w);
            match spans.last_mut() {
                Some(last) if (left - last.1).abs() < MIN_GAP => last.1 = right,
                _ => spans.push((left, right)),
            }
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));

        spans
    }

    /// Кегль в пикселях; у строки без знаков - ноль.
    #[cfg(any(test, feature = "drawn"))]
    pub(super) fn font_size(&self) -> f32 {
        let sizes = self.layout.glyphs.iter().map(|glyph| glyph.font_size);

        sizes.fold(0.0, f32::max)
    }

    /// Расстояние от верха строки до базовой линии.
    pub fn baseline(&self) -> f32 {
        self.layout.baseline
    }

    /// Место курсора перед каждым символом и после последнего. Слева направо это левые края
    /// символов и правый край последнего.
    pub fn stops(&self) -> &[f32] {
        &self.layout.char_edges
    }

    /// Стоят ли символы не в своём порядке: в строке есть письмо справа налево.
    pub fn is_reordered(&self) -> bool {
        self.layout.visual_order.is_some()
    }

    /// Левый и правый край символа `index`.
    pub fn char_box(&self, index: usize) -> (f32, f32) {
        match &self.layout.visual_order {
            Some(order) => order.boxes[index],
            None => (self.stops()[index], self.stops()[index + 1]),
        }
    }

    /// Места символов от `from` до `to` слева направо: в строке с письмом справа налево их бывает
    /// несколько.
    pub fn char_ranges(&self, from: usize, to: usize) -> Vec<(f32, f32)> {
        let edge = |index: usize| self.stops()[index.min(self.stops().len() - 1)];
        let Some(order) = &self.layout.visual_order else {
            return vec![(edge(from), edge(to))];
        };
        let to = to.min(order.boxes.len());
        if from >= to {
            return vec![(edge(from), edge(from))];
        }
        // Соседние символы почти всегда стоят рядом: упорядочить остаётся их участки.
        let mut boxes: Vec<(f32, f32)> = Vec::new();
        for &(left, right) in &order.boxes[from..to] {
            match boxes.last_mut() {
                Some(last) if left == last.1 => last.1 = right,
                Some(last) if right == last.0 => last.0 = left,
                _ => boxes.push((left, right)),
            }
        }
        boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut ranges: Vec<(f32, f32)> = Vec::new();
        for (left, right) in boxes {
            match ranges.last_mut() {
                Some((_, last_right)) if left - *last_right < MIN_GAP => {
                    *last_right = last_right.max(right);
                }
                _ => ranges.push((left, right)),
            }
        }

        ranges
    }

    /// Ближайшее к месту `x` место курсора.
    pub fn caret_at(&self, x: f32) -> usize {
        let stops = self.stops();
        let Some(order) = &self.layout.visual_order else {
            let right = stops.partition_point(|&stop| stop < x);
            let column = match (right.checked_sub(1), stops.get(right)) {
                (Some(left), Some(stop)) if x - stops[left] < stop - x => left,
                (Some(left), None) => left,
                _ => right,
            };

            return grapheme_start(stops, column);
        };
        // За краем текста - начало или конец строки, смотря с какой стороны её читают.
        let is_right_to_left = order.direction == Direction::RightToLeft;
        let (left_end, right_end) = match is_right_to_left {
            true => (order.boxes.len(), 0),
            false => (0, order.boxes.len()),
        };
        if x <= 0.0 {
            return left_end;
        }
        if x >= self.width() {
            return right_end;
        }
        let column = self.char_at(x);
        let (left, right) = order.boxes[column];
        let is_near_caret = (x - left < right - x) == (stops[column] == left);

        match is_near_caret {
            true => column,
            // Следующий символ с другим местом: у символов графемы оно общее.
            false => (column..order.boxes.len())
                .find(|&next| order.boxes[next] != order.boxes[column])
                .unwrap_or(order.boxes.len()),
        }
    }

    /// Символ, на который попадает место `x`; за концом строки - её последний символ.
    pub fn char_at(&self, x: f32) -> usize {
        let stops = self.stops();
        let Some(order) = &self.layout.visual_order else {
            let right = stops.partition_point(|&stop| stop <= x);
            let column = right.saturating_sub(1).min(stops.len().saturating_sub(2));

            return grapheme_start(stops, column);
        };
        let distance = |(left, right): (f32, f32)| (left - x).max(x - right).max(0.0);
        let visible = (order.boxes.iter().enumerate()).filter(|(_, it)| it.0 < it.1);
        let containing = visible.clone().find(|(_, it)| (it.0..it.1).contains(&x));
        let nearest = || visible.min_by(|(_, a), (_, b)| distance(**a).total_cmp(&distance(**b)));

        containing.or_else(nearest).map_or(0, |(column, _)| column)
    }

    /// Левый край места шириной `width`, раздвинутого перед символом `column` (`open_gap`).
    pub fn gap_left(&self, column: usize, width: f32) -> f32 {
        let edge = self.stops()[column.min(self.stops().len() - 1)];

        match self.is_right_to_left_at(column) {
            true => edge,
            false => edge - width,
        }
    }

    /// Читают ли справа налево символ `column`, а за последним - всю строку.
    pub fn is_right_to_left_at(&self, column: usize) -> bool {
        let Some(order) = &self.layout.visual_order else {
            return false;
        };
        match order.boxes.get(column) {
            Some(&(left, right)) => left < right && self.stops()[column] == right,
            None => order.direction == Direction::RightToLeft,
        }
    }
}

/// Байты, с которых начинаются графемы текста: резать его можно только там.
fn grapheme_starts(text: &str) -> Vec<usize> {
    let graphemes = cells::graphemes(text, 0, TAB_WIDTH);

    graphemes.map(|grapheme| grapheme.byte).collect()
}

/// Первый символ графемы, в которой стоит символ `column`. У всех символов графемы левый край один
/// и тот же.
fn grapheme_start(char_edges: &[f32], column: usize) -> usize {
    let left = char_edges.get(column).copied().unwrap_or(f32::INFINITY);

    char_edges[..column.min(char_edges.len())].partition_point(|&edge| edge < left)
}

/// Места символов ближе этого друг к другу - одно место.
const MIN_GAP: f32 = 0.01;

/// На сколько сдвигают раздвинутые места `gaps`: каждое - откуда и ширина.
struct Shifts<T>(Vec<(T, f32)>);

impl<T: PartialOrd> Shifts<T> {
    fn new(gaps: impl Iterator<Item = (T, f32)>) -> Self {
        let mut shifts: Vec<(T, f32)> = gaps.collect();
        shifts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
        let mut total = 0.0;
        for (_, shift) in &mut shifts {
            total += *shift;
            *shift = total;
        }

        Shifts(shifts)
    }

    fn at(&self, place: T) -> f32 {
        let index = self.0.partition_point(|(from, _)| *from <= place);

        index.checked_sub(1).map_or(0.0, |index| self.0[index].1)
    }

    fn total(&self) -> f32 {
        self.0.last().map_or(0.0, |(_, shift)| *shift)
    }
}

impl Line {
    /// Раздвигает перед каждым символом из `gaps` место этой ширины. Курсор перед таким символом
    /// стоит после раздвинутого.
    fn open_gaps(&mut self, gaps: &[(usize, f32)]) {
        let last = self.stops().len() - 1;
        let columns = Shifts::new(
            gaps.iter()
                .map(|&(column, width)| (column.min(last), width)),
        );
        let starts: Vec<usize> = self.text.char_indices().map(|(byte, _)| byte).collect();
        let column_of = |glyph: &LayoutGlyph| starts.partition_point(|&byte| byte < glyph.start);
        let LaidOutLine {
            glyphs,
            char_edges,
            visual_order,
            width,
            ..
        } = &mut self.layout;
        *width += columns.total();
        let char_edges = Arc::make_mut(char_edges);
        let Some(order) = visual_order else {
            for (column, edge) in char_edges.iter_mut().enumerate() {
                *edge += columns.at(column);
            }
            for glyph in glyphs {
                glyph.x += columns.at(column_of(glyph));
            }

            return;
        };
        // В переставленной строке сдвигается то, что стоит на экране правее.
        let places = Shifts::new(
            gaps.iter()
                .map(|&(column, width)| (char_edges[column.min(last)] - MIN_GAP, width)),
        );
        let end_shift = match order.direction {
            Direction::LeftToRight => places.total(),
            Direction::RightToLeft => 0.0,
        };
        let boxes = Arc::make_mut(&mut order.boxes);
        for glyph in glyphs {
            glyph.x += places.at(boxes[column_of(glyph)].0);
        }
        let shifts = boxes.iter().map(|&(left, _)| places.at(left));
        for (edge, shift) in char_edges.iter_mut().zip(shifts.chain([end_shift])) {
            *edge += shift;
        }
        for (left, right) in boxes {
            let shift = places.at(*left);
            (*left, *right) = (*left + shift, *right + shift);
        }
    }
}

/// Строки равны, если равны их текст, края символов и глифы: у заглушки и у глифа из шрифта системы
/// места в сетке кода одни и те же.
impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.layout.char_edges == other.layout.char_edges
            && self.layout.visual_order == other.layout.visual_order
            && self.layout.glyph_ids().eq(other.layout.glyph_ids())
    }
}

impl Debug for Line {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        self.text.fmt(f)
    }
}

/// Как разложена строка: начертание, табы, направление строки с письмом справа налево,
/// масштаб интерфейса и размер кода.
type LineStyleKey = (Face, Tabs, Option<Direction>, u32, u32);

/// Разложенные строки по тексту: каждая с номером кадра, которому она понадобилась последней.
type Lines = HashMap<Box<str>, (Arc<Line>, u64)>;

/// Места, раздвинутые в строке: перед каким символом и ширина в битах `f32`.
type Gaps = Box<[(usize, u32)]>;

/// Раздвинутая строка, исходная и номер кадра, которому она понадобилась последней.
struct SpreadLine {
    line: Arc<Line>,
    /// Пока исходная строка жива, её адрес не достанется другой.
    source: Arc<Line>,
    used_at: u64,
}

/// Строка с письмом справа налево, которая раскладывается по видимым частям.
struct OrderedLine {
    /// Пока порядок строки жив, его адрес не достанется другому.
    places: OrderedPlaces,
    /// Разложенные части: их ячейки, строка и номер кадра, которому она понадобилась последней.
    parts: Vec<(Range<usize>, Arc<Line>, u64)>,
}

/// Строка образца: семейство, кегль и высота строки в битах `f32`, текст.
type SampleKey = (Box<str>, u32, u32, Box<str>);

struct Inner {
    system: FontSystem,
    chosen_code_font: CodeFontChoice,
    /// Действующий шрифт кода: выбранный, а пока он не найден - встроенный.
    code_face: CodeFace,
    /// Пришли ли шрифты системы. До этого неизвестно, есть ли среди них выбранный.
    has_system_fonts: bool,
    /// Сколько раз сменились шрифты и сколько раз из них приходили шрифты системы.
    version: u32,
    system_version: u32,
    /// Шрифты образцов в списке выбора; `None` - семейство не подходит.
    sample_faces: HashMap<Box<str>, Option<CodeFace>>,
    /// Разложенные образцы: каждый с номером кадра, которому он понадобился последним.
    samples: HashMap<SampleKey, (Arc<Line>, u64)>,
    /// Разложенные строки по виду, а внутри вида - по тексту.
    lines_by_style: HashMap<LineStyleKey, Lines>,
    /// Раздвинутые строки по адресу исходной и раздвинутым местам. Кадры сравнивают строки по
    /// адресу, поэтому одинаковая строка должна быть одной и той же.
    spread_lines: HashMap<(usize, Gaps), SpreadLine>,
    /// Строки, разложенные по частям: по адресу порядка, масштабу интерфейса и размеру кода.
    ordered_lines: HashMap<(usize, u32, u32), OrderedLine>,
    frame: u64,
}

impl Inner {
    /// Выбранный шрифт кода, а если его нет - встроенный.
    fn find_code_face(&mut self) -> CodeFace {
        let chosen_face = CodeFace::find(&mut self.system, &self.chosen_code_font.family);

        chosen_face.unwrap_or_else(|| CodeFace::built_in(&mut self.system))
    }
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
        let mut system = own_fonts();
        let code_face = CodeFace::built_in(&mut system);

        Fonts {
            inner: RefCell::new(Inner {
                system,
                chosen_code_font: CodeFontChoice::default(),
                code_face,
                has_system_fonts: false,
                version: 0,
                system_version: 0,
                sample_faces: HashMap::new(),
                samples: HashMap::new(),
                lines_by_style: HashMap::new(),
                spread_lines: HashMap::new(),
                ordered_lines: HashMap::new(),
                frame: 0,
            }),
        }
    }

    /// Добавляет шрифты системы запасными: в них ищутся эмодзи, CJK и письменности, которых нет во
    /// встроенных. Среди них же ищется выбранный шрифт кода.
    pub fn system(&mut self, database: &FontDatabase) {
        let inner = self.inner.get_mut();
        add_system(&mut inner.system, database);
        inner.has_system_fonts = true;
        inner.code_face = inner.find_code_face();
        inner.version += 1;
        inner.system_version += 1;
        inner.lines_by_style.clear();
        inner.spread_lines.clear();
        inner.ordered_lines.clear();
        inner.sample_faces.clear();
        inner.samples.clear();
    }

    /// Делает выбранным шрифт кода `choice`; возвращает, другим ли стал вид кода. Ненайденный
    /// шрифт остаётся выбранным: он начнёт действовать, когда найдётся.
    pub fn choose_code_font(&mut self, choice: CodeFontChoice) -> bool {
        let inner = self.inner.get_mut();
        if inner.chosen_code_font == choice {
            return false;
        }
        inner.chosen_code_font = choice;
        inner.code_face = inner.find_code_face();
        inner.version += 1;
        // Строки шрифта интерфейса остаются прежними.
        inner
            .lines_by_style
            .retain(|(face, ..), _| !face.is_code_font());
        inner.spread_lines.clear();
        inner.ordered_lines.clear();

        true
    }

    pub fn code_font_status(&self) -> CodeFontStatus {
        let inner = self.inner.borrow();

        CodeFontStatus {
            is_missing: inner.has_system_fonts
                && *inner.code_face.family != *inner.chosen_code_font.family,
            supports_ligatures: inner.code_face.supports_ligatures(),
        }
    }

    /// Номер вида шрифтов: он другой, когда сменились шрифт кода, лигатуры или шрифты системы.
    pub fn version(&self) -> u32 {
        self.inner.borrow().version
    }

    /// Номер набора шрифтов системы: пока он прежний, прежние и найденные `code_font_search`.
    pub fn system_version(&self) -> u32 {
        self.inner.borrow().system_version
    }

    /// Высота строки кода при масштабе 1.
    pub fn code_line(&self) -> f32 {
        self.inner.borrow().code_face.line_height
    }

    /// Поиск моноширинных шрифтов среди известных сейчас.
    pub fn code_font_search(&self) -> CodeFontSearch {
        CodeFontSearch::new(&self.inner.borrow().system)
    }

    /// Образец `text`, написанный семейством `family` с лигатурами: кегль и высота строки `size`
    /// при масштабе 1. Если семейство не подходит, образец написан шрифтом кода.
    pub fn sample(&self, family: &str, size: (f32, f32), text: &str, scale: Scale) -> Arc<Line> {
        let Inner {
            system,
            code_face,
            sample_faces,
            samples,
            frame,
            ..
        } = &mut *self.inner.borrow_mut();
        let (font_size, line_height) = (size.0 * scale.ui, size.1 * scale.ui);
        let key = (
            family.into(),
            font_size.to_bits(),
            line_height.to_bits(),
            text.into(),
        );
        let (line, used_at) = samples.entry(key).or_insert_with(|| {
            count_laid_line();
            let sample_face = (sample_faces.entry(family.into()))
                .or_insert_with(|| CodeFace::find(system, family));
            let face = sample_face.as_ref().unwrap_or(code_face);
            let font = Font {
                code_face: Some(face),
                has_ligatures: true,
                size: font_size,
                line: line_height.round(),
                weight: face.weight.0,
                tabs: Tabs {
                    width: TAB_WIDTH,
                    start_cell: 0,
                },
            };
            let line = Line {
                layout: shape_font(system, text, font, None),
                text: text.into(),
            };

            (Arc::new(line), *frame)
        });
        *used_at = *frame;

        Arc::clone(line)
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
        let last_frame = inner.frame;
        inner.spread_lines.retain(|_, it| it.used_at >= last_frame);
        (inner.samples).retain(|_, (_, used_at)| *used_at >= last_frame);
        inner.ordered_lines.retain(|_, line| {
            line.parts.retain(|(.., used_at)| *used_at >= last_frame);

            !line.parts.is_empty()
        });
        inner.frame += 1;
    }

    /// Строка `line`, в которой перед каждым символом из `gaps` раздвинуто место этой ширины.
    pub fn spread(&self, line: &Arc<Line>, gaps: &[(usize, f32)]) -> Arc<Line> {
        if gaps.is_empty() {
            return Arc::clone(line);
        }
        let Inner {
            spread_lines,
            frame,
            ..
        } = &mut *self.inner.borrow_mut();
        let key_gaps = gaps
            .iter()
            .map(|&(column, width)| (column, width.to_bits()));
        let key = (Arc::as_ptr(line).addr(), key_gaps.collect());
        let spread_line = spread_lines.entry(key).or_insert_with(|| {
            let mut spread_line = Line::clone(line);
            spread_line.open_gaps(gaps);

            SpreadLine {
                line: Arc::new(spread_line),
                source: Arc::clone(line),
                used_at: *frame,
            }
        });
        debug_assert!(Arc::ptr_eq(&spread_line.source, line));
        spread_line.used_at = *frame;

        Arc::clone(&spread_line.line)
    }

    /// Строка `text`, разложенная начертанием `face`.
    pub fn lay(&self, face: Face, text: &str, scale: Scale) -> Arc<Line> {
        let direction = line_direction(text);

        let tabs = Tabs {
            width: TAB_WIDTH,
            start_cell: 0,
        };

        self.lay_in_direction((face, tabs, direction), text, scale)
    }

    /// Часть `text` строки кода, начатая с её ячейки `start_cell`; таб тянется до ячейки, кратной
    /// `tab_width`. `direction` - направление
    /// строки, в которой есть письмо справа налево; `None` - символы стоят в своём порядке.
    pub fn lay_code(
        &self,
        text: &str,
        (tab_width, start_cell, direction): (usize, usize, Option<Direction>),
        scale: Scale,
    ) -> Arc<Line> {
        // Без табов строка не зависит от того, где начинается.
        let start_cell = match text.contains('\t') {
            true => start_cell % tab_width,
            false => 0,
        };
        let tabs = Tabs {
            width: tab_width,
            start_cell,
        };

        self.lay_in_direction((Face::Code, tabs, direction), text, scale)
    }

    /// Строка кода с порядком `order`, в которой разложены только глифы ячеек `cells`. Места есть у
    /// всех её символов.
    pub fn lay_visible(
        &self,
        order: &Arc<LineOrder>,
        cells: Range<usize>,
        scale: Scale,
    ) -> Arc<Line> {
        let cell = self.cell(scale);
        let Inner {
            system,
            code_face,
            ordered_lines,
            frame,
            ..
        } = &mut *self.inner.borrow_mut();
        let scale = Scale {
            code_line: code_face.line_height,
            ..scale
        };
        let key = (
            Arc::as_ptr(order).addr(),
            scale.ui.to_bits(),
            scale.code.to_bits(),
        );
        let ordered_line = ordered_lines.entry(key).or_insert_with(|| OrderedLine {
            places: OrderedPlaces::new(order, cell),
            parts: Vec::new(),
        });
        let mut parts = ordered_line.parts.iter_mut();
        if let Some((_, line, used_at)) = parts.find(|(it, ..)| *it == cells) {
            *used_at = *frame;

            return Arc::clone(line);
        }
        count_laid_line();
        let places = &ordered_line.places;
        let line = Arc::new(Line {
            layout: shape_visible(system, places, &cells, code_face, scale),
            text: Arc::clone(&order.text),
        });
        (ordered_line.parts).push((cells, Arc::clone(&line), *frame));

        line
    }

    fn lay_in_direction(
        &self,
        (face, tabs, direction): (Face, Tabs, Option<Direction>),
        text: &str,
        scale: Scale,
    ) -> Arc<Line> {
        let Inner {
            system,
            chosen_code_font,
            code_face,
            lines_by_style,
            frame,
            ..
        } = &mut *self.inner.borrow_mut();
        // Вид с новой высотой строки публикуется позже, чем сменился шрифт.
        let scale = Scale {
            code_line: code_face.line_height,
            ..scale
        };
        let style = (
            face,
            tabs,
            direction,
            scale.ui.to_bits(),
            scale.code.to_bits(),
        );
        let lines = lines_by_style.entry(style).or_default();
        if let Some((line, used_at)) = lines.get_mut(text) {
            *used_at = *frame;

            return Arc::clone(line);
        }
        count_laid_line();
        let line = Arc::new(Line {
            layout: shape_at(
                system,
                text,
                (face, tabs, direction),
                (code_face, chosen_code_font.has_ligatures),
                scale,
            ),
            text: text.into(),
        });
        lines.insert(text.into(), (Arc::clone(&line), *frame));

        line
    }

    pub fn width(&self, face: Face, text: &str, scale: Scale) -> f32 {
        self.lay(face, text, scale).width()
    }

    /// Строка `text`, укороченная с многоточием на конце до ширины `max_width`; пустая, если не
    /// помещается и многоточие. Подходящая длина ищется делением пополам.
    pub fn fit(&self, face: Face, text: &str, max_width: f32, scale: Scale) -> Arc<Line> {
        let full_line = self.lay(face, text, scale);
        if full_line.width() <= max_width {
            return full_line;
        }
        if self.width(face, "…", scale) > max_width {
            return self.lay(face, "", scale);
        }
        let starts = grapheme_starts(text);
        let shortened =
            |count: usize| self.lay(face, &format!("{}…", &text[..starts[count]]), scale);
        let (mut fitting_count, mut excess_count) = (0, starts.len());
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
    /// важен конец. Пустая, если не помещается и многоточие.
    pub fn fit_start(&self, face: Face, text: &str, max_width: f32, scale: Scale) -> Arc<Line> {
        let full_line = self.lay(face, text, scale);
        if full_line.width() <= max_width {
            return full_line;
        }
        if self.width(face, "…", scale) > max_width {
            return self.lay(face, "", scale);
        }
        let starts = grapheme_starts(text);
        let line_from = |from: usize| {
            let rest = starts.get(from).map_or("", |&byte| &text[byte..]);
            self.lay(face, &format!("…{rest}"), scale)
        };
        let (mut excess_start, mut fitting_start) = (0, starts.len());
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
                let line = fonts.lay_code(text, (tab_width, 0, None), Scale::DEFAULT);
                let cells: Vec<f32> = (line.stops().iter())
                    .map(|stop| (stop / cell).round())
                    .collect();
                let tab_end = tab_width as f32;
                assert_eq!(cells, [0.0, 1.0, tab_end, tab_end + 1.0], "{text:?}");
            }
        }
    }

    /// В части строки табы стоят там же, где в целой строке.
    #[test]
    fn tab_of_a_line_part_is_counted_from_the_line_start() {
        let fonts = Fonts::new();
        for text in ["a\tb\t漢c", "a\tb\tc", "\t\tя"] {
            for start_cell in 0..9 {
                let part = fonts.lay_code(text, (4, start_cell, None), Scale::DEFAULT);
                let line = format!("{}{text}", " ".repeat(start_cell));
                let full_line = fonts.lay_code(&line, (4, 0, None), Scale::DEFAULT);
                let start = start_cell as f32;
                let expected = in_cells(&fonts, &full_line.stops()[start_cell..]);
                let expected: Vec<f32> = expected.iter().map(|cell| cell - start).collect();
                assert_eq!(
                    in_cells(&fonts, part.stops()),
                    expected,
                    "{text:?} {start_cell}"
                );
                assert_eq!(
                    part.layout.glyphs.len(),
                    full_line.layout.glyphs.len() - start_cell
                );
            }
        }
    }

    /// Края в ячейках.
    fn in_cells(fonts: &Fonts, edges: &[f32]) -> Vec<f32> {
        let cell = fonts.cell(Scale::DEFAULT);

        edges.iter().map(|edge| (edge / cell).round()).collect()
    }

    #[test]
    fn right_to_left_line_places_carets_and_letters_by_reading_order() {
        let fonts = Fonts::new();
        let line = fonts.lay(Face::Code, "ab אבג", Scale::DEFAULT);
        assert!(line.is_reordered());
        assert_eq!(
            in_cells(&fonts, line.stops()),
            [0.0, 1.0, 2.0, 6.0, 5.0, 4.0, 6.0]
        );
        let ranges = |from, to| -> Vec<Vec<f32>> {
            let ranges = line.char_ranges(from, to).into_iter();

            ranges
                .map(|(left, right)| in_cells(&fonts, &[left, right]))
                .collect()
        };
        assert_eq!(ranges(0, 4), [[0.0, 3.0], [5.0, 6.0]]);
        assert_eq!(ranges(0, 99), [[0.0, 6.0]]);
        assert_eq!(ranges(5, 5), [[4.0, 4.0]], "у пустого отрезка есть место");
        let char_box = |index| {
            let (left, right) = line.char_box(index);

            in_cells(&fonts, &[left, right])
        };
        assert_eq!(char_box(1), [1.0, 2.0]);
        assert_eq!(char_box(3), [5.0, 6.0]);
        let latin = fonts.lay(Face::Code, "abc", Scale::DEFAULT);
        assert_eq!(latin.char_box(1), (latin.stops()[1], latin.stops()[2]));
        // Место символа не зависит от направления.
        for (index, glyph) in line.layout.glyphs.iter().enumerate() {
            let (left, right) = line.char_box(index);
            let middle = glyph.x + glyph.w / 2.0;
            assert!((left..right).contains(&middle), "{index}: {middle}");
        }
        // Тот же текст в порядке символов.
        let plain = fonts.lay_code("ab אבג", (TAB_WIDTH, 0, None), Scale::DEFAULT);
        assert!(!plain.is_reordered() && plain != line);
        assert_eq!(
            in_cells(&fonts, plain.stops()),
            [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        );
    }

    #[test]
    fn point_finds_the_caret_and_the_letter_in_a_plain_line() {
        let fonts = Fonts::new();
        let cell = fonts.cell(Scale::DEFAULT);
        // Ячейки: "a" - 0, "漢" - 1-2, "e" с ударением - 3, "b" - 4.
        let line = fonts.lay(Face::Code, "a漢e\u{301}b", Scale::DEFAULT);
        let carets = [-1.0, 0.0, 0.4, 0.6, 1.9, 2.1, 3.4, 3.6, 4.4, 4.6, 9.0];
        let carets = carets.map(|x| line.caret_at(x * cell));
        assert_eq!(carets, [0, 0, 0, 1, 1, 2, 2, 4, 4, 5, 5]);
        let letters = [-1.0, 0.0, 0.9, 1.1, 2.9, 3.5, 4.5, 9.0].map(|x| line.char_at(x * cell));
        assert_eq!(letters, [0, 0, 0, 1, 1, 2, 4, 4]);
        assert_eq!(line.char_at(line.stops()[1]), 1, "край принадлежит правому");
        assert_eq!(fonts.lay(Face::Code, "", Scale::DEFAULT).caret_at(5.0), 0);
        let end = line.width();
        assert_eq!(line.char_ranges(1, 99), [(line.stops()[1], end)]);
        assert_eq!(line.char_ranges(99, 99), [(end, end)]);
    }

    #[test]
    fn point_finds_the_caret_and_the_letter_in_a_reordered_line() {
        let fonts = Fonts::new();
        let cell = fonts.cell(Scale::DEFAULT);
        let mixed = fonts.lay(Face::Code, "ab אבג", Scale::DEFAULT);
        let carets = [-1.0, 0.4, 0.6, 3.4, 3.6, 5.4, 5.6, 9.0].map(|x| mixed.caret_at(x * cell));
        assert_eq!(carets, [0, 0, 1, 6, 5, 4, 3, 6]);
        let letters = [-1.0, 0.5, 3.5, 5.5, 9.0].map(|x| mixed.char_at(x * cell));
        assert_eq!(letters, [0, 0, 5, 3, 3]);
        assert_eq!(mixed.char_at(-0.1 * cell), 0);
        assert_eq!(mixed.char_ranges(99, 99), [(mixed.width(), mixed.width())]);
        // Строку справа налево начинает правый край.
        let reversed_line = fonts.lay(Face::Code, "אב", Scale::DEFAULT);
        let carets = [-1.0, 0.4, 0.6, 1.6, 9.0].map(|x| reversed_line.caret_at(x * cell));
        assert_eq!(carets, [2, 2, 1, 0, 0]);
        // Буква со знаком - одно место.
        let marked = fonts.lay(Face::Code, "שׁל", Scale::DEFAULT);
        let carets = [0.4, 0.6, 1.4, 1.6].map(|x| marked.caret_at(x * cell));
        assert_eq!(carets, [3, 2, 2, 0]);
    }

    /// Глифы и места части строки - те же, что у разложенной целиком.
    #[test]
    fn visible_part_of_a_long_line_looks_like_the_whole_one() {
        let mut fonts = Fonts::new();
        let words = "abc(שלום) 12.5 -> שׁל\tمرحبا [1,2] 漢 ж\u{2029}<ב> ";
        for text in [words.repeat(20), format!("א {}", words.repeat(20))] {
            let direction = pepe_core::bidi::direction(text.chars());
            let order = Arc::new(LineOrder::new((&*text).into(), 4, direction));
            let full_line = fonts.lay_code(&text, (4, 0, Some(direction)), Scale::DEFAULT);
            let cell = fonts.cell(Scale::DEFAULT);
            for start in [0, 64, 448, 5000] {
                let cells = start..start + 128;
                let part = fonts.lay_visible(&order, cells.clone(), Scale::DEFAULT);
                assert_eq!(part.stops(), full_line.stops());
                assert_eq!(part.layout.visual_order, full_line.layout.visual_order);
                assert_eq!(part.width(), full_line.width());
                assert_eq!(part.baseline(), full_line.baseline());
                let places = |line: &Line| -> Vec<(usize, usize, u16, i32)> {
                    let shown_range = cells.start as f32 * cell..cells.end as f32 * cell;
                    let shown_glyphs = (line.layout.glyphs.iter())
                        .filter(|glyph| shown_range.contains(&(glyph.x + glyph.w / 2.0)))
                        .map(|glyph| {
                            let x = (glyph.x * 8.0).round() as i32;

                            (glyph.start, glyph.end, glyph.glyph_id, x)
                        });

                    shown_glyphs.collect()
                };
                assert_eq!(places(&part), places(&full_line), "{start}");
                assert_eq!(places(&part).is_empty(), start == 5000);
                assert!(part.layout.glyphs.len() < full_line.layout.glyphs.len());
                let again = fonts.lay_visible(&order, cells, Scale::DEFAULT);
                assert!(Arc::ptr_eq(&part, &again));
            }
            // Часть, которая не понадобилась в прошлом кадре, забывается.
            fonts.next_frame();
            fonts.next_frame();
            assert!(fonts.inner.get_mut().ordered_lines.is_empty());
        }
    }

    /// Несколько мест раздвигаются так же, как по одному.
    #[test]
    fn gaps_opened_at_once_are_those_opened_one_by_one() {
        let fonts = Fonts::new();
        let cell = fonts.cell(Scale::DEFAULT);
        for text in ["abcdef", "ab אבג cd", "אב ab גד"] {
            let line = fonts.lay(Face::Code, text, Scale::DEFAULT);
            let gaps = [(1, cell), (4, 3.0 * cell), (4, cell), (99, 2.0 * cell)];
            let mut at_once = Line::clone(&line);
            at_once.open_gaps(&gaps);
            let mut one_by_one = Line::clone(&line);
            for gap in gaps {
                one_by_one.open_gaps(&[gap]);
            }
            let count = text.chars().count();
            let boxes = |line: &Line| -> Vec<f32> {
                let edges = (0..count).map(|index| line.char_box(index).0);

                in_cells(&fonts, &edges.collect::<Vec<_>>())
            };
            assert_eq!(
                in_cells(&fonts, at_once.stops()),
                in_cells(&fonts, one_by_one.stops())
            );
            assert_eq!(boxes(&at_once), boxes(&one_by_one));
        }
    }

    #[test]
    fn gap_opens_on_the_reading_side_of_its_letter() {
        let fonts = Fonts::new();
        let cell = fonts.cell(Scale::DEFAULT);
        let open = |text: &str, column: usize| {
            let mut line = Line::clone(&fonts.lay(Face::Code, text, Scale::DEFAULT));
            line.open_gaps(&[(column, 2.0 * cell)]);
            let gap = line.gap_left(column, 2.0 * cell);

            (in_cells(&fonts, line.stops()), (gap / cell).round(), line)
        };
        let (stops, gap, line) = open("abc", 1);
        assert_eq!((stops, gap), (vec![0.0, 3.0, 4.0, 5.0], 1.0));
        assert_eq!((line.width() / cell).round(), 5.0);
        let (stops, gap, line) = open("אבג", 1);
        assert_eq!((stops, gap), (vec![5.0, 2.0, 1.0, 0.0], 2.0));
        assert_eq!((line.width() / cell).round(), 5.0);
        // В конце строки справа налево место раздвигается слева от неё.
        let (stops, gap, _) = open("אב", 2);
        assert_eq!((stops, gap), (vec![4.0, 3.0, 0.0], 0.0));
        // За концом строки - то же, что в её конце.
        assert_eq!(open("ab", 99).1, 2.0);
        assert_eq!(open("אב", 99).0, open("אב", 2).0);
        // Глифы и места букв едут вместе.
        let shifts = |text: &str, column| -> (Vec<f32>, Vec<f32>) {
            let (_, _, line) = open(text, column);
            let old_line = fonts.lay(Face::Code, text, Scale::DEFAULT);
            let glyphs = line.layout.glyphs.iter().zip(&old_line.layout.glyphs);
            let glyph_shifts = glyphs.map(|(glyph, old_glyph)| glyph.x - old_glyph.x);
            let box_shifts = (0..text.chars().count()).map(|index| {
                let ((left, right), old_box) = (line.char_box(index), old_line.char_box(index));
                let width_change = (right - left) - (old_box.1 - old_box.0);
                assert!(!line.is_reordered() || width_change.abs() < MIN_GAP);

                left - old_box.0
            });

            (
                in_cells(&fonts, &glyph_shifts.collect::<Vec<_>>()),
                in_cells(&fonts, &box_shifts.collect::<Vec<_>>()),
            )
        };
        assert_eq!(shifts("אבג", 1), (vec![2.0, 0.0, 0.0], vec![2.0, 0.0, 0.0]));
        assert_eq!(shifts("abc", 2).0, [0.0, 0.0, 2.0]);
        assert_eq!(shifts("ab אב", 1).1, [0.0, 2.0, 2.0, 2.0, 2.0]);
        // У символа без ширины направления нет: место раздвигается слева от курсора.
        let line = fonts.lay(Face::Code, "א\u{200f}a", Scale::DEFAULT);
        assert!(line.is_right_to_left_at(0) && !line.is_right_to_left_at(1));
        assert!(!line.is_right_to_left_at(2) && line.is_right_to_left_at(3));
    }

    #[test]
    fn lines_are_equal_when_they_look_the_same() {
        let (fonts, other_fonts) = (Fonts::new(), Fonts::new());
        let lay = |fonts: &Fonts, text: &str| fonts.lay(Face::Code, text, Scale::DEFAULT);
        assert_eq!(lay(&fonts, "אb"), lay(&other_fonts, "אb"));
        assert_ne!(lay(&fonts, "ab"), lay(&fonts, "ac"));
        let line = lay(&fonts, "ab");
        assert_ne!(line, fonts.spread(&line, &[(1, 5.0)]));
    }

    #[test]
    fn brackets_are_mirrored_inside_right_to_left_text() {
        let fonts = Fonts::new();
        let glyph = |line: &Line, index: usize| line.layout.glyphs[index].glyph_id;
        let brackets = fonts.lay(Face::Code, "()", Scale::DEFAULT);
        let reversed_line = fonts.lay(Face::Code, "א(ב)", Scale::DEFAULT);
        assert_eq!(glyph(&reversed_line, 1), glyph(&brackets, 1));
        assert_eq!(glyph(&reversed_line, 3), glyph(&brackets, 0));
        let mixed = fonts.lay(Face::Code, "a(b) א", Scale::DEFAULT);
        assert_eq!(
            glyph(&mixed, 1),
            glyph(&brackets, 0),
            "слева направо - как есть"
        );
    }

    #[test]
    fn interface_label_has_carets_at_the_reading_edges() {
        let fonts = Fonts::new();
        let line = fonts.lay(Face::Body, "אבג", Scale::DEFAULT);
        let stops = line.stops();
        assert_eq!((stops[0], stops[3]), (line.width(), 0.0));
        assert!(stops.is_sorted_by(|a, b| a > b), "{stops:?}");
        let mixed = fonts.lay(Face::Body, "ab אב", Scale::DEFAULT);
        assert_eq!(mixed.stops()[3], mixed.width());
        assert_eq!(mixed.stops()[5], mixed.width());
        assert!(mixed.stops()[4] < mixed.width());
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
    fn spread_line_is_one_while_it_is_shown() {
        let mut fonts = Fonts::new();
        let cell = fonts.cell(Scale::DEFAULT);
        let line = fonts.lay(Face::Code, "abc", Scale::DEFAULT);
        assert!(Arc::ptr_eq(&fonts.spread(&line, &[]), &line));
        let gaps = [(1, cell), (2, 2.0 * cell)];
        let spread_line = fonts.spread(&line, &gaps);
        assert_eq!(in_cells(&fonts, spread_line.stops()), [0.0, 2.0, 5.0, 6.0]);
        for _ in 0..3 {
            fonts.next_frame();
            assert!(Arc::ptr_eq(&fonts.spread(&line, &gaps), &spread_line));
        }
        assert!(!Arc::ptr_eq(&fonts.spread(&line, &gaps[..1]), &spread_line));
        // Не показанная в прошлом кадре забыта.
        fonts.next_frame();
        fonts.next_frame();
        assert!(!Arc::ptr_eq(&fonts.spread(&line, &gaps), &spread_line));
    }

    #[test]
    fn long_label_is_cut_to_the_room() {
        let fonts = Fonts::new();
        let fit_end =
            |max_width| fonts.fit(Face::Body, "длинная подпись", max_width, Scale::DEFAULT);
        let full_line = fit_end(1000.0);
        assert_eq!(full_line.text(), "длинная подпись");
        let cut_line = fit_end(full_line.width() / 2.0);
        assert!(cut_line.text().ends_with('…') && cut_line.width() <= full_line.width() / 2.0);
        assert!(cut_line.text().chars().count() > 4);
        let fit_start = |max_width| {
            fonts.fit_start(Face::Body, "src/длинный/путь.rs", max_width, Scale::DEFAULT)
        };
        let full_line = fit_start(1000.0);
        assert_eq!(full_line.text(), "src/длинный/путь.rs");
        let cut_line = fit_start(full_line.width() / 2.0);
        assert!(cut_line.text().starts_with('…') && cut_line.text().ends_with("путь.rs"));
        assert!(cut_line.width() <= full_line.width() / 2.0);
        let ellipsis_width = fonts.width(Face::Body, "…", Scale::DEFAULT);
        assert_eq!(fit_start(ellipsis_width).text(), "…");
        assert_eq!(fit_end(ellipsis_width).text(), "…");
        for no_room in [ellipsis_width - 0.1, 0.0, -8.0] {
            assert_eq!(
                (fit_start(no_room).text(), fit_end(no_room).text()),
                ("", "")
            );
        }
        // Знак из нескольких символов не режется.
        for width in 0..60 {
            let cut_line = fonts.fit(
                Face::Body,
                "👍\u{1f3fd}👍\u{1f3fd}",
                width as f32,
                Scale::DEFAULT,
            );
            assert_eq!(
                cut_line.text().matches('👍').count(),
                cut_line.text().matches('\u{1f3fd}').count()
            );
        }
    }
}
