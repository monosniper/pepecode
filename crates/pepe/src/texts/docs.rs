//! Докблоки текста: оформленный блок - высокая строка свёртки в столько рядов, сколько занимает
//! его отрисовка при ширине области текста; щелчок, пункт меню и правка внутри меняют вид.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Command, Editor};
use pepe_ui::draw::{DocBlock, docblock};

use super::{Texts, msg::DocblockChange, open::ScrollMode};
use crate::exec::Cx;

/// Показан ли блок оформленным.
pub(super) fn rendered(editor: &Editor, block: &DocBlock) -> bool {
    (editor.folds())
        .iter()
        .any(|fold| (fold.head, fold.last) == (block.head, block.last) && fold.rows > 1)
}

impl Texts {
    /// Докблоки `blocks` текста `revision`: разложить оформленные (после открытия - все, кроме
    /// блока под курсором), переключить блок, все - исходным текстом или оформленными.
    pub(super) fn update_docblocks(
        &mut self,
        (path, revision): (PathBuf, u64),
        blocks: Arc<Vec<DocBlock>>,
        shape: DocblockChange,
        cx: &mut Cx<Self>,
    ) {
        let open = self.open.get(&path);
        let Some(editor) = open
            .map(|it| it.editor())
            .filter(|it| it.buffer().revision() == revision)
        else {
            return;
        };
        let position = editor.caret_position().line;
        let outside = |block: &&DocBlock| !(block.head + 1..=block.last).contains(&position);
        match shape {
            DocblockChange::Render { start } => {
                let tall: Vec<DocBlock> = (blocks.iter())
                    .filter(|block| start && outside(block) || rendered(editor, block))
                    .cloned()
                    .collect();
                match blocks.is_empty() {
                    true => _ = self.raw_docblocks.remove(&path),
                    false => _ = self.raw_docblocks.entry(path.clone()).or_insert(false),
                }
                self.show_rendered(&path, &tall, cx);
            }
            DocblockChange::Toggle(head) => {
                let Some(block) = blocks.iter().find(|block| block.head == head) else {
                    return;
                };
                let (shown, block) = (rendered(editor, block), block.clone());
                self.raw_docblocks.insert(path.clone(), false);
                match shown {
                    true => {
                        let fold = Command::Fold(block.head, block.last);
                        self.run(&path, fold, ScrollMode::Stay, cx);
                    }
                    false => self.show_rendered(&path, &[block], cx),
                }
            }
            DocblockChange::Raw(raw) => {
                let folds: Vec<Command> = (blocks.iter())
                    .filter(|block| raw && rendered(editor, block))
                    .map(|block| Command::Fold(block.head, block.last))
                    .collect();
                self.raw_docblocks.insert(path.clone(), raw);
                for fold in folds {
                    self.run(&path, fold, ScrollMode::Stay, cx);
                }
            }
        }
    }

    /// Блоки `tall` - оформленными: высота каждого - ряды его отрисовки по ширине области.
    fn show_rendered(&mut self, path: &PathBuf, tall: &[DocBlock], cx: &mut Cx<Self>) {
        let Some(place) = Self::text_rect(path, cx) else {
            return;
        };
        let (width, style, fonts) = (place.area().width, cx.style(), cx.fonts());
        let Some(open) = self.open.get_mut(path, cx) else {
            return;
        };
        for block in tall {
            let rows = docblock::rows(open.editor(), block, width, (style.scale, fonts));
            let (head, last) = (block.head, block.last);
            open.apply(Command::FoldTall { head, last, rows });
        }
    }

    /// Есть ли у текста докблоки и показаны ли они исходным текстом.
    pub(super) fn shows_raw_docblocks(&self, path: &PathBuf) -> Option<bool> {
        self.raw_docblocks.get(path).copied()
    }
}
