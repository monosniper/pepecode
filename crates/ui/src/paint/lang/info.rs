//! Подсказка о слове под указателем: ошибка в этом месте, код с подсветкой и описание по
//! разметке Markdown.

use crate::paint::{
    Face, Painter, Rect, draw_slanted, draw_tinted,
    kit::{Canvas, Icon, Layer, Lift, Role, Size, Target},
    size,
};
use crate::{
    markdown::{Block, Kind},
    syntax::Span,
    theme::{ITALIC, ROMAN},
};

/// Строка подсказки: текст, цвета подсветки и код ли это. Текст описания - разметка Markdown.
pub struct InfoRow<'a> {
    pub text: &'a str,
    pub colors: &'a [Span],
    pub code: bool,
}

/// Подсказка при масштабе 1 (`pc-hovercard`): наибольшая ширина описания, наименьшая ширина,
/// поля, высота строки замечания, отступ от слова, поле до краёв редактора.
const WIDTH: f32 = 580.0;
const NARROW: f32 = 280.0;
const PAD: (f32, f32) = (8.0, 12.0);
const DIAG_LINE: f32 = 20.0;
const AWAY: f32 = 4.0;
const MARGIN: f32 = 8.0;
/// Отступ продолжения перенесённой строки кода, в пробелах.
const HANG: usize = 4;
/// Отступ пункта списка на уровень вложенности.
const ITEM: f32 = 16.0;
/// Больше стольких строк подсказка не показывает.
const LINES: usize = 24;

/// Строка кода подсказки: текст и участки подсветки в байтах этого текста.
struct CodeLine {
    text: String,
    colors: Vec<Span>,
}

/// Вид куска описания.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::paint) enum Look {
    Plain,
    Strong,
    Italic,
    Code,
    /// Строка блока кода: моноширинно, без подложки куска.
    Block,
    /// Ссылка с адресом.
    Link(String),
}

/// Начертания и отступы описания при масштабе 1.
#[derive(Clone, Copy, Debug)]
pub(in crate::paint) struct Prose {
    pub(in crate::paint) body: Face,
    pub(in crate::paint) strong: Face,
    pub(in crate::paint) code: Face,
    /// Отступ пункта списка со знаком и с номером на уровень вложенности.
    pub(in crate::paint) bullet: f32,
    pub(in crate::paint) number: f32,
    /// Поле подложки кода в строке слева и справа.
    pub(in crate::paint) pad: f32,
    /// Поле блока кода слева и справа.
    pub(in crate::paint) block: f32,
    /// Зазор между первой ячейкой строки таблицы и остальными.
    pub(in crate::paint) cell: f32,
}

impl Prose {
    pub(in crate::paint) fn face(&self, look: &Look) -> Face {
        match look {
            Look::Strong => self.strong,
            Look::Code | Look::Block => self.code,
            _ => self.body,
        }
    }
}

/// Описание подсказки.
const CARD: Prose = Prose {
    body: Face::Body,
    strong: Face::Strong,
    code: Face::Mono,
    bullet: ITEM,
    number: ITEM,
    pad: CODE_PAD,
    block: 0.0,
    cell: 8.0,
};

/// Цвета описания: обычный и полужирный текст, подложка кода в строке.
#[derive(Clone, Copy, Debug)]
pub(in crate::paint) struct Ink {
    pub(in crate::paint) plain: u32,
    pub(in crate::paint) strong: u32,
    pub(in crate::paint) fill: u32,
}

/// Кусок строки описания: текст, вид, начертание и левый край от начала строки.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::paint) struct Piece {
    pub(in crate::paint) text: String,
    pub(in crate::paint) look: Look,
    pub(in crate::paint) face: Face,
    pub(in crate::paint) x: f32,
}

/// Строки блока описания, набираемые по словам: левый край и правая граница набора.
struct Flow {
    lines: Vec<Vec<Piece>>,
    line: Vec<Piece>,
    x: f32,
    left: f32,
    room: f32,
}

impl Flow {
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

    fn finish(mut self) -> Vec<Vec<Piece>> {
        if !self.line.is_empty() {
            self.lines.push(self.line);
        }

        self.lines
    }
}

/// Часть подсказки: замечание (перенесённые строки), код или описание (строки из кусков).
enum Part {
    Diag(Vec<String>),
    Code(Vec<CodeLine>),
    Doc(Vec<Vec<Piece>>),
}

/// Подложка кода внутри строки описания: поля слева и справа.
const CODE_PAD: f32 = 3.0;

impl Painter {
    /// Переносит `text` начертанием `face` по словам на строки не шире `room`: ширины слов
    /// измерены; слово шире строки переносится по символам.
    fn wrap_measured(&mut self, face: Face, text: &str, room: f32, scale: f32) -> Vec<String> {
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
                for piece in self.chop(face, word, room - width, room, scale) {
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
    fn chop(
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
        // Первый кусок не поместился даже одним знаком - он тоже с новой строки.
        if let Some(first) = pieces.first_mut()
            && first.0.is_empty()
        {
            pieces.remove(0);
        }

        pieces
    }

    /// Строка кода `row`, перенесённая по пробелам и запятым на строки не шире `room`; у
    /// продолжения отступ `HANG` пробелов сверх отступа строки. Цвета идут за кусками.
    fn wrap_code(&mut self, row: &InfoRow, room: f32, scale: f32) -> Vec<CodeLine> {
        let text = row.text;
        let cell = self.measure(Face::Mono, "x", scale).max(1.0);
        let columns = ((room / cell).floor() as usize).max(HANG + 8);
        let indent = text.len() - text.trim_start().len();
        let hang = " ".repeat(indent + HANG);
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
                    // Последний пробел или запятая в пределах строки; без них - по знакам.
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
    /// знакам, `\n` в куске начинает новую строку.
    fn flow(&mut self, flow: &mut Flow, runs: &[(String, Look)], prose: Prose, scale: f32) {
        for (text, look) in runs {
            let face = prose.face(look);
            let pad = match look {
                Look::Code => 2.0 * prose.pad * scale,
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
                    true => self.chop(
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
                    flow.line.push(Piece {
                        text,
                        look: look.clone(),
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
    fn run_width(&mut self, runs: &[(String, Look)], prose: Prose, scale: f32) -> f32 {
        (runs.iter())
            .map(|(text, look)| self.measure(prose.face(look), text, scale))
            .sum()
    }

    /// Раскладывает описание `source` (Markdown) по блокам на строки не шире `room`: пункты
    /// списка со знаком и отступом, заголовок полужирным, блок кода с полями `prose.block`,
    /// строки таблицы - первая ячейка колонкой по самой широкой в таблице, остальные правее
    /// неё; слова по измеренной ширине, слово шире строки - по знакам. Строка заголовка
    /// таблицы без текста пропускается.
    pub(in crate::paint) fn lay_blocks(
        &mut self,
        source: &str,
        room: f32,
        scale: f32,
        prose: Prose,
    ) -> Vec<(Kind, Vec<Vec<Piece>>)> {
        let blocks = crate::markdown::blocks(source);
        let mut laid = Vec::new();
        let mut column: Option<f32> = None;
        for (at, block) in blocks.iter().enumerate() {
            let mut pieces = runs(block);
            // Блок кода в рамке (`prose.block`) - строками без подложки кусков.
            let boxed = block.kind == Kind::Code && prose.block > 0.0;
            for (_, look) in &mut pieces {
                if boxed {
                    *look = Look::Block;
                } else if matches!(block.kind, Kind::Heading(_)) && *look == Look::Plain {
                    *look = Look::Strong;
                }
            }
            let Kind::Row(_) = block.kind else {
                column = None;
                let mut flow = match &block.kind {
                    Kind::Item(depth, mark) => {
                        let step = match mark.ends_with('.') {
                            true => prose.number,
                            false => prose.bullet,
                        } * scale;
                        let mut flow = Flow::new((*depth as f32 + 1.0) * step, room);
                        flow.line.push(Piece {
                            text: mark.clone(),
                            look: Look::Plain,
                            face: prose.body,
                            x: *depth as f32 * step,
                        });
                        flow
                    }
                    Kind::Code => Flow::new(prose.block * scale, room - prose.block * scale),
                    _ => Flow::new(0.0, room),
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
                        if !matches!(next.kind, Kind::Row(_)) {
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
            let mut label = Flow::new(0.0, column - prose.cell * scale);
            self.flow(&mut label, &parts[0], prose, scale);
            let mut rest = Flow::new(column, room);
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
    pub(in crate::paint) fn lay_doc(
        &mut self,
        source: &str,
        room: f32,
        scale: f32,
    ) -> Vec<Vec<Piece>> {
        let mut lines: Vec<Vec<Piece>> = Vec::new();
        let mut was_tight = false;
        for (kind, block) in self.lay_blocks(source, room, scale, CARD) {
            let tight = matches!(kind, Kind::Item(..) | Kind::Row(_));
            if !lines.is_empty() && !(tight && was_tight) {
                lines.push(Vec::new());
            }
            was_tight = tight;
            lines.extend(block);
        }

        lines
    }

    /// Рисует подсказку под словом, левый нижний угол которого - `at`, а если снизу не хватает
    /// места - над ним: замечание `error` (текст и ошибка ли это), код на утопленной подложке
    /// во всю ширину карточки, описание. Карточка не шире области без полей: длинный код
    /// переносится, а не обрезается. Ссылки описания - в ссылках кадра для щелчка.
    pub fn info(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        at: (f64, f64),
        rows: &[InfoRow],
        error: Option<(&str, bool)>,
    ) {
        let canvas = &mut canvas.above(Layer::Over);
        let theme = self.theme;
        let (pad_y, pad_x) = (PAD.0 * scale, PAD.1 * scale);
        let icon = 24.0 * scale;
        let most = (canvas.area.width as f32 - 2.0 * MARGIN * scale).max(1.0);
        // Описание и замечание - до 580, код - по самой длинной строке до края области.
        let mut widest = error.map_or(0.0, |(text, _)| {
            self.measure(Face::Body, text, scale) + icon
        });
        for row in rows {
            let width = match row.code {
                true => self.measure(Face::Mono, row.text, scale),
                false => self.measure(Face::Body, row.text, scale).min(WIDTH * scale),
            };
            widest = widest.max(width);
        }
        let width = (widest + 2.0 * pad_x).clamp((NARROW * scale).min(most), most);
        let room = width - 2.0 * pad_x;
        let mut parts: Vec<Part> = Vec::new();
        if let Some((text, _)) = error {
            parts.push(Part::Diag(self.wrap_measured(
                Face::Body,
                text,
                room - icon,
                scale,
            )));
        }
        let mut doc = String::new();
        let flush = |painter: &mut Painter, doc: &mut String, parts: &mut Vec<Part>| {
            if !doc.trim().is_empty() {
                let lines = painter.lay_doc(doc, room, scale);
                parts.push(Part::Doc(lines));
            }
            doc.clear();
        };
        for row in rows {
            match (row.code, parts.last_mut()) {
                (false, _) => {
                    doc.push_str(row.text);
                    doc.push('\n');
                }
                (true, last) => {
                    let lines = self.wrap_code(row, room, scale);
                    match (doc.trim().is_empty(), last) {
                        (true, Some(Part::Code(code))) => code.extend(lines),
                        _ => {
                            flush(self, &mut doc, &mut parts);
                            parts.push(Part::Code(lines));
                        }
                    }
                }
            }
        }
        flush(self, &mut doc, &mut parts);
        // Пустые строки в конце описания не нужны; всё вместе - не больше `LINES` строк.
        let mut left_lines = LINES;
        for part in &mut parts {
            let lines = match part {
                Part::Diag(lines) => {
                    lines.truncate(left_lines);
                    lines.len()
                }
                Part::Doc(lines) => {
                    while lines.last().is_some_and(Vec::is_empty) {
                        lines.pop();
                    }
                    lines.truncate(left_lines);
                    lines.len()
                }
                Part::Code(code) => {
                    code.truncate(left_lines);
                    code.len()
                }
            };
            left_lines -= lines;
        }
        parts.retain(|part| match part {
            Part::Diag(lines) => !lines.is_empty(),
            Part::Doc(lines) => !lines.is_empty(),
            Part::Code(code) => !code.is_empty(),
        });
        let (diag, mono, body) = (
            size(DIAG_LINE, scale),
            Face::Mono.line(scale),
            Face::Body.line(scale),
        );
        let tall = |part: &Part| -> usize {
            let pad = 2 * pad_y as usize;
            match part {
                Part::Diag(lines) => pad + lines.len() * diag + size(1.0, scale),
                Part::Code(code) => pad + code.len() * mono,
                Part::Doc(lines) => pad + lines.len() * body + size(4.0, scale),
            }
        };
        let height = parts.iter().map(tall).sum::<usize>();
        if height == 0 {
            return;
        }
        let away = ((AWAY * scale) as i32, MARGIN * scale);
        let rect = crate::paint::kit::anchor(scale, at, (width, height), canvas.area, away);
        let Rect { left, top, .. } = rect;
        self.float(canvas, scale, rect, Lift::Low);
        self.hit(canvas, rect, Target::Info, Role::Area);
        let mut y = top;
        let x = left + pad_x;
        let count = parts.len();
        for (place, part) in parts.iter().enumerate() {
            let part_top = y;
            let part_height = tall(part);
            match part {
                Part::Diag(lines) => {
                    let (sign, color) = match error {
                        Some((_, false)) => (Icon::Warning, theme.warning),
                        _ => (Icon::Error, theme.error),
                    };
                    let row_top = part_top + pad_y as i32;
                    let sign_top = Size::S16.top(row_top, diag, scale);
                    self.icons
                        .draw(canvas, scale, sign, Size::S16, (x, sign_top), color);
                    for (index, text) in lines.iter().enumerate() {
                        let row = row_top + (index * diag) as i32;
                        let top = Face::Body.centered(row, diag, scale);
                        self.write(canvas, scale, Face::Body, text, (x + icon, top), theme.text);
                    }
                    // Черта под замечанием отделяет его от кода и описания ниже.
                    if place + 1 < count {
                        let ring = size(1.0, scale);
                        let rule = part_top + (part_height - ring) as i32;
                        canvas.fill(left, rect.right(), rule, ring, self.raised_hair());
                    }
                }
                Part::Code(code) => {
                    // Код - во всю ширину карточки (`pc-hovercard-code`), у края карточки
                    // скруглён по ней.
                    let radius = Lift::Low.radius() * scale;
                    let edges = (left, rect.right());
                    canvas.round(edges, part_top, part_height, radius, theme.inset);
                    let corner = (radius.ceil() as usize).min(part_height / 2);
                    if place > 0 {
                        canvas.fill(edges.0, edges.1, part_top, corner, theme.inset);
                    }
                    if place + 1 < count {
                        let bottom = part_top + (part_height - corner) as i32;
                        canvas.fill(edges.0, edges.1, bottom, corner, theme.inset);
                    }
                    let mut clip =
                        canvas.part(0, 0, (rect.right() - pad_x).max(0.0) as usize, usize::MAX);
                    for (index, row) in code.iter().enumerate() {
                        let top = part_top + pad_y as i32 + (index * mono) as i32;
                        let tint = Some((row.colors.as_slice(), 0, &theme));
                        let laid = crate::paint::kit::label(
                            &mut self.labels,
                            &mut self.fonts,
                            Face::Mono,
                            &row.text,
                            scale,
                        );
                        let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
                        draw_tinted(&mut clip, fonts, glyphs, laid, (x, top), theme.text, tint);
                    }
                }
                Part::Doc(lines) => {
                    let ink = Ink {
                        plain: theme.muted,
                        strong: theme.text,
                        fill: self.on_raised(crate::paint::FILL_ACTIVE),
                    };
                    for (index, pieces) in lines.iter().enumerate() {
                        let row = part_top + pad_y as i32 + (index * body) as i32;
                        for piece in pieces {
                            self.doc_piece(canvas, scale, piece, (x, row, body), (CARD, ink), None);
                        }
                    }
                }
            }
            y += part_height as i32;
        }
    }

    /// Рисует кусок описания `piece` в строке с левым краем, верхом и высотой `at` начертаниями
    /// `prose` цветами `ink`. Ссылка встаёт в ссылки кадра с первой строкой докблока `doc`
    /// (у описания подсказки его нет) и оставляет место в карте кадра для щелчка.
    pub(in crate::paint) fn doc_piece(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        piece: &Piece,
        at: (f32, i32, usize),
        (prose, ink): (Prose, Ink),
        doc: Option<usize>,
    ) {
        let theme = self.theme;
        let (left, row, line) = at;
        let face = piece.face;
        let text = piece.text.trim_end();
        let mut x = left + piece.x;
        let top = face.centered(row, line, scale);
        let laid = crate::paint::kit::label(&mut self.labels, &mut self.fonts, face, text, scale);
        let width = laid.width;
        let (color, slant) = match &piece.look {
            Look::Plain => (ink.plain, ROMAN),
            Look::Strong => (ink.strong, ROMAN),
            Look::Italic => (ink.plain, ITALIC),
            Look::Code | Look::Block => (theme.text, ROMAN),
            Look::Link(_) => (theme.info, ROMAN),
        };
        if piece.look == Look::Code {
            let pad = prose.pad * scale;
            let high = row + size(1.0, scale) as i32;
            let tall = line.saturating_sub(2 * size(1.0, scale));
            canvas.round(
                (x, x + width + 2.0 * pad),
                high,
                tall,
                3.0 * scale,
                ink.fill,
            );
            x += pad;
        }
        let laid = crate::paint::kit::label(&mut self.labels, &mut self.fonts, face, text, scale);
        draw_slanted(
            canvas,
            (&mut self.fonts, &mut self.glyphs),
            laid,
            (x, top),
            (color, slant),
        );
        if let Look::Link(url) = &piece.look {
            let target = Target::Link(self.links.len());
            let hovered = self.hover == target;
            let under = row + line as i32 - size(2.0, scale) as i32;
            let thick = size(1.0, scale);
            let underline = if hovered { theme.text } else { theme.info };
            canvas.fill(x, x + width, under, thick, underline);
            let rect = Rect {
                left: x,
                top: row,
                width,
                height: line,
            };
            self.hit(canvas, rect, target, Role::Link);
            self.links.push(Link {
                url: url.clone(),
                doc,
            });
        }
    }

    /// Ссылка прошлого кадра с номером `index` (`Target::Link`).
    pub fn link(&self, index: usize) -> Option<&Link> {
        self.links.get(index)
    }
}

/// Нажимаемая ссылка кадра: адрес или имя кода и первая строка оформленного докблока, в
/// котором она стоит (у ссылки описания подсказки о слове её нет).
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub url: String,
    pub doc: Option<usize>,
}

/// Куски строки таблицы `runs` по ячейкам.
fn cells(runs: &[(String, Look)]) -> Vec<Vec<(String, Look)>> {
    let mut cells = vec![Vec::new()];
    for (text, look) in runs {
        for (place, part) in text.split(crate::markdown::CELL).enumerate() {
            if place > 0 {
                cells.push(Vec::new());
            }
            if let Some(cell) = cells.last_mut()
                && !part.is_empty()
            {
                cell.push((part.to_owned(), look.clone()));
            }
        }
    }

    cells
}

/// Куски блока описания с их видом.
fn runs(block: &Block) -> Vec<(String, Look)> {
    (block.runs.iter())
        .map(|run| {
            let look = match (&run.url, run.style) {
                (Some(url), _) => Look::Link(url.clone()),
                (None, style) if style.code => Look::Code,
                (None, style) if style.strong => Look::Strong,
                (None, style) if style.emphasis => Look::Italic,
                _ => Look::Plain,
            };
            // Блок кода внутри описания - строки без склейки.
            let text = match block.kind {
                Kind::Code => run.text.replace('\n', " \n"),
                _ => run.text.clone(),
            };

            (text, look)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_reaches_the_card_edges_without_a_frame() {
        let mut painter = Painter::new();
        let (width, height) = (700, 200);
        let mut pixels = vec![0; width * height];
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        let rows = [InfoRow {
            text: "protected const int TIMEOUT = 15;",
            colors: &[],
            code: true,
        }];
        painter.info(&mut canvas, 1.0, (40.0, 30.0), &rows, None);
        // Карточка с верхом 34: код 8 + 18 + 8 во всю её высоту, без полос `raised`.
        let inset = painter.theme.inset;
        let at = |x: usize, y: usize| pixels[y * width + x];
        assert_eq!(at(100, 34), inset);
        assert_eq!(at(100, 34 + 33), inset);
        assert_eq!(at(41 + 10, 34 + 17), inset);
        assert_ne!(at(100, 34 + 34), inset);
    }

    #[test]
    fn long_code_wraps_at_commas_with_a_hanging_indent() {
        let mut painter = Painter::new();
        let text = "public function generateHOTP(string $rawBytes, int $counter, int $digits = self::DIGITS): string";
        let counter = text.find("counter").unwrap() as u32;
        let keyword = crate::syntax::Class::Keyword;
        let colors = [(0, 6, keyword), (counter, counter + 6, keyword)];
        let row = InfoRow {
            text,
            colors: &colors,
            code: true,
        };
        let cell = painter.measure(Face::Mono, "x", 1.0);
        let lines = painter.wrap_code(&row, 50.0 * cell, 1.0);
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "public function generateHOTP(string $rawBytes,",
                "    int $counter, int $digits = self::DIGITS):",
                "    string",
            ]
        );
        // Цвета идут за кусками: `public` в первой строке, `counter` во второй со сдвигом.
        assert_eq!(lines[0].colors[0], colors[0]);
        assert_eq!(
            &lines[1].text[lines[1].colors[0].0 as usize..lines[1].colors[0].1 as usize],
            "counte"
        );
        // Короткая строка остаётся как есть.
        let row = InfoRow {
            text: "const A = 1;",
            colors: &[],
            code: true,
        };
        assert_eq!(
            painter.wrap_code(&row, 50.0 * cell, 1.0)[0].text,
            "const A = 1;"
        );
    }

    #[test]
    fn description_markdown_keeps_links_code_and_lists() {
        let mut painter = Painter::new();
        let source = "Строит **запрос** из `$data`, см. [http_build_query](https://php.net/manual/en/function.http-build-query.php)\n\n- один\n- два\n";
        let lines = painter.lay_doc(source, 1000.0, 1.0);
        let looks: Vec<(&str, &Look)> = lines[0]
            .iter()
            .map(|piece| (piece.text.trim_end(), &piece.look))
            .collect();
        assert!(looks.contains(&("запрос", &Look::Strong)));
        assert!(looks.contains(&("$data", &Look::Code)));
        let url = "https://php.net/manual/en/function.http-build-query.php".to_owned();
        assert!(looks.contains(&("http_build_query", &Look::Link(url))));
        // Пустая строка между абзацем и списком, пункты подряд со знаком и отступом.
        assert!(lines[1].is_empty());
        assert_eq!((lines[2][0].text.as_str(), lines[2][1].x), ("•", ITEM));
        assert_eq!(lines[3][1].text, "два");
        // Голая длинная ссылка переносится по знакам, не шире строки.
        let bare = "[https://php.net/manual/en/function.http-build-query.php](https://php.net/manual/en/function.http-build-query.php)";
        let room = 150.0;
        for line in painter.lay_doc(bare, room, 1.0) {
            let last = line.last().unwrap();
            let right = last.x + painter.measure(last.face, last.text.trim_end(), 1.0);
            assert!(right <= room + 0.5, "{right}");
        }
    }

    #[test]
    fn text_wraps_by_measured_words() {
        let mut painter = Painter::new();
        let word = painter.measure(Face::Body, "слово", 1.0);
        let space = painter.measure(Face::Body, " ", 1.0);
        let room = 2.0 * word + space + 1.0;
        let text = "слово слово слово";
        assert_eq!(
            painter.wrap_measured(Face::Body, text, room, 1.0),
            ["слово слово", "слово"]
        );
        // Слово шире строки переносится по знакам, ничего не выходит за край.
        let narrow = painter.measure(Face::Body, "сло", 1.0) + 0.5;
        let chopped = painter.wrap_measured(Face::Body, "слово", narrow, 1.0);
        assert_eq!(chopped.concat(), "слово");
        assert!(chopped.len() > 1);
        for line in &chopped {
            assert!(painter.measure(Face::Body, line, 1.0) <= narrow, "{line}");
        }
        assert!(
            painter
                .wrap_measured(Face::Body, "  ", 50.0, 1.0)
                .is_empty()
        );
    }
}
