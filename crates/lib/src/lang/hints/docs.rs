//! Докблоки текста с их разметкой для показа оформленными.

use pepe_core::Snapshot;

use crate::{base, lang::hints::docblock};

/// Докблоки текста `text` с их разметкой.
pub fn blocks(text: &Snapshot) -> Vec<base::DocBlock> {
    let lines: Vec<String> = (0..text.line_count())
        .map(|index| text.line(index))
        .collect();
    let found = docblock::find(lines.iter());

    (found.into_iter())
        .map(|(head, last)| base::DocBlock {
            head,
            last,
            text: docblock::markdown(lines[head..=last].iter().map(String::as_str)),
        })
        .collect()
}
