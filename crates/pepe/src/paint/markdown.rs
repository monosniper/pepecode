//! Предпросмотр Markdown справа от редактора: документ, отрисованный по мере набора.

use std::sync::Arc;

use pepe_core::Editor;

use super::{Area, Canvas, Painter, draw, line_height, shape};
use crate::{
    markdown::{Block, Kind, Style},
    syntax::Class,
};

/// Поля предпросмотра в ячейках и промежуток между блоками в долях строки.
const MARGIN: f32 = 2.0;
const GAP: f32 = 0.5;

/// Строка предпросмотра, готовая к отрисовке: куски текста с видом, отступ, во сколько раз
/// крупнее обычной, вид её блока и глубина цитаты.
struct Line {
    runs: Vec<(String, Style)>,
    indent: f32,
    size: f32,
    kind: Kind,
    quoted: usize,
    /// Верх строки от начала документа, в пикселях.
    top: f32,
}

/// Разложенный документ.
#[derive(Default)]
pub struct Document {
    /// Блоки, ширина и масштаб, по которым разложен документ: блоки держатся, чтобы их адрес
    /// не занял новый разбор.
    key: Option<(Arc<Vec<Block>>, usize, u32)>,
    lines: Vec<Line>,
    /// Куски строк, разложенные шейпером, когда строка впервые попала в окно.
    shaped: Vec<Option<Vec<super::Laid>>>,
    height: f32,
}

impl Painter {
    /// Рисует предпросмотр Markdown файла `editor` по его блокам `found`, разобранным в фоне,
    /// в области `canvas`: прокручен вместе с текстом - доля прокрутки документа та же, что
    /// у редактора. Раскладка блоков по ширине повторяется, только когда сменились блоки,
    /// ширина или масштаб; шейпер раскладывает только строки, попавшие в окно.
    pub fn markdown(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        editor: &Editor,
        found: &Arc<Vec<Block>>,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        // Черта между текстом и предпросмотром.
        canvas.fill(0.0, scale.max(1.0), 0, height, theme.shown);
        let (cell, line) = (self.cell_width(scale), line_height(scale) as f32);
        let same = (self.document.key.as_ref()).is_some_and(|(blocks, known, size)| {
            Arc::ptr_eq(blocks, found) && *known == width && *size == scale.to_bits()
        });
        if !same {
            let key = (Arc::clone(found), width, scale.to_bits());
            let columns = ((width as f32 - 2.0 * MARGIN * cell) / cell).max(10.0);
            let (lines, height) = lay(found, columns, line);
            self.document = Document {
                key: Some(key),
                shaped: (0..lines.len()).map(|_| None).collect(),
                lines,
                height,
            };
        }
        let Self {
            document,
            fonts,
            glyphs,
            ..
        } = self;
        let view = (height as f32 - line).max(1.0);
        let rows = (editor.rows().saturating_sub(1)).max(1) as f32;
        let share = (editor.top() as f32 / rows).clamp(0.0, 1.0);
        let shift = share * (document.height - view).max(0.0);
        let left = MARGIN * cell;
        let color = |class: Class| theme.syntax[class.index()];
        let top_of = |laid: &Line| (laid.top - shift + line / 2.0) as i32;
        let above = |laid: &Line| top_of(laid) + (line * laid.size) as usize as i32 <= 0;
        let start = document.lines.partition_point(above);
        for (laid, shaped) in document.lines[start..]
            .iter()
            .zip(&mut document.shaped[start..])
        {
            let top = top_of(laid);
            let tall = (line * laid.size) as usize;
            if top >= height as i32 {
                break;
            }
            let x = left + laid.indent * cell;
            let fill = match laid.kind {
                Kind::Code => Some(theme.chrome),
                Kind::Row(true) => Some(theme.shown),
                _ => None,
            };
            if let Some(fill) = fill {
                canvas.fill(x - cell / 2.0, width as f32 - left, top, tall, fill);
            }
            for depth in 0..laid.quoted {
                let bar = left + depth as f32 * 2.0 * cell;
                canvas.fill(bar, bar + 2.0 * scale.max(1.0), top, tall, theme.dim);
            }
            if laid.kind == Kind::Rule {
                let middle = top + tall as i32 / 2;
                canvas.fill(
                    left,
                    width as f32 - left,
                    middle,
                    scale.max(1.0) as usize,
                    theme.dim,
                );
                continue;
            }
            let shaped = shaped.get_or_insert_with(|| {
                (laid.runs.iter())
                    .map(|(text, _)| shape(fonts, text, scale * laid.size))
                    .collect()
            });
            let mut at = x;
            let heading = matches!(laid.kind, Kind::Heading(_));
            let header = laid.kind == Kind::Row(true);
            for ((_, style), laid_run) in laid.runs.iter().zip(shaped) {
                let paint = match () {
                    _ if heading => color(Class::Function),
                    _ if style.code => color(Class::String),
                    _ if style.link => color(Class::Property),
                    _ if style.strong || header => color(Class::Keyword),
                    _ if style.emphasis => color(Class::Type),
                    _ if style.strike => theme.dim,
                    _ => theme.text,
                };
                let span = laid_run.width;
                if style.code {
                    canvas.fill(at, at + span, top, tall, theme.shown);
                }
                draw(canvas, fonts, glyphs, laid_run, at, top, paint);
                if style.link || style.strike {
                    let y = if style.link {
                        top + tall as i32 - 2
                    } else {
                        top + tall as i32 / 2
                    };
                    canvas.fill(at, at + span, y, scale.max(1.0) as usize, paint);
                }
                at += span;
            }
        }
    }
}

/// Раскладывает блоки по строкам шириной `columns` обычных символов; возвращает строки и высоту
/// документа в пикселях при высоте строки `line`.
fn lay(blocks: &[Block], columns: f32, line: f32) -> (Vec<Line>, f32) {
    let mut lines = Vec::new();
    let mut top = 0.0;
    for block in blocks {
        let quote = block.quoted as f32 * 2.0;
        let (size, indent, mark) = match &block.kind {
            Kind::Heading(1) => (1.6, 0.0, None),
            Kind::Heading(2) => (1.35, 0.0, None),
            Kind::Heading(3) => (1.15, 0.0, None),
            Kind::Item(depth, mark) => (1.0, *depth as f32 * 2.0 + 2.0, Some(mark.clone())),
            _ => (1.0, 0.0, None),
        };
        let indent = indent + quote;
        let room = ((columns - indent) / size).max(4.0) as usize;
        let code = block.kind == Kind::Code;
        let wrapped = match code {
            true => code_lines(&block.runs),
            false => wrap(&block.runs, room),
        };
        for (number, runs) in wrapped.into_iter().enumerate() {
            let mut runs = runs;
            // Знак пункта - перед первой строкой, в отступе пункта.
            let mut shift = 0.0;
            if let (0, Some(mark)) = (number, &mark) {
                runs.insert(0, (format!("{mark} "), Style::default()));
                shift = mark.chars().count() as f32 + 1.0;
            }
            lines.push(Line {
                runs,
                indent: indent - shift.min(indent),
                size,
                kind: block.kind.clone(),
                quoted: block.quoted,
                top,
            });
            top += line * size;
        }
        // Строки таблицы идут подряд, между остальными блоками - промежуток.
        if !matches!(block.kind, Kind::Row(_)) {
            top += line * GAP;
        }
    }

    (lines, top)
}

/// Строки блока кода: как в тексте, без переноса.
fn code_lines(runs: &[crate::markdown::Run]) -> Vec<Vec<(String, Style)>> {
    let text: String = runs.iter().map(|run| run.text.as_str()).collect();
    let style = Style::default();

    text.trim_end_matches('\n')
        .split('\n')
        .map(|line| vec![(line.to_owned(), style)])
        .collect()
}

/// Переносит куски текста по словам на строки не длиннее `room` символов; `\n` в тексте -
/// жёсткий перенос.
fn wrap(runs: &[crate::markdown::Run], room: usize) -> Vec<Vec<(String, Style)>> {
    let mut lines: Vec<Vec<(String, Style)>> = vec![Vec::new()];
    let mut length = 0;
    for run in runs {
        for (part, piece) in run.text.split('\n').enumerate() {
            if part > 0 {
                lines.push(Vec::new());
                length = 0;
            }
            for word in piece.split_inclusive(' ') {
                let size = word.chars().count();
                if length + size.min(room) > room && length > 0 {
                    lines.push(Vec::new());
                    length = 0;
                }
                let line = lines.last_mut().expect("строк всегда хотя бы одна");
                match line.last_mut() {
                    Some((text, style)) if *style == run.style => text.push_str(word),
                    _ => line.push((word.to_owned(), run.style)),
                }
                length += size;
            }
        }
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::Run;

    #[test]
    fn every_kind_of_block_is_drawn() {
        let text = "# Заголовок\n\n## Второй\n\nАбзац с **жирным**, *курсивом* и `кодом`.\n\n\
                    - пункт\n  - вложенный\n1. первый\n2. второй\n\n- [x] сделано\n- [ ] нет\n\n\
                    ```rust\nfn main() {}\n```\n\n> цитата\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n\
                    ---\n\nконец\n";
        let editor = crate::paint::tests::editor("preview.md", text);
        let mut painter = Painter::new();
        let mut pixels = vec![0; 600 * 400];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 600);
        let found = Arc::new(crate::markdown::blocks(text));
        painter.markdown(&mut canvas, 1.0, &editor, &found);
        // Та же ширина и те же блоки - без новой раскладки; новые блоки - новая.
        let laid = painter.document.shaped.as_ptr();
        painter.markdown(&mut canvas, 1.0, &editor, &found);
        assert_eq!(painter.document.shaped.as_ptr(), laid);
        let again = Arc::new(crate::markdown::blocks(text));
        painter.markdown(&mut canvas, 1.0, &editor, &again);
        let key = painter
            .document
            .key
            .as_ref()
            .map(|(blocks, ..)| Arc::clone(blocks));
        assert!(key.is_some_and(|blocks| Arc::ptr_eq(&blocks, &again)));
        // Каждый блок занимает хотя бы строку.
        assert!(again.len() >= 12);
        let line = crate::paint::line_height(1.0) as f32;
        assert!(painter.document.height >= again.len() as f32 * line);
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
    }

    #[test]
    fn words_wrap_and_keep_their_style() {
        let runs = [
            Run {
                text: "раз два ".into(),
                style: Style::default(),
            },
            Run {
                text: "три".into(),
                style: Style {
                    strong: true,
                    ..Style::default()
                },
            },
        ];
        let lines = wrap(&runs, 8);
        let texts: Vec<Vec<&str>> = lines
            .iter()
            .map(|line| line.iter().map(|(text, _)| text.as_str()).collect())
            .collect();
        assert_eq!(texts, [vec!["раз два "], vec!["три"]]);
        assert!(lines[1][0].1.strong);
    }
}
