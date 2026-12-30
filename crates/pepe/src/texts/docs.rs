//! Докблоки текста. Оформленный блок - это свёртка, у которой одна высокая строка: она занимает
//! столько рядов, сколько нужно его отрисовке при ширине области текста.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Command, Editor};
use pepe_ui::draw::{DocBlock, docblock};

use super::{Texts, msg::DocblockChange, open::ScrollMode};
use crate::exec::Cx;

/// Показан ли блок оформленным.
pub(super) fn is_rendered(editor: &Editor, block: &DocBlock) -> bool {
    (editor.folds())
        .iter()
        .any(|fold| (fold.head, fold.last) == (block.head, block.last) && fold.rows > 1)
}

impl Texts {
    /// Меняет вид докблоков `blocks`, как просит `change`. Если текст уже не `revision`, ничего не
    /// делает.
    pub(super) fn update_docblocks(
        &mut self,
        (path, revision): (PathBuf, u64),
        blocks: Arc<Vec<DocBlock>>,
        change: DocblockChange,
        cx: &mut Cx<Self>,
    ) {
        let open_text = self.open_texts.get(&path);
        let Some(editor) = open_text
            .map(|it| it.editor())
            .filter(|it| it.buffer().revision() == revision)
        else {
            return;
        };
        let caret_line = editor.caret_position().line;
        let is_outside_caret =
            |block: &&DocBlock| !(block.head + 1..=block.last).contains(&caret_line);
        match change {
            DocblockChange::Render { start } => {
                let old_rows = editor.rows();
                let rendered_blocks: Vec<DocBlock> = (blocks.iter())
                    .filter(|block| start && is_outside_caret(block) || is_rendered(editor, block))
                    .cloned()
                    .collect();
                match blocks.is_empty() {
                    true => _ = self.raw_docblocks.remove(&path),
                    false => _ = self.raw_docblocks.entry(path.clone()).or_insert(false),
                }
                self.show_rendered(&path, &rendered_blocks, cx);
                let visible_size = self.visible_size(&path, cx);
                if let Some(open_text) = self.open_texts.get_mut(&path, cx)
                    && open_text.editor().rows() != old_rows
                {
                    open_text.land_again(visible_size, cx.now);
                }
            }
            DocblockChange::Toggle(head) => {
                let Some(block) = blocks.iter().find(|block| block.head == head) else {
                    return;
                };
                let (was_rendered, block) = (is_rendered(editor, block), block.clone());
                self.raw_docblocks.insert(path.clone(), false);
                match was_rendered {
                    true => {
                        let fold = Command::Fold(block.head, block.last);
                        self.run(&path, fold, ScrollMode::Stay, cx);
                    }
                    false => self.show_rendered(&path, &[block], cx),
                }
            }
            DocblockChange::Raw(is_raw) => {
                let folds: Vec<Command> = (blocks.iter())
                    .filter(|block| is_raw && is_rendered(editor, block))
                    .map(|block| Command::Fold(block.head, block.last))
                    .collect();
                self.raw_docblocks.insert(path.clone(), is_raw);
                for fold in folds {
                    self.run(&path, fold, ScrollMode::Stay, cx);
                }
            }
        }
    }

    /// Показывает блоки оформленными: каждый занимает столько рядов, сколько нужно его отрисовке.
    fn show_rendered(&mut self, path: &PathBuf, blocks: &[DocBlock], cx: &mut Cx<Self>) {
        let Some(rect) = Self::text_rect(path, cx) else {
            return;
        };
        let (width, style, fonts) = (rect.area().width, cx.style(), cx.fonts());
        let Some(open_text) = self.open_texts.get_mut(path, cx) else {
            return;
        };
        for block in blocks {
            let rows = docblock::rows(open_text.editor(), block, width, (style.scale, fonts));
            let (head, last) = (block.head, block.last);
            open_text.apply(Command::FoldTall { head, last, rows });
        }
    }

    /// Есть ли у текста докблоки и показаны ли они исходным текстом.
    pub(super) fn shows_raw_docblocks(&self, path: &PathBuf) -> Option<bool> {
        self.raw_docblocks.get(path).copied()
    }
}
