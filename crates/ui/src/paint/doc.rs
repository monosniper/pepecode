//! Докблок, показанный оформленным вместо исходного текста: раскладка по ширине области и
//! отрисовка в рядах высокой строки (`Command::Tall`), знак переключения у номера строки.

use super::{
    Face, Painter, Rect,
    info::Piece,
    kit::{Canvas, Icon, Role, Size, Target, blend},
    line_height, size,
    text::{MARK, TEXT_PAD, digits, gutter_width, seek},
};
use pepe_core::Editor;

/// Докблок файла: первая и последняя строка и его разметка Markdown.
#[derive(Clone, Debug, PartialEq)]
pub struct DocBlock {
    pub head: usize,
    pub last: usize,
    pub text: String,
}

/// Поля подложки при масштабе 1: сверху и снизу, слева и справа; зазор между подложками
/// соседних блоков и отступ от правого края области.
const PAD: (f32, f32) = (4.0, 10.0);
const GAP: f32 = 2.0;
const RIGHT: f32 = 8.0;
/// Наименьшая ширина текста блока.
const NARROW: f32 = 160.0;

impl Painter {
    /// Отступ строки `head` от начала текста в пикселях и ширина текста блока в области
    /// шириной `width`.
    fn doc_span(&mut self, editor: &Editor, head: usize, width: usize, scale: f32) -> (f32, f32) {
        let cell = self.cell_width(scale);
        let gutter = gutter_width(digits(editor), scale, cell);
        let line = editor
            .buffer()
            .line(head, 0..editor.buffer().line_len(head));
        let lead = &line[..line.len() - line.trim_start().len()];
        let (_, cells) = seek([lead].into_iter(), usize::MAX);
        let indent = cells as f32 * cell;
        let room = width as f32 - gutter - indent - (RIGHT + 2.0 * PAD.1) * scale;

        (indent, room.max(NARROW * scale))
    }

    /// Строки разложенного блока `block` без пустых в конце.
    fn doc_lines(
        &mut self,
        editor: &Editor,
        block: &DocBlock,
        width: usize,
        scale: f32,
    ) -> Vec<Vec<Piece>> {
        let (_, room) = self.doc_span(editor, block.head, width, scale);
        let mut lines = self.lay_doc(&block.text, room, scale);
        while lines.last().is_some_and(Vec::is_empty) {
            lines.pop();
        }

        lines
    }

    /// Сколько рядов редактора `editor` в области шириной `width` занимает оформленный блок
    /// `block`: не меньше двух, чтобы его было видно отдельным от строк кода.
    pub fn doc_rows(
        &mut self,
        editor: &Editor,
        block: &DocBlock,
        width: usize,
        scale: f32,
    ) -> usize {
        let lines = self.doc_lines(editor, block, width, scale).len();
        let height = lines * Face::Body.line(scale) + 2 * size(PAD.0, scale);

        height.div_ceil(line_height(scale)).max(2)
    }

    /// Знаки докблоков `docs` у строк `shown` (номер и верх ряда) и оформленные блоки поверх
    /// их рядов: подложка с отступом строки, текст по разметке. Знак у исходного блока - книга,
    /// у оформленного - код; место знака и весь оформленный блок в карте - `Target::Doc`.
    pub(super) fn docs(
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
        for &(index, top) in shown {
            let Ok(at) = docs.binary_search_by_key(&index, |block| block.head) else {
                continue;
            };
            let block = &docs[at];
            // Тот же признак, по которому строки текста уступают блоку место.
            let rendered = editor.rows_of(index) > 1;
            let lit = self.hover == Target::Doc(index);
            let column = gutter - (MARK + super::text::GIT + super::text::FOLD + TEXT_PAD) * scale;
            if rendered {
                let rows = editor.rows_of(index);
                let height = rows * line;
                let background = match index == editor.cursor().line {
                    true => theme.current,
                    false => theme.background,
                };
                canvas.fill(
                    0.0,
                    gutter,
                    top + line as i32,
                    height - line,
                    theme.background,
                );
                let (indent, room) = self.doc_span(editor, index, width, scale);
                let lines = self.doc_lines(editor, block, width, scale);
                let mut clip = canvas.part(gutter as usize, 0, usize::MAX, usize::MAX);
                let left = indent - shift;
                let right = left + room + 2.0 * PAD.1 * scale;
                clip.fill(0.0, width as f32, top, height, background);
                let fill = match lit {
                    true => blend(theme.inset, theme.text, super::FILL_SELECTED),
                    false => theme.inset,
                };
                let gap = size(GAP, scale);
                let plate = (top + gap as i32, height - 2 * gap);
                clip.round((left, right), plate.0, plate.1, 4.0 * scale, fill);
                let body = Face::Body.line(scale);
                let x = left + PAD.1 * scale;
                for (place, pieces) in lines.iter().enumerate() {
                    let row = top + size(PAD.0, scale) as i32 + (place * body) as i32;
                    for piece in pieces {
                        self.doc_piece(&mut clip, scale, piece, (x, row), false);
                    }
                }
                let rect = Rect {
                    left: gutter + left,
                    top,
                    width: right - left,
                    height,
                };
                self.hit(canvas, rect, Target::Doc(index), Role::Button);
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
    use std::sync::Arc;

    use pepe_core::Command;

    use super::*;
    use crate::paint::{Decor, tests};

    const SOURCE: &str =
        "<?php\nclass A {\n    /**\n     * x\n     * y\n     */\n    function a() {}\n}\n";

    fn block(text: &str) -> DocBlock {
        DocBlock {
            head: 2,
            last: 5,
            text: text.to_owned(),
        }
    }

    #[test]
    fn rows_grow_as_the_width_shrinks() {
        let editor = tests::editor("rows.php", SOURCE);
        let mut painter = Painter::new();
        let words = "слово ".repeat(60);
        let long = block(&format!(
            "{words}\n\n**Параметры**\n\n- **$a** `int` первый"
        ));
        let wide = painter.doc_rows(&editor, &long, 2000, 1.0);
        let narrow = painter.doc_rows(&editor, &long, 500, 1.0);
        assert!(narrow > wide, "{narrow} {wide}");
        // Высота покрывает все строки текста с полями, и не меньше двух рядов.
        let lines = painter.doc_lines(&editor, &long, 500, 1.0).len();
        let needed = lines * Face::Body.line(1.0) + 2 * size(PAD.0, 1.0);
        assert!(narrow * line_height(1.0) >= needed);
        assert_eq!(painter.doc_rows(&editor, &block("Коротко."), 2000, 1.0), 2);
    }

    #[test]
    fn rendered_block_and_its_sign_toggle_while_lines_below_follow_it() {
        let mut editor = tests::editor("drawn.php", SOURCE);
        let mut painter = Painter::new();
        let doc = block("Описание блока.");
        let rows = painter.doc_rows(&editor, &doc, 600, 1.0);
        editor.apply(Command::Tall {
            head: 2,
            last: 5,
            rows,
        });
        let decor = Decor {
            docs: Arc::new(vec![doc]),
            ..Decor::default()
        };
        let (width, height) = (600, 300);
        let mut pixels = vec![0; width * height];
        let mut canvas = tests::whole(&mut pixels, width);
        painter.pane(&mut canvas, 1.0, (Some(&editor), &decor, None, None), false);
        let line = line_height(1.0) as f64;
        let gutter = f64::from(painter.laid_gutter());
        let cell = f64::from(painter.cell_width(1.0));
        let at = |x, y| painter.hits().at((x, y)).map(|hit| hit.target);
        // Блок - во всех своих рядах, знак - у номера первой строки.
        let inside = gutter + 8.0 * cell;
        assert_eq!(at(inside, line * 2.5), Some(Target::Doc(2)));
        assert_eq!(
            at(inside, line * (2.0 + rows as f64 - 0.5)),
            Some(Target::Doc(2))
        );
        // Середина колонки знаков реализаций: 46 до текста, ширина 18.
        let sign = gutter - 37.0;
        assert_eq!(at(sign, line * 2.5), Some(Target::Doc(2)));
        // Под блоком - строка после него.
        let below = line * (2.0 + rows as f64 + 0.5);
        assert_eq!(at(inside, below), Some(Target::Text));
        let cursor = painter.locate(inside, below, height, 1.0, &editor);
        assert_eq!(cursor.map(|cursor| cursor.line), Some(6));
        // Исходный блок: знак остаётся, текст - строки кода.
        editor.apply(Command::Fold(2, 5));
        painter.pane(
            &mut tests::whole(&mut pixels, width),
            1.0,
            (Some(&editor), &decor, None, None),
            false,
        );
        let at = |x, y| painter.hits().at((x, y)).map(|hit| hit.target);
        assert_eq!(at(sign, line * 2.5), Some(Target::Doc(2)));
        assert_eq!(at(inside, line * 3.5), Some(Target::Text));
    }
}
