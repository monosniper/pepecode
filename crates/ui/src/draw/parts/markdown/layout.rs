//! Раскладывает документ Markdown по строкам: переносит слова, ставит таблицы и отводит места
//! картинкам.

use std::sync::Arc;

use pepe_core::TAB_WIDTH;

use super::{BlockDecoration, Document, Line, TextRun, WideBlock, caption};
use crate::{
    draw::{
        Face, Size,
        parts::{
            Painter,
            markdown::{
                AFTER_HEADING, BEFORE_HEADING, CELL_PAD, CODE_PAD, GAP, ITEM, ITEM_GAP, MARK_GAP,
                PAD_BOTTOM, PAD_LEFT, PAD_RIGHT, PAD_TOP, PLACEHOLDER_GAP, PLACEHOLDER_PAD,
                PLACEHOLDER_SIZE, PRE_PAD, PRE_RADIUS, QUOTE, ROW, RULE,
            },
        },
        scrollbar::bar_width,
    },
    markdown::{Block, BlockKind, CELL, Image, Run, Style, table_len},
};

/// Начертание куска стиля `style` в блоке вида `kind`.
fn face_of(kind: &BlockKind, style: Style) -> Face {
    match kind {
        BlockKind::Heading(1) => Face::Heading1,
        BlockKind::Heading(2) => Face::Heading2,
        BlockKind::Heading(_) => Face::Dialog,
        BlockKind::Code => Face::Mono,
        _ if style.code => Face::ProseCode,
        BlockKind::Row(true) => Face::TableHead,
        BlockKind::Row(false) if style.strong => Face::Strong,
        BlockKind::Row(false) => Face::Body,
        _ if style.strong => Face::ProseStrong,
        _ => Face::Prose,
    }
}

impl Painter<'_> {
    /// Раскладывает блоки `blocks` по строкам документа шириной `width` пикселей.
    pub fn markdown_layout(&self, blocks: &Arc<Vec<Block>>, width: usize) -> Document {
        let scale = self.style.scale.ui;
        let width = width as f32;
        let mut document = Document {
            blocks: Arc::clone(blocks),
            ..Document::default()
        };
        let (left, right) = (PAD_LEFT * scale, width - PAD_RIGHT * scale);
        let mut top = PAD_TOP * scale;
        let mut index = 0;
        while index < blocks.len() {
            let block = &blocks[index];
            let quote_indent = block.quoted as f32 * QUOTE * scale;
            let block_left = left + quote_indent;
            if matches!(block.kind, BlockKind::Heading(_)) && index > 0 {
                top += BEFORE_HEADING * scale;
            }
            match &block.kind {
                BlockKind::Row(_) => {
                    let rows = (&blocks[index..index + table_len(&blocks[index..])], index);
                    top = self.markdown_table(&mut document, rows, (block_left, right), top);
                    index += rows.0.len();
                    top += GAP * scale;
                    continue;
                }
                BlockKind::Code => {
                    let (padding_y, padding_x) = (PRE_PAD.0 * scale, PRE_PAD.1 * scale);
                    let line_height = self.line_of(Face::Mono);
                    let text: String = block.runs.iter().map(|run| run.text.as_str()).collect();
                    let block_top = top;
                    top += padding_y;
                    let code = text.trim_end_matches('\n');
                    for code_line in code.split('\n') {
                        document.lines.push(Line {
                            runs: vec![TextRun {
                                text: code_line.to_owned(),
                                face: Face::Mono,
                                style: Style::default(),
                                x: 0.0,
                                is_list_marker: false,
                                cell: false,
                                url: None,
                            }],
                            left: block_left + padding_x,
                            top,
                            height: line_height,
                            quoted: block.quoted,
                            block: index,
                            start: 0,
                            separator: "\n",
                        });
                        top += line_height;
                    }
                    top += padding_y;
                    let decoration = (
                        BlockDecoration::Pre,
                        block_left,
                        right,
                        block_top,
                        top - block_top,
                    );
                    document.decorations.push(decoration);
                    let border = scale.max(1.0);
                    let visible_width = right - block_left - 2.0 * padding_x;
                    let overflow = self.code_width(code, visible_width) - visible_width;
                    document.wide_blocks.extend(WideBlock::new(
                        index..index + 1,
                        (block_left + border, right - border),
                        (block_top, top - block_top),
                        overflow,
                        // Полоса лежит в нижнем поле блока между его скруглёнными углами.
                        (
                            (block_left + PRE_RADIUS * scale, right - PRE_RADIUS * scale),
                            top - border - bar_width(scale) as f32,
                        ),
                        scale,
                    ));
                }
                BlockKind::Image(image) => {
                    let block_with_index = (block, index, &**image);
                    top +=
                        self.add_picture(&mut document, block_with_index, (block_left, right), top);
                }
                BlockKind::Rule => {
                    let rule_height = RULE * scale;
                    document.decorations.push((
                        BlockDecoration::Rule,
                        block_left,
                        right,
                        top,
                        rule_height,
                    ));
                    top += rule_height;
                }
                kind => {
                    let (item_indent, marker) = match kind {
                        BlockKind::Item(depth, marker) => {
                            ((*depth + 1) as f32 * ITEM * scale, Some(marker))
                        }
                        _ => (0.0, None),
                    };
                    let line_left = block_left + item_indent;
                    let max_width = (right - line_left).max(40.0 * scale);
                    let height = self.line_of(face_of(kind, Style::default()));
                    for (line_number, (mut runs, separator)) in
                        self.wrap(block, max_width).into_iter().enumerate()
                    {
                        // Маркер пункта ставится перед первой строкой, в отступе пункта.
                        if let (0, Some(marker)) = (line_number, marker)
                            && !marker.is_empty()
                        {
                            let marker_width = self.text_width(Face::Prose, marker);
                            runs.insert(
                                0,
                                TextRun {
                                    text: marker.clone(),
                                    face: Face::Prose,
                                    style: Style::default(),
                                    x: -marker_width - MARK_GAP * scale,
                                    is_list_marker: true,
                                    cell: false,
                                    url: None,
                                },
                            );
                        }
                        document.lines.push(Line {
                            runs,
                            left: line_left,
                            top,
                            height,
                            quoted: block.quoted,
                            block: index,
                            start: 0,
                            separator,
                        });
                        top += height;
                    }
                }
            }
            top += match &block.kind {
                BlockKind::Heading(1) => GAP,
                BlockKind::Heading(_) => AFTER_HEADING,
                BlockKind::Item(..)
                    if matches!(
                        blocks.get(index + 1).map(|next| &next.kind),
                        Some(BlockKind::Item(..))
                    ) =>
                {
                    ITEM_GAP
                }
                _ => GAP,
            } * scale;
            index += 1;
        }
        document.height = top - GAP * scale + PAD_BOTTOM * scale;
        set_separators(&mut document.lines, blocks);

        document
    }

    /// Ширина самой длинной строки кода `code`, но не меньше `min_width`. Строки, которые заведомо
    /// короче, не раскладываются: символ занимает ячеек не больше, чем в нём байтов.
    fn code_width(&self, code: &str, min_width: f32) -> f32 {
        let cell = self.text_width(Face::Mono, " ");

        code.split('\n').fold(min_width, |widest, line| {
            let tab_count = line.bytes().filter(|&byte| byte == b'\t').count();
            let max_cells = line.len() + tab_count * TAB_WIDTH;
            match max_cells as f32 * cell <= widest {
                true => widest,
                false => widest.max(self.text_width(Face::Mono, line)),
            }
        })
    }

    /// Переносит куски блока по словам на строки не шире `max_width` пикселей. `\n` начинает новую
    /// строку всегда, а код в строке не рвётся. Вместе со строкой возвращается то, что ставится
    /// перед ней при копировании.
    fn wrap(&self, block: &Block, max_width: f32) -> Vec<(Vec<TextRun>, &'static str)> {
        let code_padding = 2.0 * CODE_PAD * self.style.scale.ui;
        let mut lines: Vec<(Vec<TextRun>, &'static str)> = vec![(Vec::new(), "")];
        let mut x = 0.0;
        for run in &block.runs {
            let face = face_of(&block.kind, run.style);
            let is_code = face == Face::ProseCode;
            for (line_index, line_text) in run.text.split('\n').enumerate() {
                if line_index > 0 {
                    lines.push((Vec::new(), "\n"));
                    x = 0.0;
                }
                let words: Vec<&str> = match is_code {
                    true => vec![line_text],
                    false => line_text.split_inclusive(' ').collect(),
                };
                for word in words.into_iter().filter(|word| !word.is_empty()) {
                    let word_padding = if is_code { code_padding } else { 0.0 };
                    let word_width = self.text_width(face, word) + word_padding;
                    if x + word_width > max_width && x > 0.0 {
                        lines.push((Vec::new(), ""));
                        x = 0.0;
                    }
                    let line = &mut lines.last_mut().expect("строк всегда хотя бы одна").0;
                    match line.last_mut() {
                        Some(last)
                            if last.face == face
                                && last.style == run.style
                                && last.url == run.url
                                && !is_code =>
                        {
                            last.text.push_str(word);
                        }
                        _ => line.push(TextRun {
                            text: word.to_owned(),
                            face,
                            style: run.style,
                            x,
                            is_list_marker: false,
                            cell: false,
                            url: run.url.clone(),
                        }),
                    }
                    x += word_width;
                }
            }
        }

        lines
    }

    /// Раскладывает строки таблицы `rows` между краями `left` и `right`, начиная с верха `top`.
    /// Ширина колонки - по самой широкой ячейке. `first_block` - номер блока первой строки.
    /// Возвращает низ таблицы.
    fn markdown_table(
        &self,
        document: &mut Document,
        (rows, first_block): (&[Block], usize),
        (left, right): (f32, f32),
        table_top: f32,
    ) -> f32 {
        let mut top = table_top;
        let scale = self.style.scale.ui;
        let padding = CELL_PAD * scale;
        let cells: Vec<Vec<Vec<(&str, &Run)>>> = rows
            .iter()
            .map(|row| {
                let mut cells = vec![Vec::new()];
                for run in &row.runs {
                    for (part_index, text) in run.text.split(CELL).enumerate() {
                        if part_index > 0 {
                            cells.push(Vec::new());
                        }
                        if !text.is_empty() {
                            cells.last_mut().expect("ячейка есть").push((text, run));
                        }
                    }
                }
                cells
            })
            .collect();
        let mut column_widths: Vec<f32> = Vec::new();
        for (row, block) in cells.iter().zip(rows) {
            for (column, cell) in row.iter().enumerate() {
                let cell_width: f32 = cell
                    .iter()
                    .map(|(text, run)| self.text_width(face_of(&block.kind, run.style), text))
                    .sum();
                if column_widths.len() <= column {
                    column_widths.push(0.0);
                }
                column_widths[column] = column_widths[column].max(cell_width + 2.0 * padding);
            }
        }
        let full_width = column_widths.iter().sum::<f32>();
        let width = full_width.min(right - left);
        let height = ROW * scale;
        for (row_index, (row, block)) in cells.iter().zip(rows).enumerate() {
            let mut runs = Vec::new();
            let mut column_left = padding;
            for (column, cell) in row.iter().enumerate() {
                let mut run_left = column_left;
                for (part_index, (text, run)) in cell.iter().enumerate() {
                    let face = face_of(&block.kind, run.style);
                    runs.push(TextRun {
                        text: (*text).to_owned(),
                        face,
                        style: run.style,
                        x: run_left,
                        is_list_marker: false,
                        cell: column > 0 && part_index == 0,
                        url: run.url.clone(),
                    });
                    run_left += self.text_width(face, text);
                }
                column_left += column_widths.get(column).copied().unwrap_or_default();
            }
            let is_header = block.kind == BlockKind::Row(true);
            let decoration = (
                BlockDecoration::Row { head: is_header },
                left,
                left + width,
                top,
                height,
            );
            document.decorations.push(decoration);
            document.lines.push(Line {
                runs,
                left,
                top,
                height,
                quoted: block.quoted,
                block: first_block + row_index,
                start: 0,
                separator: "\n",
            });
            top += height;
        }
        // Полоса лежит под таблицей, в промежутке перед следующим блоком: последнюю строку она не
        // закрывает.
        document.wide_blocks.extend(WideBlock::new(
            first_block..first_block + rows.len(),
            (left, right),
            (table_top, top - table_top),
            full_width - width,
            ((left, right), top),
            scale,
        ));

        top
    }

    /// Отводит место картинке блока номер `index` между краями, начиная с верха `top`. Возвращает
    /// высоту этого места.
    fn add_picture(
        &self,
        document: &mut Document,
        (block, index, image): (&Block, usize, &Image),
        (left, right): (f32, f32),
        top: f32,
    ) -> f32 {
        let scale = self.style.scale.ui;
        let max_width = (right - left).max(1.0);
        let (decoration, width, height) = match &image.raster {
            Some(raster) => {
                let natural_size = (
                    raster.natural.0 as f32 * scale,
                    raster.natural.1 as f32 * scale,
                );
                let width = natural_size.0.min(max_width).round().max(1.0);
                let height = (natural_size.1 * width / natural_size.0.max(1.0))
                    .round()
                    .max(1.0);
                (BlockDecoration::Picture(index), width, height)
            }
            None => {
                let text_width = self.text_width(Face::Prose, &caption(block, image));
                let fixed_width =
                    Size::S16.width(scale) + (2.0 * PLACEHOLDER_PAD + PLACEHOLDER_GAP) * scale;
                (
                    BlockDecoration::ImagePlaceholder(index),
                    (fixed_width + text_width).min(max_width),
                    PLACEHOLDER_SIZE * scale,
                )
            }
        };
        document
            .decorations
            .push((decoration, left, left + width, top, height));

        height
    }
}

/// Записывает у каждой строки, с какого символа блока она начинается, а у первой строки блока - ещё
/// и то, что ставится перед ней при копировании. Следующий пункт списка и строка той же таблицы
/// начинаются с новой строки, остальные блоки отделяются пустой.
fn set_separators(lines: &mut [Line], blocks: &[Block]) {
    let mut char_count = 0;
    for index in 0..lines.len() {
        let block = lines[index].block;
        if index == 0 || lines[index - 1].block != block {
            char_count = 0;
            let is_tight = (block
                .checked_sub(1)
                .and_then(|previous| blocks.get(previous)))
            .zip(blocks.get(block))
            .is_some_and(|(previous, current)| {
                matches!(
                    (&previous.kind, &current.kind),
                    (BlockKind::Item(..), BlockKind::Item(..))
                        | (BlockKind::Row(_), BlockKind::Row(false))
                )
            });
            lines[index].separator = if is_tight { "\n" } else { "\n\n" };
        }
        lines[index].start = char_count;
        char_count += lines[index].char_count();
    }
}
