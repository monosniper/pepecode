//! Собирает докблоки текста с разметкой, по которой редактор показывает их оформленными.

use pepe_core::Snapshot;
use pepe_ui::draw::DocBlock;

use crate::lang::docblock;

pub fn blocks(text: &Snapshot) -> Vec<DocBlock> {
    let ranges = docblock::find(text.lines());

    (ranges.into_iter())
        .map(|(first, last)| {
            let lines: Vec<String> = (first..=last).map(|index| text.line(index)).collect();

            DocBlock {
                head: first,
                last,
                text: docblock::markdown(lines.iter().map(String::as_str)),
            }
        })
        .collect()
}
