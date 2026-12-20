//! Раскладка подсказки: перенос прозы по словам с кусками разных начертаний, код по строкам,
//! блоки описания и таблицы.

use super::{CARD, HANG, InfoRow, InfoStyle, Look};
use crate::draw::base::{Face, Painter};
use crate::{
    markdown::{Block, Kind},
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
pub(crate) struct Piece {
    pub(crate) text: String,
    pub(crate) look: Look,
    pub(crate) face: Face,
    pub(crate) x: f32,
}

/// Строки блока описания, набираемые по словам: левый край и правая граница набора.
struct WrapMargins {
    lines: Vec<Vec<Piece>>,
    line: Vec<Piece>,
    x: f32,
    left: f32,
    room: f32,
}

impl WrapMargins {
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

/// Ширина текста начертанием при масштабе.
type Width<'a> = &'a mut dyn FnMut(Face, &str, f32) -> f32;

/// Набор описаний по мерке текста.
pub(crate) struct Setter<'a>(pub(crate) Width<'a>);

impl Painter {
    pub(super) fn wrap_measured(
        &mut self,
        face: Face,
        text: &str,
        room: f32,
        scale: f32,
    ) -> Vec<String> {
        Setter(&mut |face, text, scale| self.measure(face, text, scale))
            .wrap_measured(face, text, room, scale)
    }

    pub(super) fn wrap_code(&mut self, row: &InfoRow, room: f32, scale: f32) -> Vec<CodeLine> {
        Setter(&mut |face, text, scale| self.measure(face, text, scale)).wrap_code(row, room, scale)
    }

    pub(crate) fn lay_doc(&mut self, source: &str, room: f32, scale: f32) -> Vec<Vec<Piece>> {
        Setter(&mut |face, text, scale| self.measure(face, text, scale))
            .lay_doc(source, room, scale)
    }
}

impl Setter<'_> {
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
    pub(crate) fn wrap_code(&mut self, row: &InfoRow, room: f32, scale: f32) -> Vec<CodeLine> {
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
    fn flow(
        &mut self,
        flow: &mut WrapMargins,
        runs: &[(String, Look)],
        prose: InfoStyle,
        scale: f32,
    ) {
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
    fn run_width(&mut self, runs: &[(String, Look)], prose: InfoStyle, scale: f32) -> f32 {
        (runs.iter())
            .map(|(text, look)| self.measure(prose.face(look), text, scale))
            .sum()
    }

    /// Раскладывает описание `source` (Markdown) по блокам на строки не шире `room`: пункты
    /// списка со знаком и отступом, заголовок полужирным, блок кода с полями `prose.block`,
    /// строки таблицы - первая ячейка колонкой по самой широкой в таблице, остальные правее
    /// неё; слова по измеренной ширине, слово шире строки - по знакам. Строка заголовка
    /// таблицы без текста пропускается.
    pub(crate) fn lay_blocks(
        &mut self,
        source: &str,
        room: f32,
        scale: f32,
        prose: InfoStyle,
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
                        let mut flow = WrapMargins::new((*depth as f32 + 1.0) * step, room);
                        flow.line.push(Piece {
                            text: mark.clone(),
                            look: Look::Plain,
                            face: prose.body,
                            x: *depth as f32 * step,
                        });
                        flow
                    }
                    Kind::Code => WrapMargins::new(prose.block * scale, room - prose.block * scale),
                    _ => WrapMargins::new(0.0, room),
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
            let mut label = WrapMargins::new(0.0, column - prose.cell * scale);
            self.flow(&mut label, &parts[0], prose, scale);
            let mut rest = WrapMargins::new(column, room);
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
    pub(crate) fn lay_doc(&mut self, source: &str, room: f32, scale: f32) -> Vec<Vec<Piece>> {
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
    use super::super::ITEM;
    use super::*;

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
