//! Собирает докблоки текста с разметкой, по которой редактор показывает их оформленными.

use pepe_core::Snapshot;
use pepe_ui::draw::DocBlock;

use crate::lang::docblock;

pub fn blocks(text: &Snapshot) -> Vec<DocBlock> {
    let lines: Vec<String> = (0..text.line_count())
        .map(|index| text.line(index))
        .collect();
    let ranges = docblock::find(lines.iter());

    (ranges.into_iter())
        .map(|(first, last)| DocBlock {
            head: first,
            last,
            text: docblock::markdown(lines[first..=last].iter().map(String::as_str)),
        })
        .collect()
}
