//! Надпись - текст, разложенный в свою рамку. Как переносить строки и где ставить многоточие,
//! решается только здесь: место рисования выбирает рамку и правило переполнения.

use std::{collections::HashMap, ops::Range, sync::Arc};

use pepe_core::{TAB_WIDTH, cells::graphemes};

use super::{DrawList, Face, Fonts, Item, Line, LineColors, PixelRect, Rect, Scale};
use crate::{
    text::{UiLanguage, language},
    theme::ROMAN,
};

const ELLIPSIS: &str = "…";

/// Что делать с текстом, которому мало рамки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Одна строка, лишнее в конце заменяет многоточие.
    CutEnd,
    /// Одна строка, лишнее в начале заменяет многоточие: у путей важен конец.
    CutStart,
    /// Слова переносятся на следующую строку, слово шире рамки режется по графемам, `\n` начинает
    /// строку. Если строк больше, чем входит в рамку, последняя кончается многоточием.
    Wrap,
    /// Строка сдвигается под рамкой, которая совпадает с окном прокрутки (`ClipKind::Viewport`):
    /// лишнее отрезает растр.
    Scroll,
    /// Рамки у надписи ещё нет: ею считается видимая часть области. Только для мест рисования,
    /// которые ещё пишут строку от точки.
    Unbounded,
}

/// Готовая надпись. Сделать её можно только раскладкой: `Fonts::label`, `Fonts::label_runs`,
/// `Label::scrolled`. Между кадрами её не хранят: раскладки помнит кэш шрифтов.
#[derive(Clone, Debug)]
pub struct Label {
    text: LabelText,
    /// Рамка в координатах области; у `Fit::Unbounded` её нет.
    frame: Option<Rect>,
    fit: Fit,
}

#[derive(Clone, Debug)]
enum LabelText {
    /// Строка, разложенная заранее, и её место в области.
    Line(Arc<Line>, (f32, i32)),
    /// Строки, места которых отсчитаны от угла рамки.
    Rows(Arc<LaidText>),
}

/// Текст, разложенный по строкам. Он не зависит от места рамки, поэтому хранится в кэше.
#[derive(Debug)]
pub(super) struct LaidText {
    pieces: Vec<Piece>,
    width: f32,
    height: usize,
    /// Весь текст, если показан не весь.
    full_text: Option<Arc<str>>,
}

impl LaidText {
    /// Ставит строку `row` под остальными.
    fn add(&mut self, row: LaidText) {
        let top = self.height as i32;
        self.width = self.width.max(row.width);
        self.height += row.height;
        self.pieces
            .extend(row.pieces.into_iter().map(|piece| Piece {
                at: (piece.at.0, top + piece.at.1),
                ..piece
            }));
    }
}

/// Кусок строки надписи: часть участка `run`, набранная его начертанием.
#[derive(Debug)]
struct Piece {
    line: Arc<Line>,
    at: (f32, i32),
    run: usize,
}

impl Label {
    /// Строка `line` в точке `at` окна прокрутки размера `size`: рамка надписи - всё окно.
    pub fn scrolled(line: &Arc<Line>, at: (f32, i32), size: (usize, usize)) -> Self {
        let frame = Rect {
            left: 0.0,
            top: 0,
            width: size.0 as f32,
            height: size.1,
        };

        Label {
            text: LabelText::Line(Arc::clone(line), at),
            frame: Some(frame),
            fit: Fit::Scroll,
        }
    }

    /// Строка `line` от точки `at` без рамки.
    pub(super) fn unbounded(line: &Arc<Line>, at: (f32, i32)) -> Self {
        Label {
            text: LabelText::Line(Arc::clone(line), at),
            frame: None,
            fit: Fit::Unbounded,
        }
    }

    /// Та же надпись в рамке по её тексту с левым верхним углом `corner`: так ставят надпись, по
    /// размеру которой подобрали место. У `Fit::Scroll` рамка другой не бывает.
    pub fn moved_to(self, corner: (f32, i32)) -> Self {
        debug_assert_ne!(self.fit, Fit::Scroll);
        let frame = Rect {
            left: corner.0,
            top: corner.1,
            width: self.width(),
            height: self.height(),
        };

        Label {
            frame: Some(frame),
            ..self
        }
    }

    /// Ширина самой длинной строки.
    pub fn width(&self) -> f32 {
        match &self.text {
            LabelText::Line(line, _) => line.width(),
            LabelText::Rows(rows) => rows.width,
        }
    }

    /// Высота всех строк; у строки в окне прокрутки - высота окна. Раскладка в очень высокую рамку
    /// измеряет текст, а такая же в рамку по размеру берётся из кэша.
    pub fn height(&self) -> usize {
        match &self.text {
            LabelText::Line(..) => self.frame.map_or(0, |frame| frame.height),
            LabelText::Rows(rows) => rows.height,
        }
    }

    /// Показан ли не весь текст: его часть заменило многоточие.
    pub fn is_cut(&self) -> bool {
        self.full_text().is_some()
    }

    fn full_text(&self) -> Option<&Arc<str>> {
        match &self.text {
            LabelText::Line(..) => None,
            LabelText::Rows(rows) => rows.full_text.as_ref(),
        }
    }

    /// Строки надписи для списка рисования; `look` - цвет и начертание (`theme::{ROMAN, ITALIC,
    /// BOLD}`) участка по его номеру.
    fn rows(&self, look: impl Fn(usize) -> (u32, u8)) -> impl Iterator<Item = LabelRow> {
        let row = move |line: &Arc<Line>, at, (color, font_style)| LabelRow {
            line: Arc::clone(line),
            at,
            frame: self.frame,
            fit: self.fit,
            color,
            font_style,
            tint: None,
            full_text: self.full_text().cloned(),
        };
        let (line, laid_text) = match &self.text {
            LabelText::Line(line, at) => (Some(row(line, *at, look(0))), None),
            LabelText::Rows(rows) => (None, Some(rows)),
        };
        let corner = self.frame.map_or((0.0, 0), |frame| (frame.left, frame.top));
        let pieces = laid_text.into_iter().flat_map(|text| &text.pieces);

        line.into_iter().chain(pieces.map(move |piece| {
            let at = (corner.0 + piece.at.0, corner.1 + piece.at.1);

            row(&piece.line, at, look(piece.run))
        }))
    }
}

/// Строка надписи в списке рисования.
#[derive(Clone, Debug)]
pub struct LabelRow {
    line: Arc<Line>,
    at: (f32, i32),
    frame: Option<Rect>,
    fit: Fit,
    color: u32,
    /// Курсив или полужирный (`theme::{ROMAN, ITALIC, BOLD}`).
    font_style: u8,
    tint: Option<LineColors>,
    full_text: Option<Arc<str>>,
}

impl LabelRow {
    pub fn line(&self) -> &Arc<Line> {
        &self.line
    }

    /// Верхний левый угол строки в координатах области.
    pub fn at(&self) -> (f32, i32) {
        self.at
    }

    /// Рамка надписи в координатах области; у `Fit::Unbounded` её нет.
    pub fn frame(&self) -> Option<Rect> {
        self.frame
    }

    pub fn fit(&self) -> Fit {
        self.fit
    }

    pub fn color(&self) -> u32 {
        self.color
    }

    pub fn font_style(&self) -> u8 {
        self.font_style
    }

    /// Цвета подсветки: участки красятся ими, остальное - `color`.
    pub fn tint(&self) -> Option<&LineColors> {
        self.tint.as_ref()
    }

    /// Весь текст надписи, если показан не весь.
    pub fn full_text(&self) -> Option<&Arc<str>> {
        self.full_text.as_ref()
    }

    /// Та же строка начертанием `font_style`.
    #[cfg(test)]
    pub(super) fn in_style(self, font_style: u8) -> Self {
        LabelRow { font_style, ..self }
    }
}

impl DrawList {
    /// Рисует надпись одним цветом.
    pub fn label(&mut self, label: &Label, color: u32) {
        self.label_runs(label, |_| (color, ROMAN));
    }

    /// Рисует надпись из участков: `look` - цвет и начертание (`theme::{ROMAN, ITALIC, BOLD}`)
    /// участка по его номеру.
    pub fn label_runs(&mut self, label: &Label, look: impl Fn(usize) -> (u32, u8)) {
        for row in label.rows(look) {
            self.push(Item::Text(row));
        }
    }

    /// Рисует строку кода: участки красятся цветами `tint`, остальное - `color`.
    pub fn code_label(&mut self, label: &Label, color: u32, tint: Option<LineColors>) {
        for row in label.rows(|_| (color, ROMAN)) {
            self.push(Item::Text(LabelRow {
                tint: tint.clone(),
                ..row
            }));
        }
    }
}

/// Надпись, показанная не целиком: весь её текст и видимая часть рамки в координатах окна.
#[derive(Clone, Debug, PartialEq)]
pub struct CutLabel {
    pub text: Arc<str>,
    pub place: PixelRect,
}

impl DrawList {
    /// Надпись под точкой `at` окна, если она показана не целиком: не поместилась в рамку, и её
    /// часть заменило многоточие.
    pub fn cut_label_at(&self, at: (f64, f64)) -> Option<CutLabel> {
        let whole_frame = PixelRect {
            left: 0,
            top: 0,
            width: usize::MAX,
            height: usize::MAX,
        };
        let mut areas = vec![whole_frame];
        let mut cut_label = None;
        for item in self.items() {
            let area = areas.last().copied().unwrap_or(whole_frame);
            // Видимая часть прямоугольника области, если точка в ней.
            let under_pointer = |rect: Rect| {
                let start = |corner: usize, offset: i64| (corner as i64 + offset).max(0) as usize;
                let (left, right) = (rect.left.floor() as i64, rect.right().ceil() as i64);
                let (top, height) = (i64::from(rect.top), rect.height as i64);
                let (left, right) = (start(area.left, left), start(area.left, right));
                let (top, bottom) = (start(area.top, top), start(area.top, top + height));
                let place = area.intersection(PixelRect {
                    left,
                    top,
                    width: right.saturating_sub(left),
                    height: bottom.saturating_sub(top),
                });

                Rect::from(place).contains(at).then_some(place)
            };
            match *item {
                Item::BeginClip(part, _) => areas.push(area.intersection(PixelRect {
                    left: area.left.saturating_add(part.left),
                    top: area.top.saturating_add(part.top),
                    width: part.width.min(area.width),
                    height: part.height.min(area.height),
                })),
                Item::EndClip => _ = areas.pop(),
                Item::Text(ref row) => {
                    if let Some(place) = row.frame.and_then(under_pointer) {
                        let text = row.full_text.clone();
                        cut_label = text.map(|text| CutLabel { text, place });
                    }
                }
                // Закрашенного раньше не видно.
                Item::Fill {
                    edges, top, height, ..
                }
                | Item::Round {
                    edges, top, height, ..
                } => {
                    let rect = Rect {
                        left: edges.0,
                        top,
                        width: edges.1 - edges.0,
                        height,
                    };
                    if under_pointer(rect).is_some() {
                        cut_label = None;
                    }
                }
                _ => {}
            }
        }

        cut_label
    }
}

/// Всё, от чего зависит раскладка надписи, кроме места рамки.
#[derive(PartialEq, Eq, Hash)]
struct LabelKey {
    runs: Box<[(Face, Box<str>)]>,
    /// Ширина рамки в битах `f32`; `None` - строка не режется.
    width: Option<u32>,
    /// Высота рамки, если все строки в неё не входят.
    height: Option<usize>,
    fit: Fit,
    /// Масштаб интерфейса и размер кода в битах `f32`.
    scale: (u32, u32),
    /// Номер вида шрифтов (`Fonts::version`).
    fonts_version: u32,
    language: UiLanguage,
}

/// Раскладки надписей: каждая с номером кадра, которому она понадобилась последней.
#[derive(Default)]
pub(super) struct LabelCache {
    laid_texts: HashMap<LabelKey, (Arc<LaidText>, u64)>,
}

impl LabelCache {
    /// Забывает раскладки, которые не понадобились ни в кадре `last_frame`, ни позже.
    pub(super) fn retain_since(&mut self, last_frame: u64) {
        (self.laid_texts).retain(|_, (_, used_at)| *used_at >= last_frame);
    }

    fn get(&mut self, key: &LabelKey, frame: u64) -> Option<Arc<LaidText>> {
        let (laid_text, used_at) = self.laid_texts.get_mut(key)?;
        *used_at = frame;

        Some(Arc::clone(laid_text))
    }
}

impl Fonts {
    /// Надпись `text` начертания `face` в рамке `frame`.
    pub fn label(&self, face: Face, text: &str, frame: Rect, fit: Fit, scale: Scale) -> Label {
        self.label_runs(&[(face, text)], frame, fit, scale)
    }

    /// Надпись из участков `runs` разных начертаний, которые идут подряд.
    pub fn label_runs(&self, runs: &[(Face, &str)], frame: Rect, fit: Fit, scale: Scale) -> Label {
        let text = self.laid_text(runs, (frame.width, frame.height), fit, scale);

        Label {
            text: LabelText::Rows(text),
            frame: Some(frame),
            fit,
        }
    }

    /// Строка `text`, укороченная по правилу `fit` до ширины `width`.
    pub(super) fn cut_line(
        &self,
        run: (Face, &str),
        width: f32,
        fit: Fit,
        scale: Scale,
    ) -> Arc<Line> {
        let laid_text = self.laid_text(&[run], (width, 0), fit, scale);

        Arc::clone(&laid_text.pieces[0].line)
    }

    /// Раскладка участков `runs` в рамку размера `(width, height)`. Пока текст помещается, от размера
    /// рамки она не зависит, и в кэше она одна.
    fn laid_text(
        &self,
        runs: &[(Face, &str)],
        (width, height): (f32, usize),
        fit: Fit,
        scale: Scale,
    ) -> Arc<LaidText> {
        let setter = LabelSetter {
            fonts: self,
            // Вид с новой высотой строки публикуется позже, чем сменился шрифт.
            scale: Scale {
                code_line: self.code_line(),
                ..scale
            },
            runs,
            width,
        };
        if fit == Fit::Wrap {
            let all_rows = setter.kept(fit, Some(width), None, || setter.wrap(None));

            return match all_rows.height > height {
                true => setter.kept(fit, Some(width), Some(height), || setter.wrap(Some(height))),
                false => all_rows,
            };
        }
        let whole_line = setter.kept(Fit::Scroll, None, None, || setter.whole_line());
        let is_cut = matches!(fit, Fit::CutEnd | Fit::CutStart) && whole_line.width > width;

        match is_cut {
            true => setter.kept(fit, Some(width), None, || setter.cut(&whole_line, fit)),
            false => whole_line,
        }
    }
}

/// Графема участка `run`: её байты в тексте участка и ширина.
struct Letter {
    run: usize,
    bytes: Range<usize>,
    width: f32,
    is_space: bool,
}

/// Раскладывает участки `runs` в рамку ширины `width`.
struct LabelSetter<'a> {
    fonts: &'a Fonts,
    scale: Scale,
    runs: &'a [(Face, &'a str)],
    width: f32,
}

impl LabelSetter<'_> {
    /// Раскладка из кэша, а если её там нет - посчитанная `lay`. `width` и `height` - размеры рамки,
    /// если раскладка от них зависит.
    fn kept(
        &self,
        fit: Fit,
        width: Option<f32>,
        height: Option<usize>,
        lay: impl FnOnce() -> LaidText,
    ) -> Arc<LaidText> {
        let key = LabelKey {
            runs: (self.runs.iter().map(|&(face, text)| (face, text.into()))).collect(),
            width: width.map(f32::to_bits),
            height,
            fit,
            scale: (self.scale.ui.to_bits(), self.scale.code.to_bits()),
            fonts_version: self.fonts.version(),
            language: language(),
        };
        let kept_text = self
            .fonts
            .with_labels(|cache, frame| cache.get(&key, frame));

        kept_text.unwrap_or_else(|| {
            let laid_text = Arc::new(lay());
            self.fonts.with_labels(|cache, frame| {
                let entry = (Arc::clone(&laid_text), frame);
                cache.laid_texts.insert(key, entry)
            });

            laid_text
        })
    }

    /// Графемы участка `run`, начиная с его байта `start`: столько, сколько их в раскладке `line`.
    fn letters(&self, run: usize, start: usize, line: &Line) -> Vec<Letter> {
        let mut column = 0;
        let text = line.text();
        let letters = graphemes(text, 0, TAB_WIDTH).map(|grapheme| {
            let first_column = column;
            column += grapheme.text.chars().count();
            let byte = start + grapheme.byte;

            Letter {
                run,
                bytes: byte..byte + grapheme.text.len(),
                width: line.width_of(first_column, column),
                is_space: grapheme.text.chars().all(char::is_whitespace),
            }
        });

        letters.collect()
    }

    fn full_text(&self) -> Arc<str> {
        let texts = self.runs.iter().map(|&(_, text)| text);

        texts.collect::<String>().into()
    }

    fn line_height(&self, run: usize) -> usize {
        self.scale.line(self.runs[run].0)
    }

    /// Строка из кусков участков: номер участка и текст. Куски стоят на одной базовой линии.
    /// Возвращает их, ширину и высоту строки.
    fn row(&self, texts: Vec<(usize, String)>) -> LaidText {
        let mut pieces = Vec::new();
        let (mut width, mut height) = (0.0, 0);
        for (run, text) in texts {
            let line = self.fonts.lay_apart(self.runs[run].0, &text, self.scale);
            let at = (width, 0);
            width += line.width();
            height = height.max(self.line_height(run));
            pieces.push(Piece { line, at, run });
        }
        let baselines = pieces.iter().map(|piece| piece.line.baseline());
        let baseline = baselines.fold(0.0, f32::max);
        for piece in &mut pieces {
            piece.at.1 = (baseline - piece.line.baseline()).round() as i32;
        }

        LaidText {
            pieces,
            width,
            height,
            full_text: None,
        }
    }

    /// Куски участков, в которых стоят подряд идущие графемы `letters`.
    fn texts(&self, letters: &[Letter]) -> Vec<(usize, String)> {
        let runs = letters.chunk_by(|one, other| one.run == other.run);
        let texts = runs.filter_map(|letters| {
            let (first, last) = (letters.first()?, letters.last()?);
            let text = &self.runs[first.run].1[first.bytes.start..last.bytes.end];

            Some((first.run, text.to_owned()))
        });

        texts.collect()
    }

    fn whole_line(&self) -> LaidText {
        let runs = self.runs.iter().enumerate();

        self.row(
            runs.map(|(run, &(_, text))| (run, text.to_owned()))
                .collect(),
        )
    }

    /// Строка `whole_line`, лишнее в которой заменено многоточием.
    fn cut(&self, whole_line: &LaidText, fit: Fit) -> LaidText {
        let letters = (whole_line.pieces.iter())
            .flat_map(|piece| self.letters(piece.run, 0, &piece.line))
            .collect::<Vec<_>>();
        let row = match fit {
            Fit::CutStart => self.cut_start(&letters),
            _ => self.cut_end(&letters),
        };

        LaidText {
            full_text: Some(self.full_text()),
            ..row
        }
    }

    /// Ширина многоточия начертания каждого участка.
    fn ellipsis_widths(&self) -> Vec<f32> {
        let lines =
            (self.runs.iter()).map(|&(face, _)| self.fonts.lay_apart(face, ELLIPSIS, self.scale));

        lines.map(|line| line.width()).collect()
    }

    /// Строка из начала графем `letters` и многоточия. Пустая, если не помещается и оно.
    fn cut_end(&self, letters: &[Letter]) -> LaidText {
        let ellipsis_widths = self.ellipsis_widths();
        let mut kept_width: f32 = letters.iter().map(|letter| letter.width).sum();
        for kept_count in (0..=letters.len()).rev() {
            let (kept_letters, cut_letters) = letters.split_at(kept_count);
            kept_width -= cut_letters.first().map_or(0.0, |letter| letter.width);
            let run = (kept_letters.last().or(letters.first())).map_or(0, |letter| letter.run);
            if kept_width + ellipsis_widths[run] > self.width {
                continue;
            }
            let mut texts = self.texts(kept_letters);
            match texts.last_mut() {
                Some((_, text)) => text.push_str(ELLIPSIS),
                None => texts.push((run, ELLIPSIS.to_owned())),
            }
            let row = self.row(texts);
            // Рядом с многоточием буква бывает другой ширины.
            if row.width <= self.width {
                return row;
            }
        }

        self.row(vec![(0, String::new())])
    }

    /// Строка из многоточия и конца графем `letters`. Пустая, если не помещается и оно.
    fn cut_start(&self, letters: &[Letter]) -> LaidText {
        let ellipsis_widths = self.ellipsis_widths();
        let mut kept_width: f32 = letters.iter().map(|letter| letter.width).sum();
        for first in 0..=letters.len() {
            let (cut_letters, kept_letters) = letters.split_at(first);
            kept_width -= cut_letters.last().map_or(0.0, |letter| letter.width);
            let run = (kept_letters.first().or(letters.last())).map_or(0, |letter| letter.run);
            if kept_width + ellipsis_widths[run] > self.width {
                continue;
            }
            let mut texts = self.texts(kept_letters);
            match texts.first_mut() {
                Some((_, text)) => text.insert_str(0, ELLIPSIS),
                None => texts.push((run, ELLIPSIS.to_owned())),
            }
            let row = self.row(texts);
            if row.width <= self.width {
                return row;
            }
        }

        self.row(vec![(0, String::new())])
    }

    /// Абзацы текста: графемы каждого и участок, начертанием которого набран пустой.
    fn paragraphs(&self) -> Vec<(Vec<Letter>, usize)> {
        let mut paragraphs = vec![(Vec::new(), 0)];
        for (run, (_, text)) in self.runs.iter().enumerate() {
            let mut start = 0;
            for (index, part) in text.split('\n').enumerate() {
                if index > 0 {
                    paragraphs.push((Vec::new(), run));
                }
                let line = self.fonts.lay_apart(self.runs[run].0, part, self.scale);
                let letters = self.letters(run, start, &line);
                if let Some((paragraph, _)) = paragraphs.last_mut() {
                    paragraph.extend(letters);
                }
                start += part.len() + 1;
            }
        }

        paragraphs
    }

    /// Раскладывает текст строками не шире рамки; `height` - её высота, если все они в неё не
    /// входят. Пустая надпись, если рамка уже одной буквы.
    fn wrap(&self, height: Option<usize>) -> LaidText {
        let mut laid_text = LaidText {
            pieces: Vec::new(),
            width: 0.0,
            height: 0,
            full_text: height.map(|_| self.full_text()),
        };
        let paragraphs = self.paragraphs();
        let mut letters = paragraphs.iter().flat_map(|(letters, _)| letters);
        if letters.any(|letter| !letter.is_space && letter.width > self.width) {
            laid_text.full_text = Some(self.full_text());

            return laid_text;
        }
        // Последняя вошедшая строка: в неё встаёт многоточие, если за ней есть ещё.
        let mut last_row: Option<(&[Letter], LaidText)> = None;
        for (letters, run) in &paragraphs {
            let mut start = 0;
            loop {
                let (row_letters, end, row) = self.next_row(&letters[start..], *run);
                let taken_height = last_row.as_ref().map_or(0, |(_, row)| row.height);
                let bottom = laid_text.height + taken_height + row.height;
                if height.is_some_and(|height| bottom > height) {
                    if let Some((letters, _)) = last_row {
                        laid_text.add(self.cut_end(letters));
                    }

                    return laid_text;
                }
                if let Some((_, row)) = last_row.replace((row_letters, row)) {
                    laid_text.add(row);
                }
                start += end;
                if start >= letters.len() {
                    break;
                }
            }
        }
        if let Some((_, row)) = last_row {
            laid_text.add(row);
        }

        laid_text
    }

    /// Следующая строка абзаца `letters`: её графемы без пробелов в конце, сколько графем она
    /// заняла вместе с ними и раскладка. Пустая набрана начертанием участка `run`.
    fn next_row<'l>(&self, letters: &'l [Letter], run: usize) -> (&'l [Letter], usize, LaidText) {
        let mut width = self.width;
        loop {
            let end = row_end(letters, width);
            let is_word = |letter: &Letter| !letter.is_space;
            let word_end = letters[..end].iter().rposition(is_word);
            let row_letters = &letters[..word_end.map_or(0, |last| last + 1)];
            let mut texts = self.texts(row_letters);
            if texts.is_empty() {
                texts.push((run, String::new()));
            }
            let row = self.row(texts);
            // Отдельная строка бывает чуть шире своего места в абзаце: у крайних букв нет соседей.
            let excess = row.width - self.width;
            if excess <= ROUNDING || row_letters.len() < 2 {
                return (row_letters, end, row);
            }
            width -= excess;
        }
    }
}

/// Погрешность суммы ширин.
const ROUNDING: f32 = 0.01;

/// Сколько графем абзаца `letters` занимает строка не шире `width`. Она кончается после пробела, а
/// если слово в ней одно - на последней поместившейся графеме.
fn row_end(letters: &[Letter], width: f32) -> usize {
    let (mut right, mut has_word, mut word_end) = (0.0, false, None);
    for (index, letter) in letters.iter().enumerate() {
        if letter.is_space {
            if has_word {
                word_end = Some(index + 1);
            }
        } else if index > 0 && right + letter.width > width + ROUNDING {
            return word_end.unwrap_or(index);
        } else {
            has_word = true;
        }
        right += letter.width;
    }

    letters.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{draw::FontDatabase, theme::BOLD};

    const FACE: Face = Face::Body;

    fn frame(width: f32, height: usize) -> Rect {
        Rect {
            left: 10.0,
            top: 20,
            width,
            height,
        }
    }

    fn width(fonts: &Fonts, text: &str) -> f32 {
        fonts.width(FACE, text, Scale::DEFAULT)
    }

    fn label(fonts: &Fonts, text: &str, frame: Rect, fit: Fit) -> Label {
        fonts.label(FACE, text, frame, fit, Scale::DEFAULT)
    }

    fn drawn_rows(label: &Label) -> Vec<LabelRow> {
        label.rows(|_| (0, ROMAN)).collect()
    }

    /// Тексты строк надписи; каждая лежит внутри рамки.
    fn texts(label: &Label) -> Vec<String> {
        let frame = label.frame.unwrap();
        let rows = drawn_rows(label);
        for row in &rows {
            let (left, right) = (row.at.0, row.at.0 + row.line.width());
            assert!(
                left >= frame.left && right <= frame.right() + 0.5,
                "{row:?}"
            );
        }
        assert!(label.height() <= frame.height || label.fit != Fit::Wrap);

        rows.iter().map(|row| row.line.text().to_owned()).collect()
    }

    #[test]
    fn end_or_start_that_does_not_fit_becomes_an_ellipsis() {
        let fonts = Fonts::new();
        let path = "src/длинный/путь.rs";
        for (fit, is_right) in [
            (
                Fit::CutEnd,
                (|text: &str| text.ends_with('…') && text.starts_with("src")) as fn(&str) -> bool,
            ),
            (Fit::CutStart, |text| {
                text.starts_with('…') && text.ends_with(".rs")
            }),
        ] {
            let full_width = width(&fonts, path);
            let whole = label(&fonts, path, frame(full_width, 20), fit);
            assert_eq!(texts(&whole), [path]);
            assert!(!whole.is_cut());
            assert_eq!(whole.width(), full_width);
            let cut = label(&fonts, path, frame(full_width / 2.0, 20), fit);
            let shown = texts(&cut);
            assert!(shown.len() == 1 && is_right(&shown[0]), "{shown:?}");
            assert!(shown[0].chars().count() > 5, "{shown:?}");
            assert_eq!(drawn_rows(&cut)[0].full_text().unwrap(), &path.into());
            // Места нет даже многоточию.
            for no_room in [width(&fonts, "…") - 0.1, 0.0, -8.0] {
                let empty = label(&fonts, path, frame(no_room, 20), fit);
                assert!(empty.is_cut() && empty.width() == 0.0);
            }
            let only_ellipsis = label(&fonts, path, frame(width(&fonts, "…"), 20), fit);
            assert_eq!(texts(&only_ellipsis), ["…"]);
        }
    }

    #[test]
    fn words_go_to_the_next_row() {
        let fonts = Fonts::new();
        let text = "один два\nтри четыре пять";
        let room = width(&fonts, "три четыре");
        let wrapped = label(&fonts, text, frame(room, 1000), Fit::Wrap);
        assert_eq!(texts(&wrapped), ["один два", "три четыре", "пять"]);
        let line_height = Scale::DEFAULT.line(FACE);
        assert_eq!(wrapped.height(), 3 * line_height);
        assert_eq!(wrapped.width(), room);
        assert!(!wrapped.is_cut());
        let tops: Vec<i32> = drawn_rows(&wrapped).iter().map(|row| row.at.1).collect();
        let expected_tops = [0, 1, 2].map(|row| 20 + row * line_height as i32);
        assert_eq!(tops, expected_tops);
        // Рамка в точности по тексту его не переносит и не режет.
        let whole = label(
            &fonts,
            text,
            frame(width(&fonts, "три четыре пять"), 1000),
            Fit::Wrap,
        );
        let same = frame(whole.width(), whole.height());
        assert_eq!(texts(&label(&fonts, text, same, Fit::Wrap)).len(), 2);
        // Пустая строка занимает место.
        let blank = label(&fonts, "а\n\nб", frame(room, 1000), Fit::Wrap);
        assert_eq!(texts(&blank), ["а", "", "б"]);
        assert_eq!(blank.height(), 3 * line_height);
    }

    #[test]
    fn word_wider_than_the_frame_is_cut_between_letters() {
        let fonts = Fonts::new();
        // Знак из нескольких символов не режется.
        let word = "e\u{301}".repeat(12);
        let wrapped = label(&fonts, &format!("на {word}"), frame(40.0, 1000), Fit::Wrap);
        let rows = texts(&wrapped);
        assert!(rows.len() > 2 && rows[0] == "на", "{rows:?}");
        assert_eq!(rows[1..].concat(), word);
        for row in &rows[1..] {
            assert!(row.starts_with('e') && row.ends_with('\u{301}'), "{row:?}");
        }
        // Рамка уже одной буквы.
        let empty = label(&fonts, "ш", frame(1.0, 1000), Fit::Wrap);
        assert!(empty.is_cut() && texts(&empty).is_empty());
    }

    #[test]
    fn rows_over_the_frame_height_become_an_ellipsis() {
        let fonts = Fonts::new();
        let (text, line_height) = ("одинокий два три четыре", Scale::DEFAULT.line(FACE));
        let room = width(&fonts, "одинокий…").max(width(&fonts, "два три…"));
        let rows = |height| {
            let cut = label(&fonts, text, frame(room, height), Fit::Wrap);
            assert!(cut.is_cut());

            texts(&cut)
        };
        assert_eq!(rows(2 * line_height), ["одинокий", "два три…"]);
        assert_eq!(rows(2 * line_height - 1), ["одинокий…"]);
        assert!(rows(line_height - 1).is_empty());
        let whole = label(&fonts, text, frame(room, 3 * line_height), Fit::Wrap);
        assert_eq!(texts(&whole), ["одинокий", "два три", "четыре"]);
        assert!(!whole.is_cut());
    }

    #[test]
    fn runs_of_different_faces_share_the_row() {
        let fonts = Fonts::new();
        let runs = [
            (Face::Body, "нужен файл "),
            (Face::Mono, "grammar"),
            (Face::Strong, ".so рядом"),
        ];
        let lay = |frame, fit| fonts.label_runs(&runs, frame, fit, Scale::DEFAULT);
        let whole = lay(frame(1000.0, 100), Fit::Wrap);
        assert_eq!(texts(&whole), runs.map(|(_, text)| text));
        let rows = drawn_rows(&whole);
        for pair in rows.windows(2) {
            assert_eq!(pair[0].at.0 + pair[0].line.width(), pair[1].at.0);
            let baseline = |row: &LabelRow| row.at.1 as f32 + row.line.baseline();
            assert!((baseline(&pair[0]) - baseline(&pair[1])).abs() <= 0.5);
        }
        // Слово из двух участков не рвётся на их стыке.
        let wrapped = lay(frame(whole.width() * 0.7, 100), Fit::Wrap);
        assert_eq!(texts(&wrapped), ["нужен файл", "grammar", ".so рядом"]);
        let tops: Vec<bool> = (drawn_rows(&wrapped).iter())
            .map(|row| row.at.1 < 20 + Scale::DEFAULT.line(FACE) as i32)
            .collect();
        assert_eq!(tops, [true, false, false]);
        let cut = lay(frame(whole.width() * 0.6, 100), Fit::CutEnd);
        assert_eq!(texts(&cut).len(), 2, "третьего участка не видно");
        assert!(texts(&cut)[1].ends_with('…'));
        let cut = lay(frame(whole.width() * 0.6, 100), Fit::CutStart);
        assert!(texts(&cut)[0].starts_with('…'));
        // Цвет и начертание у каждого участка свои.
        let mut list = DrawList::default();
        list.label_runs(&whole, |run| {
            (run as u32, if run == 1 { BOLD } else { ROMAN })
        });
        let looks = list.items().iter().map(|item| match item {
            Item::Text(row) => (row.color(), row.font_style()),
            _ => unreachable!(),
        });
        assert_eq!(
            looks.collect::<Vec<_>>(),
            [(0, ROMAN), (1, BOLD), (2, ROMAN)]
        );
    }

    #[test]
    fn right_to_left_text_is_wrapped_and_cut() {
        let fonts = Fonts::new();
        let text = "שלום עולם טוב ab";
        let room = width(&fonts, text) * 0.6;
        let wrapped = texts(&label(&fonts, text, frame(room, 100), Fit::Wrap));
        assert_eq!(wrapped.len(), 2);
        assert_eq!(wrapped.join(" "), text);
        let cut = texts(&label(&fonts, text, frame(room, 100), Fit::CutEnd));
        let kept = cut[0].strip_suffix('…').unwrap();
        assert!(text.starts_with(kept) && !kept.is_empty(), "{cut:?}");
    }

    #[test]
    fn cut_label_is_found_under_the_pointer() {
        let fonts = Fonts::new();
        let text = "очень длинное имя файла";
        let place = |left: usize, top: usize, width: usize, height: usize| PixelRect {
            left,
            top,
            width,
            height,
        };
        let draw = |fit: Fit, cover: Option<Item>| {
            let mut list = DrawList::default();
            list.viewport(place(100, 50, 60, 100), |list| {
                let row = |top| Rect {
                    top,
                    ..frame(80.0, 20)
                };
                let cut = label(&fonts, text, row(-5), fit);
                list.fill((0.0, 80.0), 0, 60, 0);
                list.label(&cut, 0);
                list.label(&label(&fonts, "имя", row(30), fit), 0);
                cover.into_iter().for_each(|cover| list.push(cover));
            });

            list
        };
        for fit in [Fit::CutEnd, Fit::CutStart, Fit::Wrap] {
            let list = draw(fit, None);
            let found = list.cut_label_at((115.0, 60.0)).unwrap();
            assert_eq!(&*found.text, text);
            // Рамку режут края окна прокрутки.
            assert_eq!(found.place, place(110, 50, 50, 15));
            for outside in [(105.0, 60.0), (165.0, 60.0), (115.0, 66.0), (115.0, 45.0)] {
                assert_eq!(list.cut_label_at(outside), None, "{outside:?}");
            }
            assert_eq!(list.cut_label_at((115.0, 85.0)), None, "видна целиком");
        }
        let cover = Item::Round {
            edges: (0.0, 60.0),
            top: 0,
            height: 60,
            radius: 4.0,
            color: 0,
        };
        let covered = draw(Fit::CutEnd, Some(cover));
        assert_eq!(covered.cut_label_at((115.0, 60.0)), None);
    }

    #[test]
    fn laid_text_is_kept_while_it_is_shown() {
        let mut fonts = Fonts::new();
        let lay = |fonts: &Fonts, frame, fit| {
            let label = label(fonts, "один два три", frame, fit);
            let LabelText::Rows(text) = label.text else {
                unreachable!()
            };

            text
        };
        let text = lay(&fonts, frame(40.0, 100), Fit::Wrap);
        let moved = Rect {
            left: 77.0,
            height: 200,
            ..frame(40.0, 100)
        };
        for _ in 0..3 {
            fonts.next_frame();
            let again = lay(&fonts, moved, Fit::Wrap);
            assert!(Arc::ptr_eq(&text, &again), "место рамки не важно");
        }
        for (frame, fit) in [
            (frame(41.0, 100), Fit::Wrap),
            (frame(40.0, 10), Fit::Wrap),
            (frame(40.0, 100), Fit::CutEnd),
        ] {
            assert!(!Arc::ptr_eq(&text, &lay(&fonts, frame, fit)));
        }
        // Не показанная в прошлом кадре забыта.
        fonts.next_frame();
        fonts.next_frame();
        let laid_anew = lay(&fonts, frame(40.0, 100), Fit::Wrap);
        assert!(!Arc::ptr_eq(&text, &laid_anew));
        // Шрифты сменились - раскладка другая.
        fonts.system(&FontDatabase::new());
        assert!(!Arc::ptr_eq(
            &laid_anew,
            &lay(&fonts, frame(40.0, 100), Fit::Wrap)
        ));
    }

    /// Замер текста и раскладка в рамку по его размеру - одна работа.
    #[test]
    fn measured_text_is_not_laid_again() {
        use crate::draw::work_counts::take_work_counts;

        let fonts = Fonts::new();
        let text = "заголовок окошка в несколько строк";
        let measured = label(&fonts, text, frame(80.0, usize::MAX), Fit::Wrap);
        take_work_counts();
        let shown = label(&fonts, text, frame(80.0, measured.height()), Fit::Wrap);
        assert_eq!(shown.height(), measured.height());
        assert_eq!(take_work_counts().laid_lines, 0);
    }
}
