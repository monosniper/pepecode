//! Раскладка подсказки: переносит прозу по словам, сохраняя начертания кусков, код - по строкам,
//! раскладывает блоки описания и таблицы.

use pepe_core::{
    TAB_WIDTH,
    cells::{advance, graphemes},
};

use crate::{
    draw::{
        Face,
        hover_card::{CARD, CONTINUATION_INDENT, InfoRow, InfoStyle, MAX_LINES, RunStyle},
    },
    markdown::{Block, BlockKind},
    syntax::Span,
};

/// Строка кода подсказки: текст и участки подсветки в байтах этого текста.
pub(crate) struct CodeLine {
    pub(crate) text: String,
    pub(crate) colors: Vec<Span>,
}

/// Цвета описания: обычный и полужирный текст, подложка кода в строке.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InfoColors {
    pub(crate) plain: u32,
    pub(crate) strong: u32,
    pub(crate) fill: u32,
}

/// Кусок строки описания одного вида: `x` - левый край от начала строки.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextRun {
    pub(crate) text: String,
    pub(crate) style: RunStyle,
    pub(crate) face: Face,
    pub(crate) x: f32,
}

/// Строки блока описания, которые набираются по словам. Набор идёт от `left` до `right`.
struct LineWrapper {
    lines: Vec<Vec<TextRun>>,
    line: Vec<TextRun>,
    x: f32,
    left: f32,
    right: f32,
}

impl LineWrapper {
    fn new(left: f32, right: f32) -> Self {
        Self {
            lines: Vec::new(),
            line: Vec::new(),
            x: left,
            left,
            right,
        }
    }

    fn wrap(&mut self) {
        self.lines.push(std::mem::take(&mut self.line));
        self.x = self.left;
    }

    fn finish(mut self) -> Vec<Vec<TextRun>> {
        if !self.line.is_empty() {
            self.lines.push(self.line);
        }

        self.lines
    }
}

/// Измеряет ширину текста начертанием при масштабе раскладки.
type MeasureFn<'a> = &'a mut dyn FnMut(Face, &str) -> f32;

/// Раскладывает описания, измеряя текст переданной функцией.
pub(crate) struct TextSetter<'a>(pub(crate) MeasureFn<'a>);

impl TextSetter<'_> {
    fn measure(&mut self, face: Face, text: &str) -> f32 {
        (self.0)(face, text)
    }

    /// Переносит `text` начертанием `face` по словам на строки не шире `max_width`. Слово, которое
    /// шире строки, переносится по символам.
    pub(crate) fn wrap_measured(&mut self, face: Face, text: &str, max_width: f32) -> Vec<String> {
        let space_width = self.measure(face, " ");
        let (mut lines, mut line, mut width) = (Vec::new(), String::new(), 0.0);
        for word in text.split_whitespace() {
            let word_width = self.measure(face, word);
            if !line.is_empty() && width + space_width + word_width > max_width {
                lines.push(std::mem::take(&mut line));
                width = 0.0;
            }
            if !line.is_empty() {
                line.push(' ');
                width += space_width;
            }
            if word_width > max_width {
                // Перед таким словом строка уже кончилась: каждый кусок начинает новую.
                for piece in self.split_word(face, word, max_width) {
                    if !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                    }
                    width = self.measure(face, &piece);
                    line = piece;
                }
                continue;
            }
            line.push_str(word);
            width += word_width;
        }
        if !line.is_empty() {
            lines.push(line);
        }

        lines
    }

    /// Режет слово `word` по графемам на куски не шире `max_width`; одна графема помещается всегда.
    fn split_word(&mut self, face: Face, word: &str, max_width: f32) -> Vec<String> {
        let (mut pieces, mut piece) = (Vec::new(), String::new());
        for grapheme in graphemes(word, 0, TAB_WIDTH) {
            let len = piece.len();
            piece.push_str(grapheme.text);
            if self.measure(face, &piece) > max_width && len > 0 {
                piece.truncate(len);
                pieces.push(std::mem::take(&mut piece));
                piece.push_str(grapheme.text);
            }
        }
        if !piece.is_empty() {
            pieces.push(piece);
        }

        pieces
    }

    /// Переносит строку кода `row` по пробелам и запятым на строки не шире `max_width`. Строки
    /// продолжения отступают на `CONTINUATION_INDENT` пробелов больше самой строки. Цвета подсветки
    /// сдвигаются вместе с текстом. Больше `MAX_LINES` строк карточка не покажет, и дальше них текст
    /// не раскладывается.
    pub(crate) fn wrap_code(&mut self, row: &InfoRow, max_width: f32) -> Vec<CodeLine> {
        let text = row.text;
        let cell = self.measure(Face::Mono, "x").max(1.0);
        let columns = ((max_width / cell).floor() as usize).max(1);
        let indent = &text[..text.len() - text.trim_start().len()];
        let mut continuation_prefix = format!("{indent}{}", " ".repeat(CONTINUATION_INDENT));
        // В узкой карточке отступ оставляет строке не меньше половины ширины.
        if advance(&continuation_prefix, 0, TAB_WIDTH) > columns / 2 {
            continuation_prefix = " ".repeat(columns / 2);
        }
        let mut lines = Vec::new();
        let mut start = 0;
        let mut prefix = String::new();
        while start < text.len() && lines.len() < MAX_LINES {
            let rest_of_text = &text[start..];
            let room = max_width - self.measure(Face::Mono, &prefix);
            let max_end = self.fitting_code(rest_of_text, room);
            let end = match max_end == rest_of_text.len() {
                true => max_end,
                false => {
                    // Режем после последнего пробела или запятой, которые помещаются в строку, а
                    // если их нет - на последнем поместившемся символе.
                    rest_of_text[..max_end]
                        .char_indices()
                        .filter(|&(_, ch)| ch == ' ' || ch == ',')
                        .map(|(byte, ch)| byte + ch.len_utf8())
                        .rfind(|&byte| byte > 0 && !rest_of_text[..byte].trim().is_empty())
                        .unwrap_or(max_end)
                }
            };
            let piece = &rest_of_text[..end];
            let shown_text = match prefix.is_empty() {
                true => piece.trim_end().to_owned(),
                false => format!("{prefix}{}", piece.trim()),
            };
            let skipped_len = match prefix.is_empty() {
                true => 0,
                false => piece.len() - piece.trim_start().len(),
            };
            let color_offset = (start + skipped_len) as i64 - prefix.len() as i64;
            let end_in_text = start + end;
            let colors = (row.colors.iter())
                .filter(|&&(color_start, color_end, _)| {
                    (color_end as usize) > start && (color_start as usize) < end_in_text
                })
                .map(|&(color_start, color_end, kind)| {
                    let color_start =
                        (color_start as i64 - color_offset).max(prefix.len() as i64) as u32;
                    // Пробелы на краях куска не показаны.
                    let color_end = ((color_end as usize).min(end_in_text) as i64 - color_offset)
                        .clamp(0, shown_text.len() as i64)
                        as u32;
                    (color_start, color_end, kind)
                })
                .filter(|&(color_start, color_end, _)| color_start < color_end)
                .collect();
            lines.push(CodeLine {
                text: shown_text,
                colors,
            });
            start += end;
            prefix.clone_from(&continuation_prefix);
        }
        if lines.is_empty() {
            lines.push(CodeLine {
                text: String::new(),
                colors: Vec::new(),
            });
        }

        lines
    }

    /// Сколько байтов от начала строки кода `text` помещаются в ширину `room`; одна графема
    /// помещается всегда.
    fn fitting_code(&mut self, text: &str, room: f32) -> usize {
        if self.measure(Face::Mono, text) <= room {
            return text.len();
        }
        let ends: Vec<usize> = graphemes(text, 0, TAB_WIDTH)
            .map(|grapheme| grapheme.byte + grapheme.text.len())
            .collect();
        let count = ends.partition_point(|&end| self.measure(Face::Mono, &text[..end]) <= room);

        ends[count.saturating_sub(1)]
    }

    /// Дописывает куски `runs` в `wrapper`, перенося их по словам. Слово, которое шире строки,
    /// режется по символам, а `\n` в куске начинает новую строку.
    fn add_runs(
        &mut self,
        wrapper: &mut LineWrapper,
        runs: &[(String, RunStyle)],
        info_style: InfoStyle,
        scale: f32,
    ) {
        for (text, style) in runs {
            let face = info_style.face(style);
            let padding = match style {
                RunStyle::Code => 2.0 * info_style.pad * scale,
                _ => 0.0,
            };
            for word in text.split_inclusive([' ', '\n']) {
                let ends_line = word.ends_with('\n');
                let word = word.trim_end_matches('\n');
                let word_width = self.measure(face, word.trim_end()) + padding;
                if wrapper.x > wrapper.left && wrapper.x + word_width > wrapper.right {
                    wrapper.wrap();
                }
                let pieces = match word_width > wrapper.right - wrapper.left {
                    true => self.split_word(face, word, wrapper.right - wrapper.left - padding),
                    false => vec![word.to_owned()],
                };
                for (index, text) in pieces.into_iter().enumerate() {
                    if index > 0 && wrapper.x > wrapper.left {
                        wrapper.wrap();
                    }
                    let width = self.measure(face, &text) + padding;
                    wrapper.line.push(TextRun {
                        text,
                        style: style.clone(),
                        face,
                        x: wrapper.x,
                    });
                    wrapper.x += width;
                }
                if ends_line {
                    wrapper.wrap();
                }
            }
        }
    }

    /// Ширина кусков `runs`, поставленных в одну строку.
    fn run_width(&mut self, runs: &[(String, RunStyle)], info_style: InfoStyle) -> f32 {
        (runs.iter())
            .map(|(text, style)| self.measure(info_style.face(style), text))
            .sum()
    }

    /// Раскладывает описание `source` (Markdown) по блокам на строки не шире `max_width`. Пункт
    /// списка получает маркер и отступ, заголовок - полужирное начертание, блок кода - поля
    /// `info_style.block`. В строках таблицы первая ячейка стоит колонкой по самой широкой в
    /// таблице, а остальные идут правее неё. Слово, которое шире строки, режется по символам.
    /// Строка заголовка таблицы без текста пропускается.
    pub(crate) fn lay_blocks(
        &mut self,
        source: &str,
        max_width: f32,
        scale: f32,
        info_style: InfoStyle,
    ) -> Vec<(BlockKind, Vec<Vec<TextRun>>)> {
        let blocks = crate::markdown::blocks(source);
        let mut laid_blocks = Vec::new();
        let mut label_column: Option<f32> = None;
        let mut item_indent = info_style.bullet;
        for (block_index, block) in blocks.iter().enumerate() {
            let mut block_runs = styled_runs(block);
            // В блоке кода в рамке (`info_style.block`) у кусков нет своих подложек.
            let is_boxed = block.kind == BlockKind::Code && info_style.block > 0.0;
            for (_, style) in &mut block_runs {
                if is_boxed {
                    *style = RunStyle::Block;
                } else if matches!(block.kind, BlockKind::Heading(_)) && *style == RunStyle::Plain {
                    *style = RunStyle::Strong;
                }
            }
            let BlockKind::Row(_) = block.kind else {
                label_column = None;
                let mut wrapper = match &block.kind {
                    BlockKind::Item(depth, mark) => {
                        // Без маркера - продолжение прошлого пункта.
                        if !mark.is_empty() {
                            item_indent = match mark.ends_with('.') {
                                true => info_style.number,
                                false => info_style.bullet,
                            };
                        }
                        let indent = item_indent * scale;
                        let mut wrapper =
                            LineWrapper::new((*depth as f32 + 1.0) * indent, max_width);
                        wrapper.line.push(TextRun {
                            text: mark.clone(),
                            style: RunStyle::Plain,
                            face: info_style.body,
                            x: *depth as f32 * indent,
                        });
                        wrapper
                    }
                    BlockKind::Code => LineWrapper::new(
                        info_style.block * scale,
                        max_width - info_style.block * scale,
                    ),
                    _ => LineWrapper::new(0.0, max_width),
                };
                self.add_runs(&mut wrapper, &block_runs, info_style, scale);
                laid_blocks.push((block.kind.clone(), wrapper.finish()));
                continue;
            };
            let cells = split_into_cells(&block_runs);
            if (cells.iter().flatten()).all(|(text, _)| text.trim().is_empty()) {
                continue;
            }
            let label_column = match label_column {
                Some(label_column) => label_column,
                None => {
                    let mut max_label_width: f32 = 0.0;
                    for next_block in &blocks[block_index..] {
                        if !matches!(next_block.kind, BlockKind::Row(_)) {
                            break;
                        }
                        let label_runs = split_into_cells(&styled_runs(next_block)).swap_remove(0);
                        max_label_width =
                            max_label_width.max(self.run_width(&label_runs, info_style));
                    }
                    let width = (max_label_width + info_style.cell * scale).min(max_width / 2.0);
                    label_column = Some(width);
                    width
                }
            };
            let mut label = LineWrapper::new(0.0, label_column - info_style.cell * scale);
            self.add_runs(&mut label, &cells[0], info_style, scale);
            let mut rest = LineWrapper::new(label_column, max_width);
            for (cell_index, cell) in cells.iter().enumerate().skip(1) {
                if cell_index > 1 && rest.x > rest.left {
                    rest.x += self.measure(info_style.body, " ");
                }
                self.add_runs(&mut rest, cell, info_style, scale);
            }
            let (label, rest) = (label.finish(), rest.finish());
            let lines = (0..label.len().max(rest.len()))
                .map(|index| {
                    let mut line = label.get(index).cloned().unwrap_or_default();
                    line.extend(rest.get(index).cloned().unwrap_or_default());
                    line
                })
                .collect();
            laid_blocks.push((block.kind.clone(), lines));
        }

        laid_blocks
    }

    /// Ширина описания `source` (Markdown), разложенного на строки не шире `max_width`.
    pub(crate) fn doc_width(&mut self, source: &str, max_width: f32, scale: f32) -> f32 {
        let lines = self.lay_doc(source, max_width, scale);
        let rights = lines.iter().filter_map(|line| line.last()).map(|run| {
            let padding = match run.style {
                RunStyle::Code => 2.0 * CARD.pad * scale,
                _ => 0.0,
            };

            run.x + self.measure(run.face, run.text.trim_end()) + padding
        });

        rights.fold(0.0, f32::max)
    }

    /// Раскладывает описание `source` (Markdown) на строки не шире `max_width`. Между блоками
    /// ставится пустая строка, а пункты списка и строки таблицы идут подряд.
    pub(crate) fn lay_doc(
        &mut self,
        source: &str,
        max_width: f32,
        scale: f32,
    ) -> Vec<Vec<TextRun>> {
        let mut lines: Vec<Vec<TextRun>> = Vec::new();
        let mut was_tight = false;
        for (kind, block) in self.lay_blocks(source, max_width, scale, CARD) {
            let is_tight = matches!(kind, BlockKind::Item(..) | BlockKind::Row(_));
            if !lines.is_empty() && !(is_tight && was_tight) {
                lines.push(Vec::new());
            }
            was_tight = is_tight;
            lines.extend(block);
        }

        lines
    }
}

/// Делит куски строки таблицы `runs` по ячейкам.
fn split_into_cells(runs: &[(String, RunStyle)]) -> Vec<Vec<(String, RunStyle)>> {
    let mut cells = vec![Vec::new()];
    for (text, style) in runs {
        for (part_index, part) in text.split(crate::markdown::CELL).enumerate() {
            if part_index > 0 {
                cells.push(Vec::new());
            }
            if let Some(cell) = cells.last_mut()
                && !part.is_empty()
            {
                cell.push((part.to_owned(), style.clone()));
            }
        }
    }

    cells
}

/// Куски блока описания с их видом.
fn styled_runs(block: &Block) -> Vec<(String, RunStyle)> {
    (block.runs.iter())
        .map(|run| {
            let run_style = match (&run.url, run.style) {
                (Some(url), _) => RunStyle::Link(url.clone()),
                (None, style) if style.code => RunStyle::Code,
                (None, style) if style.strong => RunStyle::Strong,
                (None, style) if style.emphasis => RunStyle::Italic,
                _ => RunStyle::Plain,
            };
            // Перевод строки в блоке кода остаётся отдельным от соседних слов и начинает новую
            // строку.
            let text = match block.kind {
                BlockKind::Code => run.text.replace('\n', " \n"),
                _ => run.text.clone(),
            };

            (text, run_style)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Строка кода переносится по своей ширине, а не по числу символов: таб и иероглиф шире буквы.
    #[test]
    fn code_is_wrapped_by_its_measured_width() {
        let width = |text: &str| -> f32 {
            let cells = text.chars().map(|char| match char {
                '\t' => 4.0,
                '漢' => 2.0,
                _ => 1.0,
            });

            cells.sum()
        };
        let mut measure = |_: Face, text: &str| width(text);
        let mut setter = TextSetter(&mut measure);
        for text in [
            "\t\tодин два три четыре",
            "漢漢漢漢漢漢漢漢漢漢漢漢",
            "abcdefghij klmnop",
        ] {
            let row = InfoRow {
                text,
                colors: &[],
                code: true,
            };
            let lines = setter.wrap_code(&row, 16.0);
            assert!(lines.len() > 1, "{text}");
            for line in &lines {
                assert!(width(&line.text) <= 16.0, "{text}: {}", line.text);
            }
            let letters = |text: &str| text.replace([' ', '\t'], "");
            let shown_text: String = lines.iter().map(|line| letters(&line.text)).collect();
            assert_eq!(shown_text, letters(text));
        }
    }

    /// Участок цвета, разрезанный переносом, остаётся на своих буквах в обеих строках, а отступ
    /// продолжения не закрашен.
    #[test]
    fn colors_of_wrapped_code_stay_on_their_letters() {
        let mut measure = |_: Face, text: &str| width(text);
        let kind = crate::syntax::HighlightKind::Type;
        let row = InfoRow {
            text: "один(два, три, четыре)",
            colors: &[(0, 8, kind), (9, 37, kind)],
            code: true,
        };
        let lines = TextSetter(&mut measure).wrap_code(&row, 16.0);
        let colored_parts: Vec<Vec<&str>> = (lines.iter())
            .map(|line| {
                let colors = line.colors.iter();

                colors
                    .map(|&(start, end, _)| &line.text[start as usize..end as usize])
                    .collect()
            })
            .collect();
        assert_eq!(colored_parts, [vec!["один", "два, три,"], vec!["четыре"]]);
    }

    #[test]
    fn code_longer_than_the_card_is_not_wrapped_to_its_end() {
        let mut measure = |_: Face, text: &str| width(text);
        let row = InfoRow {
            text: &"слово ".repeat(1000),
            colors: &[],
            code: true,
        };
        let lines = TextSetter(&mut measure).wrap_code(&row, 30.0);
        assert_eq!(lines.len(), MAX_LINES);
    }

    fn width(text: &str) -> f32 {
        pepe_core::cells::advance(text, 0, TAB_WIDTH) as f32
    }

    #[test]
    fn continued_code_keeps_the_tabs_of_its_line() {
        let mut measure = |_: Face, text: &str| width(text);
        let row = InfoRow {
            text: "\t\tодин два три четыре пять шесть",
            colors: &[],
            code: true,
        };
        let lines = TextSetter(&mut measure).wrap_code(&row, 30.0);
        assert!(lines.len() > 1);
        assert!(
            lines[1].text.starts_with("\t\t    п"),
            "{:?}",
            lines[1].text
        );
    }

    #[test]
    fn long_word_is_not_cut_inside_a_sign() {
        let mut measure = |_: Face, text: &str| text.chars().count() as f32;
        let mut setter = TextSetter(&mut measure);
        let word = "e\u{301}".repeat(6);
        let pieces = setter.split_word(Face::Body, &word, 5.0);
        assert!(pieces.len() > 2);
        for piece in &pieces {
            assert!(
                piece.starts_with('e') && piece.ends_with('\u{301}'),
                "{piece:?}"
            );
        }
        let row = InfoRow {
            text: &word,
            colors: &[],
            code: true,
        };
        for line in setter.wrap_code(&row, 5.0) {
            assert!(line.text.ends_with('\u{301}'), "{:?}", line.text);
        }
    }

    #[test]
    fn numbered_item_keeps_its_indent_after_a_picture() {
        let mut measure = |_: Face, text: &str| width(text);
        let info_style = InfoStyle {
            bullet: 2.0,
            number: 7.0,
            ..CARD
        };
        let source = "1. до ![схема](a.png) после";
        let blocks = TextSetter(&mut measure).lay_blocks(source, 100.0, 1.0, info_style);
        let lefts: Vec<f32> = (blocks.iter())
            .filter(|(kind, _)| matches!(kind, BlockKind::Item(..)))
            .filter_map(|(_, lines)| Some(lines[0].iter().find(|run| run.text.len() > 2)?.x))
            .collect();
        assert_eq!(lefts, [7.0, 7.0]);
    }
}
