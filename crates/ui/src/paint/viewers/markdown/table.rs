//! Таблица в предпросмотре Markdown: колонки по самой широкой ячейке, строка на строку таблицы.

use super::{BlockBackground, CELL_PAD, Document, Line, ROW, TextRun, type_of};
use crate::markdown::{Block, CELL, Kind, Run};

/// Раскладывает строки таблицы `rows` (первая - блок `first`) между краями `edges` с верха `top`: колонки по самой
/// широкой ячейке, строка 30, ячейка с полями 12. Возвращает низ таблицы.
pub(super) fn table(
    document: &mut Document,
    fonts: &mut cosmic_text::FontSystem,
    (rows, first): (&[Block], usize),
    (left, right): (f32, f32),
    mut top: f32,
    scale: f32,
) -> f32 {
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
                .map(|(text, run)| {
                    document.width(fonts, type_of(&block.kind, run.style), text, scale)
                })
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
                let kind = type_of(&block.kind, run.style);
                pieces.push(TextRun {
                    text: (*text).to_owned(),
                    kind,
                    style: run.style,
                    x: at,
                    mark: false,
                    cell: column > 0 && part == 0,
                    url: run.url.clone(),
                });
                at += document.width(fonts, kind, text, scale);
            }
            x += widths.get(column).copied().unwrap_or_default();
        }
        let head = block.kind == Kind::Row(true);
        document.backgrounds.push((
            BlockBackground::Row { head },
            left,
            left + width,
            top,
            height,
        ));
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
