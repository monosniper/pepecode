//! Рисование текста: ряды с фонами, подсветкой и подсказками, курсоры, колонки слева, докблоки и
//! подпись строки.

use std::{path::Path, sync::Arc};

use pepe_core::{
    Editor, Inlay, TextPosition,
    cells::{graphemes, has_invisible},
    diff::ChangeKind,
};
use pepe_lib::{
    infra::util::{name, size},
    viewers::kind::format_of,
};
use pepe_ui::draw::code::inline_diff::{InlinePainter, InlinePlace};
use pepe_ui::{
    draw::{
        DrawList, Face, Icon, Item, Label, Line, LineColors, PixelRect, Size, TextDecorations,
        UiStyle, blend,
        code::{
            CARET_WIDTH, CHANGE_MARK_ALPHA, FILL_ACTIVE, FILL_SELECTED, FOLD, FOLD_BADGE_PAD,
            INLAY_MARGIN, INLAY_PAD, MARK, NUMBER_PAD, TEXT_PAD, folded_lines_label, folded_span,
            inlays_between,
        },
        docblock,
        parts::{Notice, Painter},
    },
    semantic,
    text::{UiText, t},
};

use super::{
    grid::RowLayout,
    view::{Grid, Row},
};
use crate::{
    exec::{
        ViewReader,
        input::{HitSpot, Preedit},
    },
    widget::{
        scroll::ScrollbarGeometry,
        scrollbar::{self, ScrollbarAxis, ScrollbarMark},
    },
};

/// Отступ отметки изменения от края колонки.
const CHANGE_MARK_LEFT: f32 = 2.0;

/// Рисует вместо файла `path`, который открыт не как текст, надпись "двоичный файл" с форматом и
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

/// Подпись свёрнутых под рядом строк. У свёрнутых без изменений она своя и стоит под строкой.
pub(super) fn folded_label(
    editor: &Editor,
    decorations: &TextDecorations,
    row: &Row,
) -> Option<String> {
    let diff = decorations.inline_diff.as_ref();
    let is_unchanged = diff.is_some_and(|diff| diff.is_folded_after(row.line));

    folded_lines_label(editor, row.line).filter(|_| row.last && !is_unchanged)
}

/// Всё, из чего рисуется область текста.
pub(super) struct TextPainter<'a> {
    pub(super) layout: RowLayout<'a>,
    /// Размер окна прокрутки, в котором рисуют.
    pub(super) viewport: (usize, usize),
    /// Ряды из вида `Viewport`, если они годятся для этой области; `None` - ряды нужно разложить.
    pub(super) rows: Option<&'a [Row]>,
    pub(super) decorations: &'a TextDecorations,
    /// Неподтверждённый текст IME.
    pub(super) preedit: Option<&'a Preedit>,
    /// Отмечать ли невидимые символы.
    pub(super) shows_invisibles: bool,
    /// Идёт ли набор в этот текст.
    pub(super) takes_text: bool,
    /// Рисовать ли курсоры.
    pub(super) shows_caret: bool,
    /// Непрозрачность полосы прокрутки; `None` - не рисовать ни полосу, ни отметки на ней.
    pub(super) scrollbar_alpha: Option<u32>,
    /// Значок или подпись на фоне под указателем.
    pub(super) hovered: Option<HitSpot>,
}

impl TextPainter<'_> {
    /// Рисует весь текст в область `rect` списка `out`.
    pub(super) fn paint(&self, rect: PixelRect, out: &mut DrawList) {
        out.viewport(rect, |out| {
            out.fill(
                (0.0, rect.width as f32),
                0,
                rect.height,
                self.layout.style.theme.background,
            );
            let computed_rows;
            let rows = match self.rows {
                Some(rows) => rows,
                None => {
                    computed_rows = self.layout.rows(rect.height);
                    &computed_rows[..]
                }
            };
            let (first_row, last_row) = (rows.first(), rows.last());
            let visible_lines =
                first_row.map_or(0, |row| row.line)..=last_row.map_or(0, |row| row.line);
            // Начало и конец выделений, которые задевают видимые строки.
            let selections = (self.layout.editor.carets())
                .map(|caret| caret.bounds())
                .filter(|(from, to)| from != to)
                .filter(|(from, to)| {
                    from.line <= *visible_lines.end() && to.line >= *visible_lines.start()
                });
            let selections: Vec<(TextPosition, TextPosition)> = selections.collect();
            let inline = self.inline_painter(rect.width as f32);
            let (code, code_area) = self.code_part(rect);
            for row in rows {
                if self.rendered_docblock(row.line).is_none() {
                    self.paint_row_fill(row, rect.width as f32, out);
                    out.viewport(code_area, |out| {
                        code.paint_row(row, &selections, inline.as_ref(), out);
                    });
                }
                self.paint_gutter(row, inline.as_ref(), out);
            }
            if let Some(painter) = &inline {
                self.paint_inline_diff(painter, (&code, code_area), out);
            }
            for row in rows {
                self.paint_change_mark(row, out);
            }
            for row in rows.iter().filter(|row| row.row_in_line == 0) {
                self.paint_docblock(row, rect, out);
            }
            out.viewport(code_area, |out| {
                for row in rows {
                    code.paint_note(row, out);
                }
            });
            if let Some(alpha) = self.scrollbar_alpha {
                self.paint_scrollbar((rect.width, rect.height), alpha, out);
            }
        });
    }

    /// Правая часть области `rect`, в которой код сдвигается вбок, - без колонок номеров и значков, -
    /// и кто её рисует, отсчитывая места от её угла.
    fn code_part(&self, rect: PixelRect) -> (TextPainter<'_>, PixelRect) {
        let layout = &self.layout;
        let left = (layout.grid.gutter.round() as usize).min(rect.width);
        let width = rect.width - left;
        let painter = TextPainter {
            layout: RowLayout {
                grid: Grid {
                    gutter: layout.grid.gutter - left as f32,
                    ..layout.grid
                },
                width,
                preedit: layout.preedit.clone(),
                ..*layout
            },
            viewport: (width, rect.height),
            ..*self
        };
        let area = PixelRect {
            left,
            top: 0,
            width,
            height: rect.height,
        };

        (painter, area)
    }

    /// Рисует полосу прокрутки и отметки строки курсора и замечаний; ошибки - поверх
    /// предупреждений.
    fn paint_scrollbar(&self, size: (usize, usize), alpha: u32, out: &mut DrawList) {
        let (style, editor) = (self.layout.style, self.editor());
        let top_count = self.layout.top_count(size.1);
        let scrollbar = ScrollbarGeometry {
            height: size.1,
            line: self.layout.grid.line,
            scale: style.scale.ui,
            rows: top_count,
        };
        if let Some(thumb) = scrollbar.thumb(self.layout.top).filter(|_| alpha > 0) {
            scrollbar::paint(out, style, ScrollbarAxis::Vertical, size, thumb, alpha);
        }
        let mut paint_mark = |line, kind| {
            scrollbar::mark(out, style, size, (editor.row_of(line), top_count), kind);
        };
        paint_mark(editor.caret_position().line, ScrollbarMark::Caret);
        for is_error in [false, true] {
            for problem in self
                .decorations
                .problem_lines
                .iter()
                .filter(|problem| problem.is_error == is_error)
            {
                paint_mark(problem.line, ScrollbarMark::Problem { error: is_error });
            }
        }
    }

    fn editor(&self) -> &Editor {
        self.layout.editor
    }

    /// Рисует от точки `at` строку `line`, которая сдвигается вместе с кодом.
    fn paint_scrolled(&self, line: &Arc<Line>, at: (f32, i32), color: u32, out: &mut DrawList) {
        out.label(&Label::scrolled(line, at, self.viewport), color);
    }

    /// Граница символа `column` ряда от левого края области.
    fn char_edge(&self, row: &Row, column: usize) -> f32 {
        self.layout.char_edge(row, column)
    }

    /// Докблок, который рисуется оформленным вместо строки `line`.
    fn rendered_docblock(&self, line: usize) -> Option<&pepe_ui::draw::DocBlock> {
        self.layout.rendered_docblock(self.decorations, line)
    }

    /// Рисует ряд без колонок слева: фоны, текст, подчёркивания, подсказки, подпись свёрнутых строк
    /// и курсоры.
    fn paint_row(
        &self,
        row: &Row,
        selections: &[(TextPosition, TextPosition)],
        inline: Option<&InlinePainter>,
        out: &mut DrawList,
    ) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        let theme = &style.theme;
        let folded_label = folded_label(self.editor(), self.decorations, row);
        self.paint_backgrounds(row, folded_label.as_deref(), out);
        if let Some(inline) = inline {
            self.paint_changed_words(row, inline, out);
        }
        self.paint_selections(row, selections, out);
        let left = grid.gutter + row.continuation_indent - grid.shift + row.first_char_x;
        let code = Label::scrolled(&row.laid_line, (left, row.top), self.viewport);
        out.code_label(&code, theme.text, self.line_colors(row));
        self.paint_underlines(row, out);
        if self.shows_invisibles {
            self.paint_invisibles(row, out);
        }
        for inlay in inlays_between(self.editor(), row.line, row.from, row.to) {
            self.paint_inlay(row, inlay, out);
        }
        if let Some(folded_label) = folded_label.filter(|_| self.is_line_end(row)) {
            let line = self
                .layout
                .fonts
                .lay(Face::Code, &folded_label, style.scale);
            let left = self.layout.text_right(row) + grid.cell;
            self.paint_scrolled(&line, (left, row.top), theme.dim, out);
        }
        self.paint_carets(row, out);
    }

    /// Рисует в ряду курсоры, а у главного - неподтверждённый текст IME.
    fn paint_carets(&self, row: &Row, out: &mut DrawList) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        // Если за рядом идёт продолжение строки, курсор на их границе рисуется в следующем ряду.
        let shown_columns =
            row.from..row.from + row.laid_line.stops().len() - usize::from(!row.last);
        let is_shown = |position: &TextPosition| {
            position.line == row.line && shown_columns.contains(&position.column)
        };
        let caret_width = (CARET_WIDTH * style.scale.ui).round().max(1.0);
        let edges = |left: f32| (left, left + caret_width);
        let main_caret = Some(self.editor().caret_position()).filter(is_shown);
        // Место курсора и виден ли он: в неподтверждённом тексте метод ввода его бывает прячет.
        let main_left = main_caret.map(|caret| match self.preedit {
            Some(preedit) => self.paint_preedit(row, caret, preedit, out),
            None => (self.char_edge(row, caret.column), true),
        });
        if let Some((left, _)) = main_left.filter(|_| self.takes_text) {
            out.mark_text_caret(edges(left), row.top, grid.line);
        }
        if !self.shows_caret {
            return;
        }
        let other_count = self.editor().caret_count() - 1;
        let other_carets = self.editor().carets().take(other_count);
        let other_carets = other_carets.map(|caret| caret.position).filter(is_shown);
        let left_edges = other_carets.map(|caret| self.char_edge(row, caret.column));
        let main_left = main_left.filter(|(_, is_visible)| *is_visible);
        for left in left_edges.chain(main_left.map(|(left, _)| left)) {
            out.fill(edges(left), row.top, grid.line, style.theme.cursor);
        }
    }

    /// Рисует неподтверждённый текст IME на месте, раздвинутом перед курсором `caret`, с чертой
    /// снизу. Возвращает левый край курсора внутри него и виден ли он.
    fn paint_preedit(
        &self,
        row: &Row,
        caret: TextPosition,
        preedit: &Preedit,
        out: &mut DrawList,
    ) -> (f32, bool) {
        let Some(line) = &self.layout.preedit else {
            return (self.char_edge(row, caret.column), true);
        };
        let (style, grid) = (self.layout.style, self.layout.grid);
        let gap_left = row
            .laid_line
            .gap_left(caret.column - row.from, line.width());
        let left = self.layout.text_left(row) + gap_left;
        self.paint_scrolled(line, (left, row.top), style.theme.text, out);
        let thickness = style.scale.size(1.0);
        let top = row.top + (grid.line - 2 * thickness) as i32;
        out.fill(
            (left, left + line.width()),
            top,
            thickness,
            style.theme.text,
        );
        let last = line.stops().len() - 1;

        let caret_left = line.stops()[preedit.caret.unwrap_or(0).min(last)];

        (left + caret_left, preedit.caret.is_some())
    }

    /// Отмечает чертой с засечками символы, которых не видно: места нулевой ширины и управляющие
    /// направлением.
    fn paint_invisibles(&self, row: &Row, out: &mut DrawList) {
        let text = row.laid_line.text();
        if !has_invisible(text) {
            return;
        }
        let (style, grid) = (self.layout.style, self.layout.grid);
        let (color, thickness) = (style.theme.warning, style.scale.size(1.0));
        let serif = 2.0 * thickness as f32;
        let tab_width = self.editor().indentation().tab_width;
        let columns = graphemes(text, 0, tab_width)
            .flat_map(|grapheme| grapheme.invisible_columns().collect::<Vec<_>>());
        let shown_range = 0.0..self.layout.width as f32;
        for column in columns {
            let left = self.char_edge(row, row.from + column).round();
            if !shown_range.contains(&left) {
                continue;
            }
            let edges = (left, left + thickness as f32);
            out.fill(edges, row.top, grid.line, color);
            for top in [row.top, row.top + (grid.line - thickness) as i32] {
                out.fill((edges.0 - serif, edges.1 + serif), top, thickness, color);
            }
        }
    }

    /// Кончается ли в ряду его строка.
    fn is_line_end(&self, row: &Row) -> bool {
        self.layout.is_line_end(row)
    }

    /// Рисует фон ряда во всю ширину `width`: строки курсора и изменённой.
    fn paint_row_fill(&self, row: &Row, width: f32, out: &mut DrawList) {
        let (theme, grid) = (&self.layout.style.theme, self.layout.grid);
        let (top, height) = (row.top, grid.line);
        if row.line == self.editor().caret_position().line {
            out.fill((0.0, width), top, height, theme.current);
        }
        let fills = &self.decorations.line_fills;
        let index = fills.partition_point(|(lines, _)| lines.end <= row.line);
        if let Some((_, fill)) = fills
            .get(index)
            .filter(|(lines, _)| lines.contains(&row.line))
        {
            out.fill((grid.gutter, width), top, height, fill.color(theme));
        }
    }

    /// Рисует фоны под текстом: подписи свёрнутых строк, найденного и слова-ссылки.
    fn paint_backgrounds(&self, row: &Row, folded_label: Option<&str>, out: &mut DrawList) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        let (theme, ui) = (&style.theme, style.scale.ui);
        let (top, height) = (row.top, grid.line);
        if let Some(folded_label) = folded_label {
            let edges = self.layout.folded_label_edges(row, folded_label);
            let fill = match self.hovered == Some(HitSpot::FoldedLines(row.line)) {
                true => FILL_ACTIVE,
                false => FILL_SELECTED,
            };
            let inset = style.scale.size(1.0);
            let vertical = (top + inset as i32, height - 2 * inset);
            out.round(edges, vertical, FOLD_BADGE_PAD * ui, style.on_text(fill));
        }
        let matches = &self.decorations.search_matches;
        let first_match = matches.partition_point(|search_match| search_match.0 < row.line);
        for &(_, from, to) in matches[first_match..]
            .iter()
            .take_while(|search_match| search_match.0 == row.line)
        {
            for edges in self.layout.char_ranges(row, from, to) {
                out.fill(edges, top, height, theme.found);
            }
        }
        if let Some((_, from, to)) = self.decorations.link.filter(|link| link.0 == row.line) {
            let thickness = ui.ceil() as usize;
            let underline_top = top + height as i32 - 2 * thickness as i32;
            for edges in self.layout.char_ranges(row, from, to) {
                out.fill(edges, top, height, theme.shown);
                out.fill(edges, underline_top, thickness, theme.text);
            }
        }
    }

    /// Рисует выделения ряда. Отступ продолжения строки не выделяется, а выделенный перевод строки
    /// показан ещё одной ячейкой.
    fn paint_selections(
        &self,
        row: &Row,
        selections: &[(TextPosition, TextPosition)],
        out: &mut DrawList,
    ) {
        let grid = self.layout.grid;
        let (row_start, row_end) = (row.from, if row.last { usize::MAX } else { row.to });
        for &(from, to) in selections {
            if !(from.line..=to.line).contains(&row.line) {
                continue;
            }
            let from_column = if from.line == row.line {
                from.column
            } else {
                0
            };
            let to_column = if to.line == row.line {
                to.column
            } else {
                usize::MAX
            };
            if from_column >= row_end || to_column <= row_start {
                continue;
            }
            let color = self.layout.style.theme.selection;
            // Выделенный перевод строки показан справа от текста и у строки справа налево.
            if row.laid_line.is_reordered() {
                for edges in self.layout.char_ranges(row, from_column, to_column) {
                    out.fill(edges, row.top, grid.line, color);
                }
                if to_column == usize::MAX && row.last {
                    let right = self.layout.text_right(row);
                    out.fill((right, right + grid.cell), row.top, grid.line, color);
                }
                continue;
            }
            let left = match from_column > row_start || row.row_in_line > 0 {
                true => self.char_edge(row, from_column),
                false => grid.gutter,
            };
            let right = match (to_column, row.last) {
                (usize::MAX, true) => self.char_edge(row, usize::MAX) + grid.cell,
                (to_column, _) => self.char_edge(row, to_column),
            };
            out.fill((left, right), row.top, grid.line, color);
        }
    }

    /// Цвета ряда: участки грамматики, поверх которых легли токены сервера.
    fn line_colors(&self, row: &Row) -> Option<LineColors> {
        let spans = self.decorations.syntax_colors.as_ref()?.get(row.line)?;
        let buffer = self.editor().buffer();
        let base_byte = match row.from {
            0 => 0,
            from => buffer.line_byte(row.line, from),
        };
        let tokens = self.decorations.tokens.as_deref();
        let tokens = tokens.map_or(&[][..], |tokens| tokens.on_line(row.line));
        let spans = match tokens {
            [] => Arc::clone(spans),
            tokens => {
                let column = buffer.line_utf16(row.line, row.from);

                semantic::apply_tokens(
                    spans,
                    tokens,
                    row.laid_line.text(),
                    base_byte as u32,
                    column,
                )
                .into()
            }
        };

        Some(LineColors {
            spans,
            base: base_byte,
        })
    }

    /// Рисует волны замечаний под текстом; замечание за концом строки кончается вместе с ней.
    fn paint_underlines(&self, row: &Row, out: &mut DrawList) {
        let (theme, grid) = (&self.layout.style.theme, self.layout.grid);
        let problems = &self.decorations.problems;
        let first_problem = problems.partition_point(|problem| problem.0 < row.line);
        let row_problems = problems[first_problem..]
            .iter()
            .take_while(|it| it.0 == row.line);
        // Если за рядом идёт продолжение строки, граница между ними принадлежит уже следующему
        // ряду.
        let is_whole_line = row.row_in_line == 0 && row.last;
        let touches_row =
            |from: usize, to: usize| is_whole_line || to > row.from && (from < row.to || row.last);
        for &(_, from, to, is_error) in row_problems.filter(|it| touches_row(it.1, it.2)) {
            for (left, right) in self.layout.char_ranges(row, from, to) {
                let right = right.min(self.layout.text_right(row));
                out.push(Item::Squiggle {
                    edges: (left, right.max(left + grid.cell)),
                    bottom: row.top + grid.line as i32,
                    color: if is_error { theme.error } else { theme.warning },
                });
            }
        }
    }

    /// Рисует подсказку в коде. Её фон занимает всё отведённое место, кроме зазоров, а надпись
    /// стоит посередине.
    fn paint_inlay(&self, row: &Row, inlay: &Inlay, out: &mut DrawList) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        let (scale, ui) = (style.scale, style.scale.ui);
        let line = self.layout.fonts.lay(Face::Inlay, &inlay.label, scale);
        let (place_left, available_width) = self.layout.inlay_place(row, inlay);
        let right = self.layout.text_left(row) + place_left + available_width;
        let padding = INLAY_PAD * ui;
        let width = (available_width - 2.0 * (INLAY_MARGIN * ui)).max(line.width() + 2.0 * padding);
        let width = width.min(available_width);
        let left = (right - available_width + (available_width - width) / 2.0).round();
        let inset = scale.size(2.0);
        let vertical = (row.top + inset as i32, grid.line - 2 * inset);
        out.round(
            (left, left + width),
            vertical,
            padding,
            style.on_text(FILL_SELECTED),
        );
        let text_left = left + ((width - line.width()) / 2.0).max(0.0);
        let top = scale.centered(Face::Inlay, row.top, grid.line);
        self.paint_scrolled(&line, (text_left, top), style.theme.dim, out);
    }

    /// Что рисует сравнение прямо в тексте, если оно показано.
    fn inline_painter(&self, width: f32) -> Option<InlinePainter<'_>> {
        let (editor, grid) = (self.editor(), self.layout.grid);

        Some(InlinePainter {
            diff: self.decorations.inline_diff.as_ref()?,
            new: editor.buffer().snapshot(),
            place: InlinePlace {
                width,
                icons_left: self.layout.icons_left(),
                gutter: grid.gutter,
                shift: grid.shift,
                tab_width: editor.indentation().tab_width,
            },
            style: self.layout.style,
            fonts: self.layout.fonts,
        })
    }

    fn paint_changed_words(&self, row: &Row, inline: &InlinePainter, out: &mut DrawList) {
        let (added, _) = self.layout.style.theme.changed_words();
        for word in inline.changed_words(row.line) {
            for edges in self.layout.char_ranges(row, word.start, word.end) {
                out.fill(edges, row.top, self.layout.grid.line, added);
            }
        }
    }

    /// Рисует в пустых рядах удалённые строки и подписи свёрнутых.
    fn paint_inline_diff(
        &self,
        painter: &InlinePainter,
        (code, code_area): (&TextPainter, PixelRect),
        out: &mut DrawList,
    ) {
        let hovered_line = match self.hovered {
            Some(HitSpot::RemovedLine(line)) => Some(line),
            _ => None,
        };
        let height = code_area.height;
        for (gap, top) in self.layout.visible_gaps(height) {
            if let Some(change) = painter.diff.removed_before(gap.next_line) {
                painter.paint_removed(change, (top, height), out);
                if let Some(line) = hovered_line.filter(|line| change.old.contains(line)) {
                    let offset = (line - change.old.start) * self.layout.grid.line;
                    let row = (line, top + offset as i32);
                    out.viewport(code_area, |out| code.paint_removed_note(row, out));
                }
            } else if let Some(fold) = painter.diff.fold_before(gap.next_line) {
                let is_hovered = self.hovered == Some(HitSpot::UnchangedLines(fold.0));
                painter.paint_fold(fold, (top, is_hovered), out);
            }
        }
    }

    /// Рисует колонки номеров и значков поверх текста, уехавшего под них при прокрутке вбок: номер
    /// строки, значок реализаций и значок свёртки. Номер строки курсора - цвета `accent`, и слева
    /// от него черта. В рядах продолжения строки колонки пусты.
    fn paint_gutter(&self, row: &Row, inline: Option<&InlinePainter>, out: &mut DrawList) {
        let (style, grid, line) = (self.layout.style, self.layout.grid, row.line);
        let (theme, scale, ui) = (&style.theme, style.scale, style.scale.ui);
        let is_current = line == self.editor().caret_position().line;
        let (fill, color) = match is_current {
            true => (theme.current, theme.accent),
            false => (theme.background, theme.dim),
        };
        let is_new = inline.is_some_and(|inline| inline.diff.change_of(line).is_some());
        let fill = if is_new { theme.changed } else { fill };
        out.fill((0.0, grid.gutter), row.top, grid.line, fill);
        if is_current {
            let thickness = scale.size(2.0) as f32;
            out.fill((0.0, thickness), row.top, grid.line, theme.accent);
        }
        if row.row_in_line > 0 {
            return;
        }
        let icons_left = self.layout.icons_left();
        let number = (line + 1).to_string();
        let number_row = ((0.0, icons_left - NUMBER_PAD * ui), row.top, grid.line);
        let fonts = self.layout.fonts;
        Painter { out, style, fonts }.row_aside((Face::Code, &number), number_row, color);
        if let Some(inline) = inline {
            inline.paint_gutter(line, row.top, out);
        }
        // Под значком, на который наведён указатель, рисуется подложка, а сам он - цвета текста.
        let mut paint_icon = |(icon, spot), size: Size, left: f32, column_width: f32, mut color| {
            if self.hovered == Some(spot) {
                let edges = (left, left + column_width * ui);
                out.round(edges, (row.top, grid.line), 4.0 * ui, theme.active);
                color = theme.text;
            }
            let left = left + (column_width * ui - scale.icon(size)) / 2.0;
            out.icon(
                icon,
                size,
                (left, scale.icon_top(size, row.top, grid.line)),
                color,
            );
        };
        let implementations = HitSpot::ImplementationIcon(line);
        let interfaces = &self.decorations.interface_names;
        let interface_mark = interfaces.binary_search_by_key(&line, |mark| mark.line);
        match (self.decorations.method_icon(line), interface_mark) {
            (Some(method), _) => {
                let icon = if method.to_parent {
                    Icon::ImplUp
                } else {
                    Icon::ImplDown
                };
                let color = match method.is_inherited {
                    true => theme.info,
                    false => theme.success,
                };
                paint_icon((icon, implementations), Size::S16, icons_left, MARK, color);
            }
            (None, Ok(_)) => {
                let icon = (Icon::ImplDown, implementations);
                paint_icon(icon, Size::S16, icons_left, MARK, theme.success)
            }
            (None, Err(_)) => {}
        }
        let foldable = &self.decorations.foldable;
        let is_unchanged = inline.is_some_and(|inline| inline.diff.is_folded_after(line));
        let icon = match folded_span(self.editor(), line) {
            // У свёрнутого без изменений своя подпись под строкой.
            _ if is_unchanged => return,
            Some(_) => Icon::ChevronRight,
            None if foldable.binary_search_by_key(&line, |fold| fold.0).is_ok() => {
                Icon::ChevronDown
            }
            None => return,
        };
        let left = grid.gutter - (FOLD + TEXT_PAD) * ui;
        paint_icon(
            (icon, HitSpot::Fold(line)),
            Size::S12,
            left,
            FOLD,
            theme.dim,
        );
    }

    /// Рисует отметку изменения у ряда: полосу, а под последним рядом перед удалённым - уголок. Под
    /// указателем отметка ярче и шире.
    fn paint_change_mark(&self, row: &Row, out: &mut DrawList) {
        let Some((index, change)) = self.decorations.line_change(row.line, row.last) else {
            return;
        };
        let (theme, scale) = (&self.layout.style.theme, self.layout.style.scale);
        let line_height = self.layout.grid.line;
        // У изменённого места строк бывает больше, чем было: лишние отмечены добавленными.
        let is_extra = row.line - change.new.start.min(row.line) >= change.old.len();
        let color = match change.kind() {
            ChangeKind::Deleted => theme.deleted,
            ChangeKind::Modified if !is_extra => theme.modified,
            ChangeKind::Modified | ChangeKind::Added => theme.added,
        };
        let is_hovered = self.hovered == Some(HitSpot::LineChange(index));
        let color = match is_hovered {
            true => color,
            false => blend(theme.background, color, CHANGE_MARK_ALPHA),
        };
        let left = self.layout.icons_left() + (MARK + CHANGE_MARK_LEFT) * scale.ui;
        if change.kind() == ChangeKind::Deleted {
            let (width, height) = (6.0 * scale.ui, scale.size(8.0));
            // Удалено начало файла: строки до отметки нет, и она стоит у верхнего края.
            let edge = match change.new.start {
                0 => row.top - ((row.row_in_line * line_height) as i32),
                _ => row.top + line_height as i32,
            };
            let half = height as f32 / 2.0;
            for step in 0..height {
                let distance = (step as f32 + 0.5 - half).abs() / half;
                let right = left + width * (1.0 - distance);
                let top = edge + step as i32 - height as i32 / 2;
                out.fill((left, right), top, 1, color);
            }
            return;
        }
        let width = if is_hovered { 5.0 } else { 3.0 };
        let is_first = row.line == change.new.start && row.row_in_line == 0;
        let is_last = row.line + 1 == change.new.end && row.last;
        let inset = scale.size(2.0);
        let top = row.top + if is_first { inset as i32 } else { 0 };
        let height = line_height - inset * (usize::from(is_first) + usize::from(is_last));
        out.fill((left, left + width * scale.ui), top, height, color);
    }

    /// Рисует докблок, который начинается в этом ряду, и значок, переключающий его вид: у исходного
    /// текста это книга, у оформленного - код.
    fn paint_docblock(&self, row: &Row, rect: PixelRect, out: &mut DrawList) {
        let (style, grid) = (self.layout.style, self.layout.grid);
        let docs = &self.decorations.docs;
        if (docs.binary_search_by_key(&row.line, |block| block.head)).is_err() {
            return;
        }
        let rendered_block = self.rendered_docblock(row.line);
        // Значок и оформленный блок под указателем лежат на подложке, а значок ещё и цвета текста.
        let is_hovered = self.hovered == Some(HitSpot::Docblock(row.line));
        if let Some(block) = rendered_block {
            docblock::paint(
                out,
                (style, self.layout.fonts),
                (self.editor(), block),
                (rect, row.top),
                (grid.gutter, grid.shift),
                is_hovered,
            );
        }
        let (theme, ui) = (&style.theme, style.scale.ui);
        let icons_left = self.layout.icons_left();
        let color = match is_hovered {
            true => {
                let edges = (icons_left, icons_left + MARK * ui);
                out.round(edges, (row.top, grid.line), 4.0 * ui, theme.active);
                theme.text
            }
            false => theme.dim,
        };
        let icon = rendered_block.map_or(Icon::Book, |_| Icon::Code);
        let left = icons_left + (MARK * ui - style.scale.icon(Size::S12)) / 2.0;
        let top = style.scale.icon_top(Size::S12, row.top, grid.line);
        out.icon(icon, Size::S12, (left, top), color);
    }

    /// Рисует подпись после конца строки.
    fn paint_note(&self, row: &Row, out: &mut DrawList) {
        let layout = &self.layout;
        if let Some((label, _)) = layout.note(self.decorations, row, layout.width) {
            out.label(&label, layout.style.theme.dim);
        }
    }

    /// Рисует подпись удалённой строки `row`: её номер в прежнем тексте и верх ряда.
    fn paint_removed_note(&self, row: (usize, i32), out: &mut DrawList) {
        let layout = &self.layout;
        if let Some((_, label, _)) = layout.removed_note(self.decorations, row, layout.width) {
            out.label(&label, layout.style.theme.dim);
        }
    }
}
