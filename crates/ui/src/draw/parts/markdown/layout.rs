//! Раскладка документа по строкам: перенос слов, таблицы, места картинок.

use std::sync::Arc;

use super::{BlockDecoration, Document, Line, TextRun, caption};
use crate::{
    draw::{
        Face, Size,
        parts::{
            Painter,
            markdown::{
                AFTER_HEADING, BEFORE_HEADING, CELL_PAD, CODE_PAD, GAP, ITEM, ITEM_GAP, MARK_GAP,
                PAD_BOTTOM, PAD_LEFT, PAD_RIGHT, PAD_TOP, PLACEHOLDER_GAP, PLACEHOLDER_PAD,
                PLACEHOLDER_SIZE, PRE_PAD, QUOTE, ROW, RULE,
            },
        },
    },
    markdown::{Block, BlockKind, CELL, Image, Run, Style},
};

/// Начертание куска вида `style` в блоке вида `kind`.
fn face_of(kind: &BlockKind, style: Style) -> Face {
    match kind {
        BlockKind::Heading(1) => Face::Heading1,
        BlockKind::Heading(2) => Face::Heading2,
        BlockKind::Heading(_) => Face::Dialog,
        BlockKind::Code => Face::Mono,
        _ if style.code => Face::ProseCode,
        BlockKind::Row(true) => Face::TableHead,
        BlockKind::Row(false) => Face::Body,
        _ if style.strong => Face::ProseStrong,
        _ => Face::Prose,
    }
}

impl Painter<'_> {
    /// Блоки `blocks`, разложенные по строкам документа шириной `width` пикселей.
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
            let quote = block.quoted as f32 * QUOTE * scale;
            let start = left + quote;
            if matches!(block.kind, BlockKind::Heading(_)) && index > 0 {
                top += BEFORE_HEADING * scale;
            }
            match &block.kind {
                BlockKind::Row(_) => {
                    let rows = blocks[index..]
                        .iter()
                        .take_while(|block| matches!(block.kind, BlockKind::Row(_)))
                        .count();
                    let rows = (&blocks[index..index + rows], index);
                    top = self.markdown_table(&mut document, rows, (start, right), top);
                    index += rows.0.len();
                    top += GAP * scale;
                    continue;
                }
                BlockKind::Code => {
                    let (above, side) = (PRE_PAD.0 * scale, PRE_PAD.1 * scale);
                    let line = self.line_of(Face::Mono);
                    let text: String = block.runs.iter().map(|run| run.text.as_str()).collect();
                    let first = top;
                    top += above;
                    for code in text.trim_end_matches('\n').split('\n') {
                        document.lines.push(Line {
                            pieces: vec![TextRun {
                                text: code.to_owned(),
                                face: Face::Mono,
                                style: Style::default(),
                                x: 0.0,
                                is_list_marker: false,
                                cell: false,
                                url: None,
                            }],
                            left: start + side,
                            top,
                            height: line,
                            quoted: block.quoted,
                            block: index,
                            start: 0,
                            separator: "\n",
                        });
                        top += line;
                    }
                    top += above;
                    let plate = (BlockDecoration::Pre, start, right, first, top - first);
                    document.plates.push(plate);
                }
                BlockKind::Image(image) => {
                    let place = (block, index, &**image);
                    top += self.add_picture(&mut document, place, (start, right), top);
                }
                BlockKind::Rule => {
                    let tall = RULE * scale;
                    document
                        .plates
                        .push((BlockDecoration::Rule, start, right, top, tall));
                    top += tall;
                }
                kind => {
                    let (indent, mark) = match kind {
                        BlockKind::Item(depth, mark) => {
                            ((*depth + 1) as f32 * ITEM * scale, Some(mark))
                        }
                        _ => (0.0, None),
                    };
                    let line_left = start + indent;
                    let room = (right - line_left).max(40.0 * scale);
                    let height = self.line_of(face_of(kind, Style::default()));
                    for (number, (mut pieces, joint)) in
                        self.wrap(block, room).into_iter().enumerate()
                    {
                        // Маркер пункта - перед первой строкой, в отступе пункта.
                        if let (0, Some(mark)) = (number, mark) {
                            let size = self.text_width(Face::Prose, mark);
                            pieces.insert(
                                0,
                                TextRun {
                                    text: mark.clone(),
                                    face: Face::Prose,
                                    style: Style::default(),
                                    x: -size - MARK_GAP * scale,
                                    is_list_marker: true,
                                    cell: false,
                                    url: None,
                                },
                            );
                        }
                        document.lines.push(Line {
                            pieces,
                            left: line_left,
                            top,
                            height,
                            quoted: block.quoted,
                            block: index,
                            start: 0,
                            separator: joint,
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
        join(&mut document.lines, blocks);

        document
    }

    /// Переносит куски блока по словам на строки не шире `room` пикселей; `\n` - жёсткий
    /// перенос. Код в строке не рвётся. У строки - что стоит перед ней в скопированном тексте.
    fn wrap(&self, block: &Block, room: f32) -> Vec<(Vec<TextRun>, &'static str)> {
        let pad = 2.0 * CODE_PAD * self.style.scale.ui;
        let mut lines: Vec<(Vec<TextRun>, &'static str)> = vec![(Vec::new(), "")];
        let mut x = 0.0;
        for run in &block.runs {
            let face = face_of(&block.kind, run.style);
            let code = face == Face::ProseCode;
            for (part, piece) in run.text.split('\n').enumerate() {
                if part > 0 {
                    lines.push((Vec::new(), "\n"));
                    x = 0.0;
                }
                let words: Vec<&str> = match code {
                    true => vec![piece],
                    false => piece.split_inclusive(' ').collect(),
                };
                for word in words.into_iter().filter(|word| !word.is_empty()) {
                    let extra = if code { pad } else { 0.0 };
                    let size = self.text_width(face, word) + extra;
                    if x + size > room && x > 0.0 {
                        lines.push((Vec::new(), ""));
                        x = 0.0;
                    }
                    let line = &mut lines.last_mut().expect("строк всегда хотя бы одна").0;
                    match line.last_mut() {
                        Some(last)
                            if last.face == face
                                && last.style == run.style
                                && last.url == run.url
                                && !code =>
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
                    x += size;
                }
            }
        }

        lines
    }

    /// Раскладывает строки таблицы `rows` (первая - блок `first`) между краями с верха `top`:
    /// колонки по самой широкой ячейке. Возвращает низ таблицы.
    fn markdown_table(
        &self,
        document: &mut Document,
        (rows, first): (&[Block], usize),
        (left, right): (f32, f32),
        mut top: f32,
    ) -> f32 {
        let scale = self.style.scale.ui;
        let pad = CELL_PAD * scale;
        let cells: Vec<Vec<Vec<(&str, &Run)>>> = rows
            .iter()
            .map(|row| {
                let mut cells = vec![Vec::new()];
                for run in &row.runs {
                    for (part, text) in run.text.split(CELL).enumerate() {
                        if part > 0 {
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
        let mut widths: Vec<f32> = Vec::new();
        for (row, block) in cells.iter().zip(rows) {
            for (column, cell) in row.iter().enumerate() {
                let size: f32 = cell
                    .iter()
                    .map(|(text, run)| self.text_width(face_of(&block.kind, run.style), text))
                    .sum();
                if widths.len() <= column {
                    widths.push(0.0);
                }
                widths[column] = widths[column].max(size + 2.0 * pad);
            }
        }
        let width = (widths.iter().sum::<f32>()).min(right - left);
        let height = ROW * scale;
        for (number, (row, block)) in cells.iter().zip(rows).enumerate() {
            let mut pieces = Vec::new();
            let mut x = pad;
            for (column, cell) in row.iter().enumerate() {
                let mut at = x;
                for (part, (text, run)) in cell.iter().enumerate() {
                    let face = face_of(&block.kind, run.style);
                    pieces.push(TextRun {
                        text: (*text).to_owned(),
                        face,
                        style: run.style,
                        x: at,
                        is_list_marker: false,
                        cell: column > 0 && part == 0,
                        url: run.url.clone(),
                    });
                    at += self.text_width(face, text);
                }
                x += widths.get(column).copied().unwrap_or_default();
            }
            let head = block.kind == BlockKind::Row(true);
            let plate = (
                BlockDecoration::Row { head },
                left,
                left + width,
                top,
                height,
            );
            document.plates.push(plate);
            document.lines.push(Line {
                pieces,
                left,
                top,
                height,
                quoted: block.quoted,
                block: first + number,
                start: 0,
                separator: "\n",
            });
            top += height;
        }

        top
    }

    /// Кладёт место картинки блока номер `index` между краями с верхом `top`; отдаёт его высоту.
    fn add_picture(
        &self,
        document: &mut Document,
        (block, index, image): (&Block, usize, &Image),
        (left, right): (f32, f32),
        top: f32,
    ) -> f32 {
        let scale = self.style.scale.ui;
        let room = (right - left).max(1.0);
        let (plate, width, tall) = match &image.raster {
            Some(shown) => {
                let natural = (
                    shown.natural.0 as f32 * scale,
                    shown.natural.1 as f32 * scale,
                );
                let width = natural.0.min(room).round().max(1.0);
                let tall = (natural.1 * width / natural.0.max(1.0)).round().max(1.0);
                (BlockDecoration::Picture(index), width, tall)
            }
            None => {
                let text = self.text_width(Face::Prose, &caption(block, image));
                let inner =
                    Size::S16.width(scale) + (2.0 * PLACEHOLDER_PAD + PLACEHOLDER_GAP) * scale;
                (
                    BlockDecoration::ImagePlaceholder(index),
                    (inner + text).min(room),
                    PLACEHOLDER_SIZE * scale,
                )
            }
        };
        document.plates.push((plate, left, left + width, top, tall));

        tall
    }
}

/// Начало строк в тексте их блока и что стоит перед первой строкой блока в скопированном
/// тексте: следующий пункт и строка таблицы - с новой строки, прочие блоки - через пустую.
fn join(lines: &mut [Line], blocks: &[Block]) {
    let mut chars = 0;
    for index in 0..lines.len() {
        let block = lines[index].block;
        if index == 0 || lines[index - 1].block != block {
            chars = 0;
            let tight = (block.checked_sub(1).and_then(|before| blocks.get(before)))
                .zip(blocks.get(block))
                .is_some_and(|(before, now)| {
                    matches!(
                        (&before.kind, &now.kind),
                        (BlockKind::Item(..), BlockKind::Item(..))
                            | (BlockKind::Row(_), BlockKind::Row(_))
                    )
                });
            lines[index].separator = if tight { "\n" } else { "\n\n" };
        }
        lines[index].start = chars;
        chars += lines[index].chars();
    }
}
