//! Набор текста по строкам не шире заданного: где кончается каждая строка, решается только здесь.
//! Надписи набираются им целиком, а оформленный текст берёт у него места кусков и рисует их сам.

use std::{ops::Range, sync::Arc};

use pepe_core::{TAB_WIDTH, cells::graphemes};

use super::ROUNDING;
use crate::draw::{Face, Fonts, Line, Scale};

/// Участок текста одного начертания.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::draw) struct FlowRun<'a> {
    pub face: Face,
    pub text: &'a str,
    /// Поля слева и справа от каждого куска участка: место под его подложку.
    pub padding: f32,
    /// Участок остаётся целым, пока помещается в строку.
    pub is_solid: bool,
}

impl<'a> FlowRun<'a> {
    pub fn new(face: Face, text: &'a str) -> Self {
        FlowRun {
            face,
            text,
            padding: 0.0,
            is_solid: false,
        }
    }
}

/// Как набирать участки, которые идут подряд.
#[derive(Clone, Copy, Debug)]
pub(in crate::draw) struct Flow<'a> {
    pub runs: &'a [FlowRun<'a>],
    pub width: f32,
    /// Сколько места в начале первой строки занято другим.
    pub indent: f32,
    /// Отступ строк, на которые перенесено продолжение.
    pub hanging: f32,
    /// Строка кончается и после запятой: так переносится код.
    pub breaks_after_comma: bool,
    /// Дальше этого числа строк текст не набирается.
    pub max_rows: usize,
}

impl<'a> Flow<'a> {
    pub fn new(runs: &'a [FlowRun<'a>], width: f32) -> Self {
        Flow {
            runs,
            width,
            indent: 0.0,
            hanging: 0.0,
            breaks_after_comma: false,
            max_rows: usize::MAX,
        }
    }
}

/// Набранная строка.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::draw) struct FlowRow {
    pub pieces: Vec<FlowPiece>,
    /// Строка начата текстом или переводом строки, а не переносом.
    pub starts_line: bool,
}

/// Кусок участка `run` в строке: байты его текста вместе с пробелами в конце строки и левый край
/// текста.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::draw) struct FlowPiece {
    pub run: usize,
    pub bytes: Range<usize>,
    pub left: f32,
}

/// Графема участка `run`: её байты в тексте участка и ширина.
pub(super) struct Letter {
    pub run: usize,
    pub bytes: Range<usize>,
    pub width: f32,
    is_space: bool,
    /// После неё слово шире строки режется раньше, чем по другим.
    is_joint: bool,
    is_comma: bool,
}

/// Графемы строки `line` участка `run`, которая начинается с его байта `start`.
pub(super) fn letters(line: &Line, run: usize, start: usize) -> Vec<Letter> {
    let mut column = 0;
    let letters = graphemes(line.text(), 0, TAB_WIDTH).map(|grapheme| {
        let first_column = column;
        column += grapheme.text.chars().count();
        let byte = start + grapheme.byte;

        Letter {
            run,
            bytes: byte..byte + grapheme.text.len(),
            width: line.width_of(first_column, column),
            is_space: grapheme.text.chars().all(char::is_whitespace),
            is_joint: matches!(grapheme.text, "/" | "-"),
            is_comma: grapheme.text == ",",
        }
    });

    letters.collect()
}

/// Абзац: его графемы и участок, начертанием которого набран пустой.
pub(super) type Letters = (Vec<Letter>, usize);

/// Набранная строка: видимые графемы, сколько их вместе с пробелами в конце, её куски и ширина.
pub(super) struct SetRow<'l> {
    pub letters: &'l [Letter],
    all_letters: &'l [Letter],
    pub pieces: Vec<SetPiece>,
    /// Сколько места занято в начале строки.
    pub left: f32,
    /// Правый край последнего куска вместе с его полем.
    pub right: f32,
    starts_line: bool,
}

/// Кусок строки: участок, раскладка и левый край.
pub(super) struct SetPiece {
    pub run: usize,
    pub line: Arc<Line>,
    pub left: f32,
}

/// Набирает участки `flow`.
pub(super) struct RowSetter<'a> {
    pub fonts: &'a Fonts,
    pub scale: Scale,
    pub flow: Flow<'a>,
}

impl RowSetter<'_> {
    pub fn paragraphs(&self) -> Vec<Letters> {
        let mut paragraphs = vec![(Vec::new(), 0)];
        for (index, run) in self.flow.runs.iter().enumerate() {
            let mut start = 0;
            for (part_index, part) in run.text.split('\n').enumerate() {
                if part_index > 0 {
                    paragraphs.push((Vec::new(), index));
                }
                let line = self.fonts.lay_apart(run.face, part, self.scale);
                if let Some((paragraph, _)) = paragraphs.last_mut() {
                    paragraph.extend(letters(&line, index, start));
                }
                start += part.len() + 1;
            }
        }

        paragraphs
    }

    /// Самая широкая буква текста вместе с полями своего участка.
    pub fn widest_letter(&self, paragraphs: &[Letters]) -> f32 {
        let letters = paragraphs.iter().flat_map(|(letters, _)| letters);
        let words = letters.filter(|letter| !letter.is_space);

        (words.map(|letter| letter.width + 2.0 * self.padding(letter.run))).fold(0.0, f32::max)
    }

    /// Строки абзацев `paragraphs` по порядку.
    pub fn rows<'l>(&self, paragraphs: &'l [Letters]) -> impl Iterator<Item = SetRow<'l>> {
        let mut paragraphs = paragraphs.iter();
        let mut rest: Option<(&'l [Letter], usize, bool)> = None;
        let mut left = self.flow.indent;

        std::iter::from_fn(move || {
            let (letters, run, starts_line) = match rest.take() {
                Some(rest) => rest,
                None => {
                    let (letters, run) = paragraphs.next()?;

                    (letters.as_slice(), *run, true)
                }
            };
            if !starts_line {
                left = self.flow.hanging;
            }
            let row = self.next_row(letters, (run, left), starts_line);
            left = 0.0;
            let rest_letters = &letters[row.all_letters.len()..];
            if !rest_letters.is_empty() {
                rest = Some((rest_letters, run, false));
            }

            Some(row)
        })
        .take(self.flow.max_rows)
    }

    /// Первая строка из графем `letters`, в начале которой занято `left` пикселей: если в остаток не
    /// входит и первое слово, а место занято другим, она пустая. Пустая набрана начертанием участка
    /// `run`.
    fn next_row<'l>(
        &self,
        letters: &'l [Letter],
        (run, left): (usize, f32),
        starts_line: bool,
    ) -> SetRow<'l> {
        let mut width = self.flow.width - left;
        loop {
            let end = match self.row_end(letters, width) {
                (_, true) if starts_line && left > 0.0 => 0,
                (end, _) => end,
            };
            let is_word = |letter: &Letter| !letter.is_space;
            let word_end = letters[..end].iter().rposition(is_word);
            let row_letters = &letters[..word_end.map_or(0, |last| last + 1)];
            let (pieces, right) = self.pieces(row_letters, (run, left));
            // Отдельная строка бывает чуть шире своего места в абзаце: у крайних букв нет соседей.
            let excess = right - self.flow.width;
            if excess <= ROUNDING || row_letters.len() < 2 {
                return SetRow {
                    letters: row_letters,
                    all_letters: &letters[..end],
                    pieces,
                    left,
                    right,
                    starts_line,
                };
            }
            width -= excess;
        }
    }

    /// Раскладывает куски участков, в которых стоят графемы `letters`, от края `left`. Возвращает и
    /// правый край последнего.
    fn pieces(&self, letters: &[Letter], (run, left): (usize, f32)) -> (Vec<SetPiece>, f32) {
        let mut right = left;
        let mut texts = self.texts(letters);
        if texts.is_empty() {
            texts.push((run, 0..0));
        }
        let pieces = texts.into_iter().map(|(run, bytes)| {
            let FlowRun { face, text, .. } = self.flow.runs[run];
            let padding = match bytes.is_empty() {
                true => 0.0,
                false => self.padding(run),
            };
            let line = self.fonts.lay_apart(face, &text[bytes], self.scale);
            let left = right + padding;
            right = left + line.width() + padding;

            SetPiece { run, line, left }
        });

        (pieces.collect(), right)
    }

    /// Куски участков, в которых стоят подряд идущие графемы `letters`.
    fn texts(&self, letters: &[Letter]) -> Vec<(usize, Range<usize>)> {
        let runs = letters.chunk_by(|one, other| one.run == other.run);
        let texts = runs.filter_map(|letters| {
            let (first, last) = (letters.first()?, letters.last()?);

            Some((first.run, first.bytes.start..last.bytes.end))
        });

        texts.collect()
    }

    fn padding(&self, run: usize) -> f32 {
        self.flow.runs[run].padding
    }

    /// Сколько графем абзаца `letters` занимает строка не шире `width` и разрезано ли в ней слово.
    /// Она кончается после пробела (в коде - и после запятой), а если слово в ней одно - после
    /// последнего поместившегося `/`, `-` или пробела целого участка, без них - на последней
    /// поместившейся графеме.
    fn row_end(&self, letters: &[Letter], width: f32) -> (usize, bool) {
        let (mut right, mut has_word) = (0.0, false);
        let (mut word_end, mut part_end) = (None, None);
        let mut last_run = None;
        for (index, letter) in letters.iter().enumerate() {
            let FlowRun {
                padding, is_solid, ..
            } = self.flow.runs[letter.run];
            if last_run != Some(letter.run) {
                right += last_run.map_or(0.0, |run| self.padding(run)) + padding;
                last_run = Some(letter.run);
            }
            if letter.is_space {
                match is_solid {
                    true => part_end = Some(index + 1),
                    false if has_word => word_end = Some(index + 1),
                    false => {}
                }
            } else if index > 0 && right + letter.width + padding > width + ROUNDING {
                return match word_end {
                    Some(end) => (end, false),
                    None => (part_end.unwrap_or(index), true),
                };
            } else {
                has_word = true;
            }
            if letter.is_joint {
                part_end = Some(index + 1);
            }
            if letter.is_comma && self.flow.breaks_after_comma {
                word_end = Some(index + 1);
            }
            right += letter.width;
        }

        (letters.len(), false)
    }

    /// Места кусков строки `row` вместе с пробелами в её конце.
    fn flow_row(&self, row: &SetRow) -> FlowRow {
        let mut pieces: Vec<FlowPiece> = Vec::new();
        for (run, bytes) in self.texts(row.all_letters) {
            let shown = row.pieces.iter().find(|piece| piece.run == run);
            let left = shown.map_or(row.right, |piece| piece.left);
            pieces.push(FlowPiece { run, bytes, left });
        }

        FlowRow {
            pieces,
            starts_line: row.starts_line,
        }
    }
}

/// Участок в ключе кэша: начертание, текст, поля в битах `f32` и целый ли он.
type RunKey = (Face, Box<str>, u32, bool);

/// Всё, от чего зависит набор строк; размеры - в битах `f32`.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct FlowKey {
    runs: Box<[RunKey]>,
    sizes: [u32; 5],
    breaks_after_comma: bool,
    max_rows: usize,
    fonts_version: u32,
}

impl Fonts {
    /// Набирает участки по строкам; пока они нужны каждому кадру, помнит их.
    pub(in crate::draw) fn flow(&self, flow: Flow, scale: Scale) -> Arc<Vec<FlowRow>> {
        let scale = self.current_scale(scale);
        let runs = flow.runs.iter();
        let key = FlowKey {
            runs: (runs.map(|run| {
                (
                    run.face,
                    run.text.into(),
                    run.padding.to_bits(),
                    run.is_solid,
                )
            }))
            .collect(),
            sizes: [flow.width, flow.indent, flow.hanging, scale.ui, scale.code].map(f32::to_bits),
            breaks_after_comma: flow.breaks_after_comma,
            max_rows: flow.max_rows,
            fonts_version: self.version(),
        };
        if let Some(rows) = self.with_labels(|cache, frame| cache.flow(&key, frame)) {
            return rows;
        }
        let setter = RowSetter {
            fonts: self,
            scale,
            flow,
        };
        let paragraphs = setter.paragraphs();
        let rows = setter.rows(&paragraphs);
        let rows = Arc::new(rows.map(|row| setter.flow_row(&row)).collect::<Vec<_>>());
        self.with_labels(|cache, frame| cache.keep_flow(key, (Arc::clone(&rows), frame)));

        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FACE: Face = Face::Body;

    fn width(fonts: &Fonts, face: Face, text: &str) -> f32 {
        fonts.width(face, text, Scale::DEFAULT)
    }

    /// Куски строк: текст каждого и левый край.
    fn rows(fonts: &Fonts, flow: Flow) -> Vec<Vec<(String, f32)>> {
        let rows = fonts.flow(flow, Scale::DEFAULT);
        let texts = |row: &FlowRow| {
            let pieces = row.pieces.iter();

            pieces
                .map(|piece| {
                    let text = flow.runs[piece.run].text[piece.bytes.clone()].to_owned();

                    (text, piece.left)
                })
                .collect()
        };

        rows.iter().map(texts).collect()
    }

    fn texts(rows: &[Vec<(String, f32)>]) -> Vec<String> {
        let row_text = |row: &Vec<(String, f32)>| row.iter().map(|(text, _)| &**text).collect();

        rows.iter().map(row_text).collect()
    }

    /// Из кусков собирается весь текст, вместе с пробелами на стыках строк.
    #[test]
    fn pieces_keep_every_letter() {
        let fonts = Fonts::new();
        let runs = [
            FlowRun::new(FACE, "один два "),
            FlowRun::new(Face::Strong, "три четыре"),
            FlowRun::new(FACE, " пять\nшесть  семь"),
        ];
        let flow = Flow::new(&runs, width(&fonts, FACE, "четыре пять"));
        let rows = rows(&fonts, flow);
        assert!(rows.len() > 3, "{rows:?}");
        assert_eq!(texts(&rows).concat(), "один два три четыре пятьшесть  семь");
        assert!(rows.iter().all(|row| row[0].1 == 0.0));
    }

    /// Поля участка входят в ширину строки, а целый участок не рвётся, пока помещается в неё.
    #[test]
    fn solid_run_moves_whole_with_its_padding() {
        let fonts = Fonts::new();
        let code = FlowRun {
            padding: 4.0,
            is_solid: true,
            ..FlowRun::new(Face::Mono, "let a = 1")
        };
        let runs = [FlowRun::new(FACE, "код "), code, FlowRun::new(FACE, " тут")];
        let code_width = width(&fonts, Face::Mono, code.text) + 8.0;
        let word_width = width(&fonts, FACE, "код ");
        let whole = rows(&fonts, Flow::new(&runs, word_width + code_width));
        assert_eq!(texts(&whole), ["код let a = 1 ", "тут"]);
        assert!((whole[0][1].1 - word_width - 4.0).abs() < 0.01, "{whole:?}");
        let tight = rows(&fonts, Flow::new(&runs, word_width + code_width - 1.0));
        assert_eq!(texts(&tight), ["код ", "let a = 1 тут"]);
        // Участок шире строки рвётся по своим пробелам.
        let narrow = rows(&fonts, Flow::new(&runs[1..2], code_width / 1.5));
        assert!(narrow.len() > 1, "{narrow:?}");
        assert_eq!(texts(&narrow).concat(), code.text);
        assert!(narrow[0][0].0.ends_with(' '));
    }

    /// Код переносится и после запятой, а продолжение отступает.
    #[test]
    fn code_breaks_after_commas_and_hangs() {
        let fonts = Fonts::new();
        let runs = [FlowRun::new(Face::Mono, "call(one,two,three)")];
        let flow = Flow {
            hanging: 14.0,
            breaks_after_comma: true,
            ..Flow::new(&runs, width(&fonts, Face::Mono, "call(one,two,"))
        };
        let set_rows = rows(&fonts, flow);
        assert_eq!(texts(&set_rows), ["call(one,two,", "three)"]);
        assert_eq!((set_rows[0][0].1, set_rows[1][0].1), (0.0, 14.0));
        let one_row = Flow {
            max_rows: 1,
            ..flow
        };
        assert_eq!(rows(&fonts, one_row).len(), 1);
    }

    /// Слово, которому мало остатка первой строки, начинает следующую целиком.
    #[test]
    fn word_does_not_fit_after_the_indent() {
        let fonts = Fonts::new();
        let runs = [FlowRun::new(FACE, "слово и ещё")];
        let room = width(&fonts, FACE, "слово и");
        let flow = Flow {
            indent: room / 2.0,
            ..Flow::new(&runs, room)
        };
        assert_eq!(texts(&rows(&fonts, flow)), ["", "слово и ", "ещё"]);
    }
}
