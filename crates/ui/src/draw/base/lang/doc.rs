//! Докблок, показанный оформленным вместо исходного текста: раскладка по ширине области и
//! отрисовка в рядах высокой строки (`Command::Tall`), знак переключения у номера строки.

use crate::draw::base::{
    Face, Painter, Rect,
    editor::text::{MARK, TEXT_PAD, digits, gutter_width, seek},
    kit::{Canvas, Icon, Role, Size, Target, blend},
    lang::info::{InfoColors, InfoStyle, Piece, Setter},
    line_height, size,
};
use crate::{markdown::Kind, syntax::Class};
use pepe_core::Editor;

/// Докблок файла: первая и последняя строка и его разметка Markdown.
#[derive(Clone, Debug, PartialEq)]
pub struct DocBlock {
    pub head: usize,
    pub last: usize,
    pub text: String,
}

/// Блок при масштабе 1 по "Rendered view" IntelliJ IDEA (`DocRenderer`): поле снаружи и
/// внутри сверху и снизу, текст от линии слева и до края справа, толщина линии, скругление
/// подложки под указателем справа.
pub(crate) const MARGIN: f32 = 4.0;
pub(crate) const INSET: f32 = 2.0;
pub(crate) const LEFT: f32 = 14.0;
pub(crate) const RIGHT: f32 = 12.0;
pub(crate) const GUIDE: f32 = 2.0;
pub(crate) const ARC: f32 = 5.0;
/// Ширина блока от начала текста: ширина области текста в этих пределах
/// (`DocRendererAppearanceSettings`).
const WIDTH: (f32, f32) = (350.0, 680.0);
/// Наименьшая ширина текста блока.
const NARROW: f32 = 160.0;
/// Разметка блока (CSS `DocRenderer` и `JBHtmlPane`): до первого абзаца (`body` 2 и абзац 4),
/// после последнего, между абзацами, между пунктами списка; поле блока кода сверху и снизу и
/// его скругление.
pub(crate) const HEAD: f32 = 6.0;
const TAIL: f32 = 4.0;
const PARAGRAPH: f32 = 8.0;
const ITEM: f32 = 6.0;
const BOX: f32 = 10.0;
pub(crate) const BOX_ARC: f32 = 10.0;
/// Доля цвета комментария в линии слева: `DOC_COMMENT_GUIDE` к `DOC_COMMENT` схемы Dark.
pub(crate) const GUIDE_SHARE: u32 = 0x66;
/// Начертания и отступы текста блока: `ul` 10, `ol` 20, код в строке `padding: 1px 4px`,
/// блок кода `padding: 10px 13px`, название секции тегов `padding-right: 5px`.
pub(crate) const RENDERED: InfoStyle = InfoStyle {
    body: Face::Doc,
    strong: Face::DocStrong,
    code: Face::DocCode,
    bullet: 10.0,
    number: 20.0,
    pad: 4.0,
    block: 13.0,
    cell: 5.0,
};

/// Разложенный блок: строки (верх от начала текста, высота, куски), блоки кода (верх и низ)
/// и высота текста.
pub(crate) struct BlockLayout {
    pub(crate) rows: Vec<(f32, usize, Vec<Piece>)>,
    pub(crate) boxes: Vec<(f32, f32)>,
    height: f32,
}

/// Зазор перед блоком разметки `kind` со строками `lines` после блока `prev` при масштабе 1.
/// Продолжение секции тегов (строка таблицы без названия) - вплотную.
fn gap(prev: &Kind, kind: &Kind, lines: &[Vec<Piece>]) -> f32 {
    match (prev, kind) {
        (Kind::Item(..), Kind::Item(..)) => ITEM,
        (Kind::Row(_), Kind::Row(_))
            if lines
                .first()
                .is_some_and(|line| line.iter().all(|piece| piece.x > 0.0)) =>
        {
            0.0
        }
        _ => PARAGRAPH,
    }
}

/// Отступ строки `head` от начала текста в пикселях и ширина текста блока в области шириной
/// `width` при ширине символа `cell`.
pub(crate) fn span(
    editor: &Editor,
    head: usize,
    width: usize,
    (scale, cell): (f32, f32),
) -> (f32, f32) {
    let gutter = gutter_width(digits(editor), scale, cell);
    let line = editor
        .buffer()
        .line(head, 0..editor.buffer().line_len(head));
    let lead = &line[..line.len() - line.trim_start().len()];
    let (_, cells) = seek([lead].into_iter(), usize::MAX);
    let indent = cells as f32 * cell;
    let area = (width as f32 - gutter).clamp(WIDTH.0 * scale, WIDTH.1 * scale);
    let room = area - indent - (LEFT + RIGHT) * scale;

    (indent, room.max(NARROW * scale))
}

impl BlockLayout {
    /// Строки блока `block` с их верхом и блоки кода при ширине текста `room`; `text` и `code` -
    /// высота строки текста и кода.
    pub(crate) fn new(
        setter: &mut Setter,
        block: &DocBlock,
        room: f32,
        (text, code): (usize, usize),
        scale: f32,
    ) -> Self {
        let mut laid = BlockLayout {
            rows: Vec::new(),
            boxes: Vec::new(),
            height: 0.0,
        };
        let mut prev: Option<Kind> = None;
        for (kind, lines) in setter.lay_blocks(&block.text, room, scale, RENDERED) {
            if let Some(prev) = &prev {
                laid.height += gap(prev, &kind, &lines) * scale;
            }
            let boxed = kind == Kind::Code;
            let top = laid.height;
            if boxed {
                laid.height += BOX * scale;
            }
            for pieces in lines {
                let tall = if boxed { code } else { text };
                laid.rows.push((laid.height, tall, pieces));
                laid.height += tall as f32;
            }
            if boxed {
                laid.height += BOX * scale;
                laid.boxes.push((top, laid.height));
            }
            prev = Some(kind);
        }

        laid
    }

    /// Высота блока с полями в пикселях.
    pub(crate) fn height(&self, scale: f32) -> f32 {
        self.height + (2.0 * (MARGIN + INSET) + HEAD + TAIL) * scale
    }

    /// Сколько рядов высотой `line` занимает блок: не меньше двух, чтобы его было видно отдельным
    /// от строк кода.
    pub(crate) fn lines(&self, line: usize, scale: f32) -> usize {
        (self.height(scale).ceil() as usize).div_ceil(line).max(2)
    }
}

impl Painter {
    fn doc_span(&mut self, editor: &Editor, head: usize, width: usize, scale: f32) -> (f32, f32) {
        let cell = self.cell_width(scale);

        span(editor, head, width, (scale, cell))
    }

    fn doc_laid(
        &mut self,
        editor: &Editor,
        block: &DocBlock,
        width: usize,
        scale: f32,
    ) -> BlockLayout {
        let (_, room) = self.doc_span(editor, block.head, width, scale);
        let lines = (Face::Doc.line(scale), Face::DocCode.line(scale));
        let mut setter = Setter(&mut |face, text, scale| self.measure(face, text, scale));

        BlockLayout::new(&mut setter, block, room, lines, scale)
    }

    /// Знаки докблоков `docs` у строк `shown` (номер и верх ряда) и оформленные блоки поверх
    /// их рядов: фон текста, линия слева цветом комментария, текст по разметке посередине
    /// рядов. Знак у исходного блока - книга, у оформленного - код; место знака и весь
    /// оформленный блок в карте - `Target::Doc`, его ссылки поверх - `Target::Link`; под
    /// указателем у блока подложка.
    pub(in crate::draw::base) fn docs(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (editor, docs): (&Editor, &[DocBlock]),
        shown: &[(usize, i32)],
        (gutter, shift): (f32, f32),
    ) {
        let theme = self.theme;
        let width = canvas.area.width;
        let line = line_height(scale);
        let comment = theme.syntax[Class::Comment.index()];
        let ink = InfoColors {
            plain: comment,
            strong: comment,
            fill: theme.active,
        };
        for &(index, top) in shown {
            let Ok(at) = docs.binary_search_by_key(&index, |block| block.head) else {
                continue;
            };
            let block = &docs[at];
            // Тот же признак, по которому строки текста уступают блоку место.
            let rendered = editor.is_tall(index);
            let lit = self.hover == Target::Doc(index);
            let column = gutter
                - (MARK
                    + crate::draw::base::editor::text::GIT
                    + crate::draw::base::editor::text::FOLD
                    + TEXT_PAD)
                    * scale;
            if rendered {
                let rows = editor.rows_of(index);
                let height = rows * line;
                canvas.fill(
                    0.0,
                    gutter,
                    top + line as i32,
                    height - line,
                    theme.background,
                );
                let (indent, room) = self.doc_span(editor, index, width, scale);
                let laid = self.doc_laid(editor, block, width, scale);
                let mut clip = canvas.part(gutter as usize, 0, usize::MAX, usize::MAX);
                clip.fill(0.0, width as f32, top, height, theme.background);
                let left = indent - shift;
                let right = left + room + (LEFT + RIGHT) * scale;
                let margin = size(MARGIN, scale);
                let (filled, tall) = (top + margin as i32, height.saturating_sub(2 * margin));
                if lit {
                    let arc = ARC * scale;
                    clip.fill(left, right - arc, filled, tall, theme.hover);
                    clip.round((right - 2.0 * arc, right), filled, tall, arc, theme.hover);
                }
                // Ссылки текста - поверх места блока: щелчок по ним блок не переключает.
                let rect = Rect {
                    left,
                    top,
                    width: right - left,
                    height,
                };
                self.hit(&clip, rect, Target::Doc(index), Role::Button);
                let guide = blend(theme.background, comment, GUIDE_SHARE);
                clip.fill(left, left + GUIDE * scale, filled, tall, guide);
                let spare = (height as f32 - laid.height(scale)).max(0.0) / 2.0;
                let origin = top as f32 + spare + (MARGIN + INSET + HEAD) * scale;
                let x = left + LEFT * scale;
                let ring = size(1.0, scale);
                for &(from, to) in &laid.boxes {
                    let (high, tall) = ((origin + from) as i32, (to - from) as usize);
                    let arc = BOX_ARC * scale;
                    clip.round((x, x + room), high, tall, arc, theme.hair);
                    let inner = (x + ring as f32, x + room - ring as f32);
                    let (high, tall) = (high + ring as i32, tall.saturating_sub(2 * ring));
                    clip.round(inner, high, tall, arc - ring as f32, theme.inset);
                }
                for (from, tall, pieces) in &laid.rows {
                    let row = (origin + from) as i32;
                    for piece in pieces {
                        let at = (x, row, *tall);
                        self.doc_piece(&mut clip, scale, piece, at, (RENDERED, ink), Some(index));
                    }
                }
            }
            // Знак - в колонке знаков реализаций: у строки докблока их нет.
            let room = MARK * scale;
            let color = match lit {
                true => {
                    canvas.round(
                        (column, column + room),
                        top,
                        line,
                        4.0 * scale,
                        theme.active,
                    );

                    theme.text
                }
                false => theme.dim,
            };
            let icon = if rendered { Icon::Code } else { Icon::Book };
            let x = column + (room - Size::S12.width(scale)) / 2.0;
            let y = Size::S12.top(top, line, scale);
            self.icons
                .draw(canvas, scale, icon, Size::S12, (x, y), color);
            let rect = Rect {
                left: column,
                top,
                width: room,
                height: line,
            };
            self.hit(canvas, rect, Target::Doc(index), Role::Button);
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::draw::base::{lang::info::Look, tests};

    const SOURCE: &str =
        "<?php\nclass A {\n    /**\n     * x\n     * y\n     */\n    function a() {}\n}\n";

    fn block(text: &str) -> DocBlock {
        DocBlock {
            head: 2,
            last: 5,
            text: text.to_owned(),
        }
    }

    /// Правый край куска `piece` в строке.
    fn right(painter: &mut Painter, piece: &Piece) -> f32 {
        piece.x + painter.measure(piece.face, piece.text.trim_end(), 1.0)
    }

    #[test]
    fn tag_sections_are_a_column_and_pre_is_a_code_box() {
        let editor = tests::editor("tags.php", SOURCE);
        let mut painter = Painter::new();
        let text = "Описание.\n\n```\nif (a < b) {}\n```\n\n| | |\n|-|-|\n\
                    | Параметры: | `int $a` \u{2013} первый |\n|  | `string $b` |\n\
                    | Возвращает: | `bool` |";
        let laid = painter.doc_laid(&editor, &block(text), 1000, 1.0);
        let texts = |row: &(f32, usize, Vec<Piece>)| -> Vec<String> {
            row.2
                .iter()
                .map(|piece| piece.text.trim().to_owned())
                .collect()
        };
        assert_eq!(texts(&laid.rows[0]), ["Описание."]);
        // Блок кода: строка моноширинно в рамке с полями, текст как есть.
        assert_eq!(laid.boxes.len(), 1);
        let code = &laid.rows[1];
        assert!(code.2.iter().all(|piece| piece.look == Look::Block));
        assert_eq!(code.2[0].x, RENDERED.block);
        assert_eq!(code.0, laid.boxes[0].0 + BOX);
        assert_eq!(texts(code).concat(), "if(a<b){}");
        let space = painter.measure(Face::DocCode, "if ", 1.0);
        assert_eq!(code.2[1].x, RENDERED.block + space);
        // Секции: названия у левого края, содержимое - одной колонкой правее самого широкого.
        let (params, more, result) = (&laid.rows[2].2, &laid.rows[3].2, &laid.rows[4].2);
        assert_eq!(params[0].text.trim(), "Параметры:");
        assert_eq!(params[0].x, 0.0);
        let column = params[1].x;
        assert_eq!(more[0].x, column);
        assert_eq!(result[1].x, column);
        let widest = right(&mut painter, &params[0]).max(right(&mut painter, &result[0]));
        assert_eq!(column, widest + RENDERED.cell);
        // Продолжение секции - вплотную, следующая секция - через абзац.
        let step = Face::Doc.line(1.0) as f32;
        assert_eq!(laid.rows[3].0, laid.rows[2].0 + step);
        assert_eq!(laid.rows[4].0, laid.rows[3].0 + step + PARAGRAPH);
    }
}
