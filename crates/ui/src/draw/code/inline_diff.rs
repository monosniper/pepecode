//! Сравнение прямо в тексте редактора: удалённые строки стоят в пустых рядах между строками,
//! добавленные подкрашены, а неизменённые свёрнуты под подпись.

use std::sync::Arc;

use pepe_core::{
    Snapshot, bidi,
    diff::{LineChange, Lines, old_line, word_changes},
};

use super::gutter::numbers_width;
use crate::{
    blame::{Blame, Blames},
    draw::{
        DrawList, Face, Fit, Fonts, Icon, Label, Line, LineColors, PixelRect, Scale, Size, UiStyle,
        code::{FOLD, MARK, NUMBER_PAD, TEXT_PAD},
        parts::{
            Painter,
            diff::{MAX_LINE_LEN, shown_cells},
        },
    },
    syntax::FileHighlight,
    text::Phrase,
};

const WORD_RADIUS: f32 = 2.0;
const FOLD_LEFT: f32 = 20.0;
const FOLD_GAP: f32 = 6.0;

/// С чем сравнивается текст и что в нём свёрнуто.
#[derive(Clone, Debug)]
pub struct InlineDiff {
    pub old: Snapshot,
    pub old_colors: Option<Arc<FileHighlight>>,
    /// Авторы строк прежнего текста; `None` - неизвестны.
    pub old_blames: Option<Arc<Blames>>,
    pub changes: Arc<Vec<LineChange>>,
    /// Свёрнутые строки без изменений: видимая строка перед ними и последняя из них.
    pub folds: Vec<(usize, usize)>,
}

impl PartialEq for InlineDiff {
    fn eq(&self, other: &Self) -> bool {
        fn is_same<T>(one: &Option<Arc<T>>, other: &Option<Arc<T>>) -> bool {
            one.as_ref().map(Arc::as_ptr) == other.as_ref().map(Arc::as_ptr)
        }

        is_same(&self.old_colors, &other.old_colors)
            && is_same(&self.old_blames, &other.old_blames)
            && Arc::ptr_eq(&self.changes, &other.changes)
            && self.old.revision() == other.old.revision()
            && self.folds == other.folds
    }
}

impl InlineDiff {
    /// Изменение, в котором стоит новая строка `line`.
    pub fn change_of(&self, line: usize) -> Option<&LineChange> {
        let index = self
            .changes
            .partition_point(|change| change.new.end <= line);

        (self.changes.get(index)).filter(|change| change.new.contains(&line))
    }

    /// Изменение, прежние строки которого стоят перед строкой `next_line`.
    pub fn removed_before(&self, next_line: usize) -> Option<&LineChange> {
        let index = (self.changes).partition_point(|change| change.new.start < next_line);
        let mut changes = self.changes[index..].iter();

        changes.find(|change| change.new.start == next_line && !change.old.is_empty())
    }

    /// Свёртка, подпись которой стоит перед строкой `next_line`.
    pub fn fold_before(&self, next_line: usize) -> Option<(usize, usize)> {
        self.folds
            .iter()
            .find(|(_, last)| last + 1 == next_line)
            .copied()
    }

    pub fn is_folded_after(&self, head: usize) -> bool {
        self.folds.iter().any(|fold| fold.0 == head)
    }

    /// Ширина в ячейках самой длинной удалённой строки.
    pub fn removed_columns(&self, tab_width: usize) -> usize {
        let removed_lines = self.changes.iter().flat_map(|change| change.old.clone());
        let widths = removed_lines.map(|line| shown_cells(&Lines::get(&self.old, line), tab_width));

        widths.max().unwrap_or(0)
    }

    /// Автор прежней строки `line`.
    pub fn old_blame(&self, line: usize) -> Option<&Arc<Blame>> {
        self.old_blames.as_ref()?.get(line)?.as_ref()
    }

    /// Раскладывает прежнюю строку `line`; возвращает и её показанный текст.
    pub fn lay_old_line(
        &self,
        line: usize,
        tab_width: usize,
        (fonts, scale): (&Fonts, Scale),
    ) -> (String, Arc<Line>) {
        let text = Lines::get(&self.old, line);
        let text: String = text.chars().take(MAX_LINE_LEN).collect();
        let layout = (tab_width, 0, bidi::line_direction(&text));
        let laid_line = fonts.lay_code(&text, layout, scale);

        (text, laid_line)
    }

    /// Номер строки `line` в прежнем тексте; `None` - она новая.
    pub fn old_number(&self, line: usize) -> Option<usize> {
        old_line(&self.changes, line)
    }
}

/// Где рисуется текст: ширина области, начало колонок значков, начало текста и сдвиг вбок, ширина
/// таба.
#[derive(Clone, Copy)]
pub struct InlinePlace {
    pub width: f32,
    pub icons_left: f32,
    pub gutter: f32,
    pub shift: f32,
    pub tab_width: usize,
}

pub struct InlinePainter<'a> {
    pub diff: &'a InlineDiff,
    pub new: Snapshot,
    pub place: InlinePlace,
    pub style: &'a UiStyle,
    pub fonts: &'a Fonts,
}

impl InlinePainter<'_> {
    /// Правые края колонок номеров: прежних и новых.
    fn number_edges(&self) -> (f32, f32) {
        let ui = self.style.scale.ui;
        let new_right = self.place.icons_left - NUMBER_PAD * ui;
        let digits = self.new.line_count().ilog10() as usize + 1;
        let cell = self.fonts.cell(self.style.scale);

        (new_right - numbers_width(digits, ui, cell), new_right)
    }

    /// Рисует номер строки, прижатый к правому краю `right` его колонки.
    fn paint_number(&self, number: usize, (right, top): (f32, i32), out: &mut DrawList) {
        let (style, fonts) = (self.style, self.fonts);
        let (number, row) = ((number + 1).to_string(), ((0.0, right), top, style.line()));
        Painter { out, style, fonts }.row_aside((Face::Code, &number), row, style.theme.dim);
    }

    /// Рисует знак посередине его колонки: между значком реализаций и значком свёртки.
    fn paint_sign(&self, sign: &str, color: u32, top: i32, out: &mut DrawList) {
        let (style, fonts, ui) = (self.style, self.fonts, self.style.scale.ui);
        let column_left = self.place.icons_left + MARK * ui;
        let column_right = self.place.gutter - (FOLD + TEXT_PAD) * ui;
        let row = ((column_left, column_right), top, style.line());
        Painter { out, style, fonts }.write_centered((Face::Code, sign), row, color);
    }

    /// Рисует у строки `line` прежний номер, а у новой - знак.
    pub fn paint_gutter(&self, line: usize, top: i32, out: &mut DrawList) {
        match self.diff.old_number(line) {
            Some(old) => self.paint_number(old, (self.number_edges().0, top), out),
            None => self.paint_sign("+", self.style.theme.added, top, out),
        }
    }

    /// Изменённые слова новой строки `line`: столбцы начала и конца.
    pub fn changed_words(&self, line: usize) -> Vec<std::ops::Range<usize>> {
        let Some(change) = self.diff.change_of(line) else {
            return Vec::new();
        };
        // По словам сравниваются строки, которых поровну: иначе неясно, какая с какой.
        if change.old.len() != change.new.len() {
            return Vec::new();
        }
        let old = change.old.start + (line - change.new.start);
        let (new_text, old_text) = (Lines::get(&self.new, line), Lines::get(&self.diff.old, old));

        word_changes(&new_text, &old_text).0
    }

    /// Рисует прежние строки изменения `change`, начиная с точки `top`, в области высотой `height`.
    pub fn paint_removed(
        &self,
        change: &LineChange,
        (top, height): (i32, usize),
        out: &mut DrawList,
    ) {
        let line_height = self.style.line();
        let hidden_rows = usize::try_from(-top / line_height as i32).unwrap_or(0);
        let lines = change.old.clone().enumerate().skip(hidden_rows);
        for (offset, line) in lines {
            let line_top = top + (offset * line_height) as i32;
            if line_top >= height as i32 {
                break;
            }
            let pair = (change.old.len() == change.new.len()).then(|| change.new.start + offset);
            self.paint_removed_line((line, pair), line_top, out);
        }
    }

    fn paint_removed_line(
        &self,
        (line, pair): (usize, Option<usize>),
        top: i32,
        out: &mut DrawList,
    ) {
        let (theme, line_height) = (&self.style.theme, self.style.line());
        let InlinePlace {
            width,
            gutter,
            shift,
            tab_width,
            ..
        } = self.place;
        out.fill((0.0, width), top, line_height, theme.removed);
        self.paint_number(line, (self.number_edges().0, top), out);
        self.paint_sign("−", theme.deleted, top, out);
        let (text, laid_line) =
            (self.diff).lay_old_line(line, tab_width, (self.fonts, self.style.scale));
        let words = pair.map(|pair| word_changes(&text, &Lines::get(&self.new, pair)).0);
        let colors = (self.diff.old_colors.as_ref()).and_then(|colors| colors.get(line));
        let colors = colors.map(|spans| LineColors {
            spans: Arc::clone(spans),
            base: 0,
        });
        let clip = PixelRect {
            left: gutter.round() as usize,
            top: top.max(0) as usize,
            width: (width - gutter).max(0.0) as usize,
            height: (line_height as i32 + top.min(0)).max(0) as usize,
        };
        let radius = WORD_RADIUS * self.style.scale.ui;
        let (_, word_fill) = theme.changed_words();
        out.viewport(clip, |out| {
            let line_top = top.min(0);
            for word in words.into_iter().flatten() {
                for (from, to) in laid_line.char_ranges(word.start, word.end) {
                    let edges = (from - shift, to - shift);
                    out.round(edges, (line_top, line_height), radius, word_fill);
                }
            }
            let code = Label::scrolled(&laid_line, (-shift, line_top), (clip.width, clip.height));
            out.code_label(&code, theme.text, colors);
        });
    }

    /// Рисует подпись свёрнутых строк `fold` в ряду с верхом `top`.
    pub fn paint_fold(
        &self,
        (head, last): (usize, usize),
        (top, is_hovered): (i32, bool),
        out: &mut DrawList,
    ) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let height = self.style.line();
        out.fill((0.0, self.place.width), top, height, theme.current);
        let color = if is_hovered { theme.text } else { theme.dim };
        let left = FOLD_LEFT * scale.ui;
        let icon_top = scale.icon_top(Size::S12, top, height);
        out.icon(Icon::ChevronDown, Size::S12, (left, icon_top), color);
        let label = Phrase::UnchangedLines(last - head).to_string();
        let left = left + scale.icon(Size::S12) + FOLD_GAP * scale.ui;
        let row = ((left, self.place.width), top, height);
        let (style, fonts) = (self.style, self.fonts);
        Painter { out, style, fonts }.write_row((Face::Caption, &label), row, Fit::CutEnd, color);
    }
}
