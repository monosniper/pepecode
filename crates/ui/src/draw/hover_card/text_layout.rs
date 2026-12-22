//! Раскладка подсказки: перенос прозы по словам с кусками разных начертаний, код по строкам,
//! блоки описания и таблицы.

use crate::{
    draw::{
        Face,
        hover_card::{CARD, CONTINUATION_INDENT, InfoRow, InfoStyle, RunStyle},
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

/// Кусок строки описания: текст, вид, начертание и левый край от начала строки.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextRun {
    pub(crate) text: String,
    pub(crate) style: RunStyle,
    pub(crate) face: Face,
    pub(crate) x: f32,
}

/// Строки блока описания, набираемые по словам: левый край и правая граница набора.
struct LineWrapper {
    lines: Vec<Vec<TextRun>>,
    line: Vec<TextRun>,
    x: f32,
    left: f32,
    room: f32,
}

impl LineWrapper {
    fn new(left: f32, room: f32) -> Self {
        Self {
            lines: Vec::new(),
            line: Vec::new(),
            x: left,
            left,
            room,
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

/// Ширина текста начертанием при масштабе.
type Width<'a> = &'a mut dyn FnMut(Face, &str, f32) -> f32;

/// Набор описаний по измеренному тексту.
pub(crate) struct TextSetter<'a>(pub(crate) Width<'a>);

impl TextSetter<'_> {
    fn measure(&mut self, face: Face, text: &str, scale: f32) -> f32 {
        (self.0)(face, text, scale)
    }

    /// Переносит `text` начертанием `face` по словам на строки не шире `room`: ширины слов
    /// измерены; слово шире строки переносится по символам.
    pub(crate) fn wrap_measured(
        &mut self,
        face: Face,
        text: &str,
        room: f32,
        scale: f32,
    ) -> Vec<String> {
        let space = self.measure(face, " ", scale);
        let (mut lines, mut line, mut width) = (Vec::new(), String::new(), 0.0);
        for word in text.split_whitespace() {
            let size = self.measure(face, word, scale);
            if !line.is_empty() && width + space + size > room {
                lines.push(std::mem::take(&mut line));
                width = 0.0;
            }
            if !line.is_empty() {
                line.push(' ');
                width += space;
            }
            if size > room {
                for piece in self.split_word(face, word, room - width, room, scale) {
                    if !line.is_empty() && piece.1 {
                        lines.push(std::mem::take(&mut line));
                        width = 0.0;
                    }
                    width += self.measure(face, &piece.0, scale);
                    line.push_str(&piece.0);
                }
                continue;
            }
            line.push_str(word);
            width += size;
        }
        if !line.is_empty() {
            lines.push(line);
        }

        lines
    }

    /// Режет слово `word` на куски по символам: первый не шире `first`, остальные не шире
    /// `room`; `true` у куска - он начинает новую строку.
    fn split_word(
        &mut self,
        face: Face,
        word: &str,
        first: f32,
        room: f32,
        scale: f32,
    ) -> Vec<(String, bool)> {
        let (mut pieces, mut piece, mut fresh) = (Vec::new(), String::new(), false);
        let mut limit = first;
        for sign in word.chars() {
            piece.push(sign);
            if self.measure(face, &piece, scale) > limit && piece.chars().count() > 1 {
                piece.pop();
                pieces.push((std::mem::take(&mut piece), fresh));
                (fresh, limit) = (true, room);
                piece.push(sign);
            }
        }
        if !piece.is_empty() {
            pieces.push((piece, fresh));
        }
        // Первый кусок не поместился даже одним символом - он тоже с новой строки.
        if let Some(first) = pieces.first_mut()
            && first.0.is_empty()
        {
            pieces.remove(0);
        }

        pieces
    }

    /// Строка кода `row`, перенесённая по пробелам и запятым на строки не шире `room`; у
    /// продолжения отступ `CONTINUATION_INDENT` пробелов сверх отступа строки. Цвета идут за кусками.
    pub(crate) fn wrap_code(&mut self, row: &InfoRow, room: f32, scale: f32) -> Vec<CodeLine> {
        let text = row.text;
        let cell = self.measure(Face::Mono, "x", scale).max(1.0);
        let columns = ((room / cell).floor() as usize).max(CONTINUATION_INDENT + 8);
        let indent = text.len() - text.trim_start().len();
        let hang = " ".repeat(indent + CONTINUATION_INDENT);
        let mut lines = Vec::new();
        let mut start = 0;
        let mut prefix = String::new();
        while start < text.len() {
            let rest = &text[start..];
            let fits = columns.saturating_sub(prefix.chars().count()).max(8);
            let end = match rest.chars().count() <= fits {
                true => rest.len(),
                false => {
                    let limit = rest
                        .char_indices()
                        .nth(fits)
                        .map_or(rest.len(), |(at, _)| at);
                    // Последний пробел или запятая в пределах строки; без них - по символам.
                    rest[..limit]
                        .char_indices()
                        .filter(|&(_, sign)| sign == ' ' || sign == ',')
                        .map(|(at, sign)| at + sign.len_utf8())
                        .rfind(|&at| at > 0 && !rest[..at].trim().is_empty())
                        .unwrap_or(limit)
                }
            };
            let piece = &rest[..end];
            let shown = match prefix.is_empty() {
                true => piece.trim_end().to_owned(),
                false => format!("{prefix}{}", piece.trim()),
            };
            let skipped = match prefix.is_empty() {
                true => 0,
                false => piece.len() - piece.trim_start().len(),
            };
            let from = (start + skipped) as i64 - prefix.len() as i64;
            let to = start + end;
            let colors = (row.colors.iter())
                .filter(|&&(begin, finish, _)| (finish as usize) > start && (begin as usize) < to)
                .map(|&(begin, finish, class)| {
                    let begin = (begin as i64 - from).max(prefix.len() as i64) as u32;
                    let finish = ((finish as usize).min(to) as i64 - from) as u32;
                    (begin, finish, class)
                })
                .collect();
            lines.push(CodeLine {
                text: shown,
                colors,
            });
            start += end;
            prefix.clone_from(&hang);
        }
        if lines.is_empty() {
            lines.push(CodeLine {
                text: String::new(),
                colors: Vec::new(),
            });
        }

        lines
    }

    /// Набирает куски `runs` в `flow` по измеренной ширине слов; слово шире строки - по
    /// символам, `\n` в куске начинает новую строку.
    fn flow(
        &mut self,
        flow: &mut LineWrapper,
        runs: &[(String, RunStyle)],
        prose: InfoStyle,
        scale: f32,
    ) {
        for (text, style) in runs {
            let face = prose.face(style);
            let pad = match style {
                RunStyle::Code => 2.0 * prose.pad * scale,
                _ => 0.0,
            };
            for word in text.split_inclusive([' ', '\n']) {
                let broken = word.ends_with('\n');
                let word = word.trim_end_matches('\n');
                let size = self.measure(face, word.trim_end(), scale) + pad;
                if flow.x > flow.left && flow.x + size > flow.room {
                    flow.wrap();
                }
                let pieces = match size > flow.room - flow.left {
                    true => self.split_word(
                        face,
                        word,
                        flow.room - flow.x - pad,
                        flow.room - flow.left - pad,
                        scale,
                    ),
                    false => vec![(word.to_owned(), false)],
                };
                for (text, fresh) in pieces {
                    if fresh && flow.x > flow.left {
                        flow.wrap();
                    }
                    let width = self.measure(face, &text, scale) + pad;
                    flow.line.push(TextRun {
                        text,
                        style: style.clone(),
                        face,
                        x: flow.x,
                    });
                    flow.x += width;
                }
                if broken {
                    flow.wrap();
                }
            }
        }
    }

    /// Ширина кусков `runs` в одну строку.
    fn run_width(&mut self, runs: &[(String, RunStyle)], prose: InfoStyle, scale: f32) -> f32 {
        (runs.iter())
            .map(|(text, style)| self.measure(prose.face(style), text, scale))
            .sum()
    }

    /// Раскладывает описание `source` (Markdown) по блокам на строки не шире `room`: пункты
    /// списка с маркером и отступом, заголовок полужирным, блок кода с полями `prose.block`,
    /// строки таблицы - первая ячейка колонкой по самой широкой в таблице, остальные правее
    /// неё; слова по измеренной ширине, слово шире строки - по символам. Строка заголовка
    /// таблицы без текста пропускается.
    pub(crate) fn lay_blocks(
        &mut self,
        source: &str,
        room: f32,
        scale: f32,
        prose: InfoStyle,
    ) -> Vec<(BlockKind, Vec<Vec<TextRun>>)> {
        let blocks = crate::markdown::blocks(source);
        let mut laid = Vec::new();
        let mut column: Option<f32> = None;
        for (at, block) in blocks.iter().enumerate() {
            let mut pieces = runs(block);
            // Блок кода в рамке (`prose.block`) - строками без подложки кусков.
            let boxed = block.kind == BlockKind::Code && prose.block > 0.0;
            for (_, style) in &mut pieces {
                if boxed {
                    *style = RunStyle::Block;
                } else if matches!(block.kind, BlockKind::Heading(_)) && *style == RunStyle::Plain {
                    *style = RunStyle::Strong;
                }
            }
            let BlockKind::Row(_) = block.kind else {
                column = None;
                let mut flow = match &block.kind {
                    BlockKind::Item(depth, mark) => {
                        let step = match mark.ends_with('.') {
                            true => prose.number,
                            false => prose.bullet,
                        } * scale;
                        let mut flow = LineWrapper::new((*depth as f32 + 1.0) * step, room);
                        flow.line.push(TextRun {
                            text: mark.clone(),
                            style: RunStyle::Plain,
                            face: prose.body,
                            x: *depth as f32 * step,
                        });
                        flow
                    }
                    BlockKind::Code => {
                        LineWrapper::new(prose.block * scale, room - prose.block * scale)
                    }
                    _ => LineWrapper::new(0.0, room),
                };
                self.flow(&mut flow, &pieces, prose, scale);
                laid.push((block.kind.clone(), flow.finish()));
                continue;
            };
            let parts = cells(&pieces);
            if (parts.iter().flatten()).all(|(text, _)| text.trim().is_empty()) {
                continue;
            }
            let column = match column {
                Some(column) => column,
                None => {
                    let mut widest: f32 = 0.0;
                    for next in &blocks[at..] {
                        if !matches!(next.kind, BlockKind::Row(_)) {
                            break;
                        }
                        let first = cells(&runs(next)).swap_remove(0);
                        widest = widest.max(self.run_width(&first, prose, scale));
                    }
                    let found = (widest + prose.cell * scale).min(room / 2.0);
                    column = Some(found);
                    found
                }
            };
            let mut label = LineWrapper::new(0.0, column - prose.cell * scale);
            self.flow(&mut label, &parts[0], prose, scale);
            let mut rest = LineWrapper::new(column, room);
            for (place, cell) in parts.iter().enumerate().skip(1) {
                if place > 1 && rest.x > rest.left {
                    rest.x += self.measure(prose.body, " ", scale);
                }
                self.flow(&mut rest, cell, prose, scale);
            }
            let (label, rest) = (label.finish(), rest.finish());
            let lines = (0..label.len().max(rest.len()))
                .map(|index| {
                    let mut line = label.get(index).cloned().unwrap_or_default();
                    line.extend(rest.get(index).cloned().unwrap_or_default());
                    line
                })
                .collect();
            laid.push((block.kind.clone(), lines));
        }

        laid
    }

    /// Раскладывает описание `source` (Markdown) на строки не шире `room`: блоки через
    /// пустую строку, пункты списка и строки таблицы подряд.
    pub(crate) fn lay_doc(&mut self, source: &str, room: f32, scale: f32) -> Vec<Vec<TextRun>> {
        let mut lines: Vec<Vec<TextRun>> = Vec::new();
        let mut was_tight = false;
        for (kind, block) in self.lay_blocks(source, room, scale, CARD) {
            let tight = matches!(kind, BlockKind::Item(..) | BlockKind::Row(_));
            if !lines.is_empty() && !(tight && was_tight) {
                lines.push(Vec::new());
            }
            was_tight = tight;
            lines.extend(block);
        }

        lines
    }
}

/// Куски строки таблицы `runs` по ячейкам.
fn cells(runs: &[(String, RunStyle)]) -> Vec<Vec<(String, RunStyle)>> {
    let mut cells = vec![Vec::new()];
    for (text, style) in runs {
        for (place, part) in text.split(crate::markdown::CELL).enumerate() {
            if place > 0 {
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
fn runs(block: &Block) -> Vec<(String, RunStyle)> {
    (block.runs.iter())
        .map(|run| {
            let ui_style = match (&run.url, run.style) {
                (Some(url), _) => RunStyle::Link(url.clone()),
                (None, style) if style.code => RunStyle::Code,
                (None, style) if style.strong => RunStyle::Strong,
                (None, style) if style.emphasis => RunStyle::Italic,
                _ => RunStyle::Plain,
            };
            // Блок кода внутри описания - строки без склейки.
            let text = match block.kind {
                BlockKind::Code => run.text.replace('\n', " \n"),
                _ => run.text.clone(),
            };

            (text, ui_style)
        })
        .collect()
}
