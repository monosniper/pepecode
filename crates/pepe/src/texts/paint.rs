//! Рисование текста: ряды с фонами, подсветкой и подсказками, курсоры, колонки слева, докблоки,
//! подпись строки.

use std::{path::Path, sync::Arc};

use pepe_core::{Editor, Inlay, TextPosition};
use pepe_lib::{
    infra::util::{name, size},
    viewers::kind::format_of,
};
use pepe_ui::{
    draw::{
        DrawList, Face, Icon, Item, LineColors, PixelRect, Size, TextDecorations, UiStyle,
        code::{
            CARET_WIDTH, FILL_ACTIVE, FILL_SELECTED, FOLD, FOLD_BADGE_PAD, GIT, INLAY_MARGIN,
            INLAY_PAD, MARK, NUMBER_PAD, TEXT_PAD, folded_lines_label, folded_span, inlays_between,
        },
        docblock,
        parts::{Notice, Painter},
    },
    semantic,
    text::{UiText, t},
};

use super::{grid::RowLayout, view::Row};
use crate::{
    exec::{ViewReader, input::HitSpot},
    widget::{
        scroll::ScrollbarGeometry,
        scrollbar::{self, ScrollbarMark},
    },
};

/// Не текст `path` объёмом `bytes` в области `rect`: надпись "двоичный файл" с форматом и
/// размером.
pub(super) fn binary(
    (path, bytes): (&Path, Option<u64>),
    rect: PixelRect,
    (style, views): (&UiStyle, &ViewReader),
    out: &mut DrawList,
) {
    let facts = [format_of(path), bytes.map(size).unwrap_or_default()];
    let facts: Vec<_> = facts.into_iter().filter(|fact| !fact.is_empty()).collect();
    let painter = &mut Painter {
        out,
        style,
        fonts: views.fonts(),
    };
    let notice = Notice {
        icon: painter.file_icon(&name(path), 0).0,
        is_error: false,
        title: t(UiText::BinaryFile).into(),
        detail: facts.join(" · "),
    };
    painter.part(rect, |painter| {
        let background = painter.style.theme.background;
        painter
            .out
            .fill((0.0, rect.width as f32), 0, rect.height, background);
        painter.notice((rect.width, rect.height), &notice);
    });
}

/// Область текста, из которой рисуют.
pub(super) struct TextPainter<'a> {
    pub(super) layout: RowLayout<'a>,
    /// Ряды, уже разложенные видом `Viewport` для этой области; `None` - раскладка здесь.
    pub(super) rows: Option<&'a [Row]>,
    pub(super) decor: &'a TextDecorations,
    /// Курсоры видны.
    pub(super) caret: bool,
    /// Видимость полосы прокрутки; `None` - у текста нет ни полосы, ни отметок.
    pub(super) bar: Option<u32>,
    /// Значок или подпись на фоне под указателем.
    pub(super) hovered: Option<HitSpot>,
}

impl TextPainter<'_> {
    /// Весь текст в область `rect` списка `out`.
    pub(super) fn paint(&self, rect: PixelRect, out: &mut DrawList) {
        out.part(rect, |out| {
            let width = rect.width as f32;
            out.fill(
                (0.0, width),
                0,
                rect.height,
                self.layout.style.theme.background,
            );
            let laid;
            let rows = match self.rows {
                Some(rows) => rows,
                None => {
                    laid = self.layout.rows(rect.height);
                    &laid[..]
                }
            };
            let (first, last) = (rows.first(), rows.last());
            let views = first.map_or(0, |row| row.line)..=last.map_or(0, |row| row.line);
            // Выделения, задевающие видимые строки: начало и конец.
            let selected = (self.layout.editor.carets())
                .map(|caret| caret.bounds())
                .filter(|(from, to)| from != to)
                .filter(|(from, to)| from.line <= *views.end() && to.line >= *views.start());
            let selected: Vec<(TextPosition, TextPosition)> = selected.collect();
            for row in rows {
                if self.doc(row.line).is_none() {
                    self.row(row, &selected, width, out);
                }
                self.gutter(row, out);
            }
            for row in rows.iter().filter(|row| row.row_in_line == 0) {
                self.docs(row, rect, out);
            }
            for row in rows {
                self.note(row, rect.width, out);
            }
            if let Some(alpha) = self.bar {
                self.bar((rect.width, rect.height), alpha, out);
            }
        });
    }

    /// Полоса прокрутки, отметки строки курсора и замечаний; ошибки - поверх предупреждений.
    fn bar(&self, size: (usize, usize), alpha: u32, out: &mut DrawList) {
        let (style, editor) = (self.layout.style, self.editor());
        let bar = ScrollbarGeometry {
            height: size.1,
            line: self.layout.grid.line,
            scale: style.scale.ui,
            rows: editor.rows(),
        };
        if let Some(thumb) = bar.thumb(self.layout.top).filter(|_| alpha > 0) {
            scrollbar::paint(out, style, size, thumb, alpha);
        }
        let mut mark = |line, mark| {
            scrollbar::mark(out, style, size, (editor.row_of(line), editor.rows()), mark);
        };
        mark(editor.caret_position().line, ScrollbarMark::Caret);
        for error in [false, true] {
            for start in self
                .decor
                .problem_lines
                .iter()
                .filter(|start| start.is_error == error)
            {
                mark(start.line, ScrollbarMark::Problem { error });
            }
        }
    }

    fn editor(&self) -> &Editor {
        self.layout.editor
    }

    /// Граница символа `column` ряда от левого края области.
    fn char_edge(&self, row: &Row, column: usize) -> f32 {
        self.layout.char_edge(row, column)
    }

    /// Докблок, который рисуется оформленным на месте строки `line`.
    fn doc(&self, line: usize) -> Option<&pepe_ui::draw::DocBlock> {
        self.layout.doc(self.decor, line)
    }

    /// Ряд без колонок слева: фоны, текст, подчёркивания, подсказки, хвост свёрнутого, курсоры.
    fn row(
        &self,
        row: &Row,
        selected: &[(TextPosition, TextPosition)],
        width: f32,
        out: &mut DrawList,
    ) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        let theme = &style.theme;
        let more = folded_lines_label(self.editor(), row.line).filter(|_| row.last);
        self.backgrounds(row, more.as_deref(), width, out);
        self.selections(row, selected, out);
        let left = grid.gutter + row.continuation_indent - grid.shift + row.first_char_x;
        out.code(&row.laid, (left, row.top), theme.text, self.tint(row));
        self.underlines(row, out);
        for inlay in inlays_between(self.editor(), row.line, row.from, row.to) {
            self.inlay(row, inlay, out);
        }
        if let Some(more) = more.filter(|_| self.is_line_end(row)) {
            let line = self.layout.fonts.lay(Face::Code, &more, style.scale);
            let left = self.char_edge(row, usize::MAX) + grid.cell;
            out.text(&line, (left, row.top), theme.dim);
        }
        if !self.caret {
            return;
        }
        // У ряда, за которым идёт продолжение, курсор в его конце стоит уже в следующем.
        let shown = row.from..row.from + row.laid.stops().len() - usize::from(!row.last);
        let here = self.editor().carets().map(|caret| caret.position);
        for position in here.filter(|at| at.line == row.line && shown.contains(&at.column)) {
            let left = self.char_edge(row, position.column);
            let thick = (CARET_WIDTH * style.scale.ui).round().max(1.0);
            out.fill((left, left + thick), row.top, grid.line, theme.cursor);
        }
    }

    /// Разложен ли в ряду конец строки.
    fn is_line_end(&self, row: &Row) -> bool {
        self.layout.is_line_end(row)
    }

    /// Фоны под текстом: строка курсора, изменённая строка, подпись свёрнутых строк `more` на фоне,
    /// найденное, слово-ссылка.
    fn backgrounds(&self, row: &Row, more: Option<&str>, width: f32, out: &mut DrawList) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        let (theme, ui) = (&style.theme, style.scale.ui);
        let (top, height) = (row.top, grid.line);
        if row.line == self.editor().caret_position().line {
            out.fill((0.0, width), top, height, theme.current);
        }
        if self.decor.changed_lines.binary_search(&row.line).is_ok() {
            out.fill((grid.gutter, width), top, height, theme.changed);
        }
        if let Some(more) = more {
            let edges = self.layout.folded_label_edges(row, more);
            let fill = match self.hovered == Some(HitSpot::FoldedLines(row.line)) {
                true => FILL_ACTIVE,
                false => FILL_SELECTED,
            };
            let inset = style.scale.size(1.0);
            let place = (top + inset as i32, height - 2 * inset);
            out.round(edges, place, FOLD_BADGE_PAD * ui, style.on_text(fill));
        }
        let marks = &self.decor.search_matches;
        let first = marks.partition_point(|mark| mark.0 < row.line);
        for &(_, from, to) in marks[first..].iter().take_while(|mark| mark.0 == row.line) {
            let edges = (self.char_edge(row, from), self.char_edge(row, to));
            out.fill(edges, top, height, theme.found);
        }
        if let Some((_, from, to)) = self.decor.link.filter(|link| link.0 == row.line) {
            let thick = ui.ceil() as usize;
            let under = top + height as i32 - 2 * thick as i32;
            let edges = (self.char_edge(row, from), self.char_edge(row, to));
            out.fill(edges, top, height, theme.shown);
            out.fill(edges, under, thick, theme.text);
        }
    }

    /// Выделения ряда: отступ продолжения не выделяется, выделенный перевод строки показан ещё
    /// одной ячейкой.
    fn selections(&self, row: &Row, selected: &[(TextPosition, TextPosition)], out: &mut DrawList) {
        let grid = self.layout.grid;
        let (start, end) = (row.from, if row.last { usize::MAX } else { row.to });
        for &(from, to) in selected {
            if !(from.line..=to.line).contains(&row.line) {
                continue;
            }
            let low = if from.line == row.line {
                from.column
            } else {
                0
            };
            let high = if to.line == row.line {
                to.column
            } else {
                usize::MAX
            };
            if low >= end || high <= start {
                continue;
            }
            let left = match low > start || row.row_in_line > 0 {
                true => self.char_edge(row, low),
                false => grid.gutter,
            };
            let right = match (high, row.last) {
                (usize::MAX, true) => self.char_edge(row, usize::MAX) + grid.cell,
                (high, _) => self.char_edge(row, high),
            };
            let color = self.layout.style.theme.selection;
            out.fill((left, right), row.top, grid.line, color);
        }
    }

    /// Цвета ряда: участки грамматики с токенами сервера поверх.
    fn tint(&self, row: &Row) -> Option<LineColors> {
        let spans = self.decor.syntax_colors.as_ref()?.get(row.line)?;
        let buffer = self.editor().buffer();
        let base = match row.from {
            0 => 0,
            from => buffer.line_byte(row.line, from),
        };
        let run = self.decor.tokens.as_deref();
        let run = run.map_or(&[][..], |tokens| semantic::on_line(tokens, row.line));
        let spans = match run {
            [] => Arc::clone(spans),
            run => {
                let column = buffer.line_utf16(row.line, row.from);

                semantic::apply_tokens(spans, run, row.laid.text(), base as u32, column).into()
            }
        };

        Some(LineColors { spans, base })
    }

    /// Волны замечаний под строкой; конец за пределом строки - до её конца.
    fn underlines(&self, row: &Row, out: &mut DrawList) {
        let (theme, grid) = (&self.layout.style.theme, self.layout.grid);
        let problems = &self.decor.problems;
        let first = problems.partition_point(|problem| problem.0 < row.line);
        let here = problems[first..].iter().take_while(|it| it.0 == row.line);
        // Ряд задевает место: у ряда, за которым идёт продолжение, его конец - уже следующий ряд.
        let whole = row.row_in_line == 0 && row.last;
        let meets = |from: usize, to: usize| whole || to > row.from && (from < row.to || row.last);
        for &(_, from, to, error) in here.filter(|it| meets(it.1, it.2)) {
            let left = self.char_edge(row, from);
            let right = self.char_edge(row, to).min(self.char_edge(row, usize::MAX));
            out.push(Item::Squiggle {
                edges: (left, right.max(left + grid.cell)),
                bottom: row.top + grid.line as i32,
                color: if error { theme.error } else { theme.warning },
            });
        }
    }

    /// Подсказка в коде на фоне: фон занимает всё своё место, кроме зазоров, подпись - посередине.
    fn inlay(&self, row: &Row, inlay: &Inlay, out: &mut DrawList) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        let (scale, ui) = (style.scale, style.scale.ui);
        let line = self.layout.fonts.lay(Face::Inlay, &inlay.label, scale);
        let right = self.char_edge(row, inlay.at.column);
        let room = inlay.cells() as f32 * grid.cell;
        let pad = INLAY_PAD * ui;
        let width = (room - 2.0 * (INLAY_MARGIN * ui)).max(line.width() + 2.0 * pad);
        let width = width.min(room);
        let left = (right - room + (room - width) / 2.0).round();
        let inset = scale.size(2.0);
        let place = (row.top + inset as i32, grid.line - 2 * inset);
        out.round(
            (left, left + width),
            place,
            pad,
            style.on_text(FILL_SELECTED),
        );
        let text = left + ((width - line.width()) / 2.0).max(0.0);
        let top = scale.centered(Face::Inlay, row.top, grid.line);
        out.text(&line, (text, top), style.theme.dim);
    }

    /// Колонки номеров и значков поверх уехавшего под них: номер (у строки курсора - цветом
    /// `accent`, слева черта), значок реализаций, значок свёртки. У рядов продолжения их нет.
    fn gutter(&self, row: &Row, out: &mut DrawList) {
        let (style, grid, line) = (self.layout.style, self.layout.grid, row.line);
        let (theme, scale, ui) = (&style.theme, style.scale, style.scale.ui);
        let current = line == self.editor().caret_position().line;
        let (fill, color) = match current {
            true => (theme.current, theme.accent),
            false => (theme.background, theme.dim),
        };
        out.fill((0.0, grid.gutter), row.top, grid.line, fill);
        if current {
            let thick = scale.size(2.0) as f32;
            out.fill((0.0, thick), row.top, grid.line, theme.accent);
        }
        if row.row_in_line > 0 {
            return;
        }
        let column = self.signs();
        let number = (self.layout.fonts).lay(Face::Code, &(line + 1).to_string(), scale);
        let left = column - NUMBER_PAD * ui - number.width();
        out.text(&number, (left, row.top), color);
        let hovered = [HitSpot::Fold(line), HitSpot::ImplementationIcon(line)]
            .map(Some)
            .contains(&self.hovered);
        // Значок под указателем - на подложке, цветом текста.
        let mut paint_icon = |icon, size: Size, left: f32, room: f32, mut color| {
            if hovered {
                let edges = (left, left + room * ui);
                out.round(edges, (row.top, grid.line), 4.0 * ui, theme.active);
                color = theme.text;
            }
            let left = left + (room * ui - scale.icon(size)) / 2.0;
            out.icon(
                icon,
                size,
                (left, scale.icon_top(size, row.top, grid.line)),
                color,
            );
        };
        let interfaces = &self.decor.interface_names;
        let interface = interfaces.binary_search_by_key(&line, |mark| mark.line);
        match (self.decor.method_icon(line), interface) {
            (Some(method), _) => {
                let icon = if method.to_parent {
                    Icon::ImplUp
                } else {
                    Icon::ImplDown
                };
                let color = match method.inherited {
                    true => theme.info,
                    false => theme.success,
                };
                paint_icon(icon, Size::S16, column, MARK, color);
            }
            (None, Ok(_)) => paint_icon(Icon::ImplDown, Size::S16, column, MARK, theme.success),
            (None, Err(_)) => {}
        }
        let foldable = &self.decor.foldable;
        let icon = match folded_span(self.editor(), line) {
            Some(_) => Icon::ChevronRight,
            None if foldable.binary_search_by_key(&line, |fold| fold.0).is_ok() => {
                Icon::ChevronDown
            }
            None => return,
        };
        let left = column + (MARK + GIT) * ui;
        paint_icon(icon, Size::S12, left, FOLD, theme.dim);
    }

    /// Левый край колонок значков.
    fn signs(&self) -> f32 {
        self.layout.grid.gutter - (MARK + GIT + FOLD + TEXT_PAD) * self.layout.style.scale.ui
    }

    /// Оформленный докблок строки ряда и значок его вида: у исходного - книга, у оформленного -
    /// код.
    fn docs(&self, row: &Row, rect: PixelRect, out: &mut DrawList) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        let docs = &self.decor.docs;
        let Ok(at) = docs.binary_search_by_key(&row.line, |block| block.head) else {
            return;
        };
        let tall = self.doc(row.line);
        // Значок и оформленный блок под указателем - на подложке, значок - цветом текста.
        let hovered = self.hovered == Some(HitSpot::Docblock(row.line));
        if let Some(block) = tall {
            docblock::paint(
                out,
                (style, self.layout.fonts),
                (self.editor(), block),
                (rect, row.top),
                (grid.gutter, grid.shift),
                hovered,
            );
        }
        debug_assert_eq!(docs[at].head, row.line);
        let (theme, ui) = (&style.theme, style.scale.ui);
        let column = self.signs();
        let color = match hovered {
            true => {
                let edges = (column, column + MARK * ui);
                out.round(edges, (row.top, grid.line), 4.0 * ui, theme.active);
                theme.text
            }
            false => theme.dim,
        };
        let icon = tall.map_or(Icon::Book, |_| Icon::Code);
        let left = column + (MARK * ui - style.scale.icon(Size::S12)) / 2.0;
        let top = style.scale.icon_top(Size::S12, row.top, grid.line);
        out.icon(icon, Size::S12, (left, top), color);
    }

    /// Подпись после конца строки.
    fn note(&self, row: &Row, width: usize, out: &mut DrawList) {
        if let Some((line, at)) = self.layout.note(self.decor, row, width) {
            out.text(&line, at, self.layout.style.theme.dim);
        }
    }
}
