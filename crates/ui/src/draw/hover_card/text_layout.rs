//! Раскладка подсказки: переносит прозу по словам, сохраняя начертания кусков, код - по строкам,
//! раскладывает блоки описания и таблицы.

use crate::{
    draw::{
        Face, Fonts, Scale,
        hover_card::{CONTINUATION_INDENT, InfoStyle, MAX_LINES, RunStyle},
        label::{Flow, FlowRun},
    },
    markdown::{Block, BlockKind},
};

/// Строка кода подсказки: байты текста и левый край.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CodeLine {
    pub(crate) text: String,
    /// С какого байта кода начинается строка: от него отсчитаны участки подсветки.
    pub(crate) start: usize,
    pub(crate) left: f32,
}

/// Цвета описания: обычный и полужирный текст, подложка кода в строке.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InfoColors {
    pub(crate) plain: u32,
    pub(crate) strong: u32,
    pub(crate) fill: u32,
}

/// Кусок строки описания одного вида: `x` - левый край от начала строки вместе с полем подложки.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextRun {
    pub(crate) text: String,
    pub(crate) style: RunStyle,
    pub(crate) face: Face,
    pub(crate) x: f32,
}

impl TextRun {
    /// Адрес ссылки, если она ведёт к месту в файле, а не на страницу.
    pub(crate) fn file_link(&self) -> Option<&str> {
        match &self.style {
            RunStyle::Link(url) => url.starts_with(FILE_SCHEME).then_some(url),
            _ => None,
        }
    }
}

const FILE_SCHEME: &str = "file://";

/// Строка описания: куски слева направо.
pub(crate) type TextLine = Vec<TextRun>;

/// Раскладывает описания начертаниями `info_style`.
#[derive(Clone, Copy)]
pub(crate) struct TextSetter<'a> {
    pub(crate) fonts: &'a Fonts,
    pub(crate) scale: Scale,
    pub(crate) info_style: InfoStyle,
}

/// Раскладывает строку кода `text` на строки не шире `max_width`. Подпись, которая не помещается
/// целиком, стоит как в объявлении: по параметру на строку.
pub(crate) fn code_lines(
    (fonts, scale): (&Fonts, Scale),
    text: &str,
    max_width: f32,
) -> Vec<CodeLine> {
    let indent = &text[..text.len() - text.trim_start().len()];
    let cell = fonts.width(Face::Mono, " ", scale);
    let base = fonts.width(Face::Mono, indent, scale);
    let parameter_left = base + CONTINUATION_INDENT as f32 * cell;
    let is_long = fonts.width(Face::Mono, text, scale) > max_width;
    // В узкой карточке отступ параметров занял бы больше половины строки.
    let is_split = is_long && parameter_left <= max_width / 2.0;
    let Some(pieces) = is_split.then(|| signature_pieces(text)).flatten() else {
        return wrap_code((fonts, scale), text, max_width);
    };
    let mut lines = Vec::new();
    for (index, (start, end)) in pieces.iter().copied().enumerate() {
        let is_parameter = index > 0 && index + 1 < pieces.len();
        let left = match (index, is_parameter) {
            (0, _) => 0.0,
            (_, true) => parameter_left,
            (_, false) => base,
        };
        let piece_lines = wrap_code((fonts, scale), &text[start..end], max_width - left);
        lines.extend(piece_lines.into_iter().map(|line| CodeLine {
            start: start + line.start,
            left: left + line.left,
            ..line
        }));
    }
    lines.truncate(MAX_LINES);

    lines
}

/// Куски подписи `text`, байты начала и конца: до скобки параметров вместе с ней, каждый параметр
/// с запятой и конец с закрывающей скобки. `None` - параметров нет или скобка не закрыта.
fn signature_pieces(text: &str) -> Option<Vec<(usize, usize)>> {
    let is_call = |byte: usize| {
        text[..byte].ends_with(|char: char| char.is_alphanumeric() || "_>".contains(char))
    };
    let (open, _) = text.match_indices('(').find(|(byte, _)| is_call(*byte))?;
    let mut pieces = vec![(0, open + 1)];
    let mut piece_start = open + 1;
    let (mut depth, mut quote, mut previous) = (0_usize, None, ' ');
    for (offset, char) in text[open + 1..].char_indices() {
        let byte = open + 1 + offset;
        let before = std::mem::replace(&mut previous, char);
        if let Some(open_quote) = quote {
            if char == open_quote && before != '\\' {
                quote = None;
            }
            continue;
        }
        match char {
            '"' => quote = Some(char),
            // Апостроф в `&'a str` - время жизни, а не строка.
            '\'' if !matches!(before, '&' | '<') && text[byte + 1..].contains('\'') => {
                quote = Some(char)
            }
            '(' | '[' | '{' | '<' => depth += 1,
            // Стрелки `->` и `=>` скобку не закрывают.
            '>' if matches!(before, '-' | '=') => {}
            ')' if depth == 0 => {
                pieces.push((piece_start, byte));
                pieces.push((byte, text.len()));
                break;
            }
            ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                pieces.push((piece_start, byte + 1));
                piece_start = byte + 1;
            }
            _ => {}
        }
    }
    let is_closed = pieces
        .last()
        .is_some_and(|&(start, _)| text[start..].starts_with(')'));
    let trimmed = pieces.into_iter().enumerate().map(|(index, (start, end))| {
        let piece = &text[start..end];
        let indent = match index {
            0 => 0,
            _ => piece.len() - piece.trim_start().len(),
        };

        (start + indent, end)
    });
    let pieces: Vec<_> = trimmed.filter(|(start, end)| start < end).collect();

    (is_closed && pieces.len() > 2).then_some(pieces)
}

/// Переносит код `text` на строки не шире `max_width`: после пробелов и запятых. Продолжение
/// отступает на `CONTINUATION_INDENT` пробелов больше самой строки. Больше `MAX_LINES` строк
/// карточка не покажет, и дальше них текст не раскладывается.
pub(crate) fn wrap_code(
    (fonts, scale): (&Fonts, Scale),
    text: &str,
    max_width: f32,
) -> Vec<CodeLine> {
    let indent = &text[..text.len() - text.trim_start().len()];
    let cell = fonts.width(Face::Mono, " ", scale);
    let hanging = fonts.width(Face::Mono, indent, scale) + CONTINUATION_INDENT as f32 * cell;
    let runs = [FlowRun::new(Face::Mono, text)];
    let flow = Flow {
        // В узкой карточке отступ оставляет строке не меньше половины ширины.
        hanging: hanging.min(max_width / 2.0),
        breaks_after_comma: true,
        max_rows: MAX_LINES,
        ..Flow::new(&runs, max_width)
    };
    let lines = fonts.flow(flow, scale);
    let lines = lines.iter().map(|row| {
        let piece = row.pieces.first();
        let bytes = piece.map_or(0..0, |piece| piece.bytes.clone());

        CodeLine {
            text: text[bytes.clone()].trim_end().to_owned(),
            start: bytes.start,
            left: piece.map_or(0.0, |piece| piece.left),
        }
    });

    lines.collect()
}

impl TextSetter<'_> {
    fn measure(&self, face: Face, text: &str) -> f32 {
        self.fonts.width(face, text, self.scale)
    }

    fn px(&self, size: f32) -> f32 {
        size * self.scale.ui
    }

    /// Набирает куски `runs` строками между `left` и `right`.
    fn lines(&self, runs: &[(String, RunStyle)], (left, right): (f32, f32)) -> Vec<TextLine> {
        let flow_runs: Vec<FlowRun> = (runs.iter())
            .map(|(text, style)| FlowRun {
                padding: match style {
                    RunStyle::Code => self.px(self.info_style.pad),
                    _ => 0.0,
                },
                ..FlowRun::new(self.info_style.face(style), text)
            })
            .collect();
        let rows = (self.fonts).flow(Flow::new(&flow_runs, right - left), self.scale);
        let lines = rows.iter().map(|row| {
            let pieces = row.pieces.iter().map(|piece| {
                let (text, style) = &runs[piece.run];

                TextRun {
                    text: text[piece.bytes.clone()].to_owned(),
                    style: style.clone(),
                    face: flow_runs[piece.run].face,
                    x: left + piece.left,
                }
            });

            pieces.collect()
        });
        let mut lines: Vec<TextLine> = lines.collect();
        // Перевод строки в конце блока новой строки не начинает.
        if lines.last().is_some_and(Vec::is_empty) {
            lines.pop();
        }

        lines
    }

    /// Ширина кусков `runs`, поставленных в одну строку.
    fn run_width(&self, runs: &[(String, RunStyle)]) -> f32 {
        (runs.iter())
            .map(|(text, style)| self.measure(self.info_style.face(style), text))
            .sum()
    }

    /// Раскладывает описание `source` (Markdown) по блокам на строки не шире `max_width`. Пункт
    /// списка получает маркер и отступ, заголовок - полужирное начертание, блок кода - поля
    /// `info_style.block`. В строках таблицы первая ячейка стоит колонкой по самой широкой в
    /// таблице, а остальные идут правее неё. Строка заголовка таблицы без текста пропускается.
    pub(crate) fn lay_blocks(
        &self,
        source: &str,
        max_width: f32,
    ) -> Vec<(BlockKind, Vec<TextLine>)> {
        let info_style = self.info_style;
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
                let lines = match &block.kind {
                    BlockKind::Item(depth, mark) => {
                        // Без маркера - продолжение прошлого пункта.
                        if !mark.is_empty() {
                            item_indent = match mark.ends_with('.') {
                                true => info_style.number,
                                false => info_style.bullet,
                            };
                        }
                        let indent = self.px(item_indent);
                        let left = (*depth as f32 + 1.0) * indent;
                        let mut lines = self.lines(&block_runs, (left, max_width));
                        let marker = TextRun {
                            text: mark.clone(),
                            style: RunStyle::Plain,
                            face: info_style.body,
                            x: *depth as f32 * indent,
                        };
                        match lines.first_mut() {
                            Some(line) => line.insert(0, marker),
                            None => lines.push(vec![marker]),
                        }

                        lines
                    }
                    BlockKind::Code => {
                        let padding = self.px(info_style.block);

                        self.lines(&block_runs, (padding, max_width - padding))
                    }
                    _ => self.lines(&block_runs, (0.0, max_width)),
                };
                laid_blocks.push((block.kind.clone(), lines));
                continue;
            };
            let cells = split_into_cells(&block_runs);
            if (cells.iter().flatten()).all(|(text, _)| text.trim().is_empty()) {
                continue;
            }
            let label_column = *label_column.get_or_insert_with(|| {
                let blocks = &blocks[block_index..];
                let widths = blocks[..crate::markdown::table_len(blocks).max(1)]
                    .iter()
                    .map(|row| {
                        let label = split_into_cells(&styled_runs(row)).swap_remove(0);

                        self.run_width(&label)
                    });
                let width = widths.fold(0.0, f32::max) + self.px(info_style.cell);

                width.min(max_width / 2.0)
            });
            let label_right = label_column - self.px(info_style.cell);
            let label = self.lines(&cells[0], (0.0, label_right));
            let mut rest_runs = Vec::new();
            for (cell_index, cell) in cells.iter().enumerate().skip(1) {
                if cell_index > 1 && !rest_runs.is_empty() {
                    rest_runs.push((" ".to_owned(), RunStyle::Plain));
                }
                rest_runs.extend_from_slice(cell);
            }
            let rest = self.lines(&rest_runs, (label_column, max_width));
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

    /// Ширина строк описания.
    pub(crate) fn doc_width(&self, lines: &[TextLine]) -> f32 {
        let rights = lines.iter().filter_map(|line| line.last()).map(|run| {
            let padding = match run.style {
                RunStyle::Code => self.px(self.info_style.pad),
                _ => 0.0,
            };

            run.x + self.measure(run.face, run.text.trim_end()) + padding
        });

        rights.fold(0.0, f32::max)
    }

    /// Раскладывает описание `source` (Markdown) на строки не шире `max_width`. Между блоками
    /// ставится пустая строка, а пункты списка и строки таблицы идут подряд.
    pub(crate) fn lay_doc(&self, source: &str, max_width: f32) -> Vec<TextLine> {
        let mut lines: Vec<TextLine> = Vec::new();
        let mut was_tight = false;
        for (kind, block) in self.lay_blocks(source, max_width) {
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

            (run.text.clone(), run_style)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::hover_card::CARD;

    const SCALE: Scale = Scale::DEFAULT;

    fn code_width(fonts: &Fonts, text: &str) -> f32 {
        fonts.width(Face::Mono, text, SCALE)
    }

    /// Подпись, которой мало ширины, стоит по параметру на строку; запятые внутри скобок, строк и
    /// типов параметров не делят.
    #[test]
    fn long_signature_has_a_parameter_per_line() {
        let fonts = Fonts::new();
        for (text, expected) in [
            (
                "public function getProfile(string $token, ?OriginContext $context = null): OriginProfileInterface",
                &[
                    "public function getProfile(",
                    "string $token,",
                    "?OriginContext $context = null",
                    "): OriginProfileInterface",
                ][..],
            ),
            (
                "fn run<T>(map: HashMap<String, u8>, name: &'a str, call: Fn(u8, u8) -> u8) -> Result<(), Error>",
                &[
                    "fn run<T>(",
                    "map: HashMap<String, u8>,",
                    "name: &'a str,",
                    "call: Fn(u8, u8) -> u8",
                    ") -> Result<(), Error>",
                ][..],
            ),
            (
                "function join($separator = ', ', array $a = [1, 2], $end = \")\"): string",
                &[
                    "function join(",
                    "$separator = ', ',",
                    "array $a = [1, 2],",
                    "$end = \")\"",
                    "): string",
                ][..],
            ),
        ] {
            let max_width = code_width(&fonts, &"x".repeat(40));
            let lines = code_lines((&fonts, SCALE), text, max_width);
            let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
            assert_eq!(texts, expected);
            assert!((lines[1].left - code_width(&fonts, "    ")).abs() < 0.1);
            for line in &lines {
                assert!(text[line.start..].starts_with(&line.text));
            }
            let whole = code_lines((&fonts, SCALE), text, code_width(&fonts, text));
            assert_eq!(whole.len(), 1, "помещается целиком");
        }
        // Скобок с параметрами нет или скобка не закрыта: обычный перенос.
        for text in [
            "function name_of_the_symbol(): VeryLongResult",
            "call(first, second, third, fourth, fifth",
        ] {
            let max_width = code_width(&fonts, &"x".repeat(20));
            assert_eq!(
                code_lines((&fonts, SCALE), text, max_width),
                wrap_code((&fonts, SCALE), text, max_width)
            );
        }
    }

    /// Строка кода переносится по своей ширине, а не по числу символов: таб и иероглиф шире буквы.
    /// Продолжение отступает, и ничего не теряется.
    #[test]
    fn code_is_wrapped_by_its_measured_width() {
        let fonts = Fonts::new();
        let max_width = code_width(&fonts, &"x".repeat(16));
        for text in [
            "\t\tодин два три четыре",
            "漢漢漢漢漢漢漢漢漢漢漢漢",
            "abcdefghij klmnop",
        ] {
            let lines = wrap_code((&fonts, SCALE), text, max_width);
            assert!(lines.len() > 1, "{text}");
            for line in &lines {
                let right = line.left + code_width(&fonts, &line.text);
                assert!(right <= max_width + 0.1, "{text}: {line:?}");
                assert!(text[line.start..].starts_with(&line.text));
            }
            assert!(lines[1].left > 0.0);
            let letters = |text: &str| text.replace([' ', '\t'], "");
            let shown_text: String = lines.iter().map(|line| letters(&line.text)).collect();
            assert_eq!(shown_text, letters(text));
        }
    }

    #[test]
    fn code_longer_than_the_card_is_not_wrapped_to_its_end() {
        let fonts = Fonts::new();
        let text = "слово ".repeat(1000);
        let lines = wrap_code((&fonts, SCALE), &text, 200.0);
        assert_eq!(lines.len(), MAX_LINES);
        // Слова разные, поэтому каждое разложено само: сколько их, видно по счётчику.
        let laid_count = |word_count: usize| {
            let words: Vec<String> = (0..word_count).map(|number| format!("w{number}")).collect();
            let fonts = Fonts::new();
            crate::draw::work_counts::take_work_counts();
            wrap_code((&fonts, SCALE), &words.join(" "), 200.0);

            crate::draw::work_counts::take_work_counts().laid_lines
        };
        assert!(laid_count(1000) > 0);
        assert_eq!(laid_count(2000), laid_count(1000));
    }

    #[test]
    fn continued_code_keeps_the_indent_of_its_line() {
        let fonts = Fonts::new();
        let text = "\t\tодин два три четыре пять шесть семь восемь девять десять";
        let lines = wrap_code((&fonts, SCALE), text, code_width(&fonts, &"x".repeat(30)));
        assert!(lines.len() > 2, "{lines:?}");
        let expected_left = code_width(&fonts, "\t\t    ");
        for line in &lines[1..] {
            assert!((line.left - expected_left).abs() < 0.1, "{lines:?}");
        }
    }

    #[test]
    fn numbered_item_keeps_its_indent_after_a_picture() {
        let fonts = Fonts::new();
        let info_style = InfoStyle {
            bullet: 20.0,
            number: 70.0,
            ..CARD
        };
        let source = "1. до ![схема](a.png) после";
        let setter = TextSetter {
            fonts: &fonts,
            scale: SCALE,
            info_style,
        };
        let blocks = setter.lay_blocks(source, 1000.0);
        let lefts: Vec<f32> = (blocks.iter())
            .filter(|(kind, _)| matches!(kind, BlockKind::Item(..)))
            .filter_map(|(_, lines)| Some(lines[0].iter().find(|run| run.text.len() > 2)?.x))
            .collect();
        assert_eq!(lefts, [70.0, 70.0]);
    }
}
