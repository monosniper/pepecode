//! Докблок, показанный оформленным вместо исходного текста: раскладка по ширине области и
//! отрисовка в рядах высокой строки (`Command::Tall`), знак переключения у номера строки.

use crate::draw::base::{
    Face,
    editor::text::{digits, gutter_width, seek},
    lang::info::{InfoStyle, Piece, Setter},
};
use crate::markdown::Kind;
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
