//! Куда после правки текста попали блоки кода и таблицы документа.

use super::{Block, BlockKind, table_len};

/// Блок документа или таблица целиком: номер первого блока и сами блоки.
type Part<'a> = (usize, &'a [Block]);

fn parts(blocks: &[Block]) -> Vec<Part<'_>> {
    let (mut parts, mut index) = (Vec::new(), 0);
    while index < blocks.len() {
        let len = table_len(&blocks[index..]).max(1);
        parts.push((index, &blocks[index..index + len]));
        index += len;
    }

    parts
}

/// Одно ли это место документа до и после правки: оба - код или оба - таблицы, и общие начало и
/// конец занимают не меньше половины более короткого текста.
fn is_edited(old: &[Block], new: &[Block]) -> bool {
    let is_same_kind = matches!(
        (&old[0].kind, &new[0].kind),
        (BlockKind::Code, BlockKind::Code) | (BlockKind::Row(_), BlockKind::Row(_))
    );
    if !is_same_kind {
        return false;
    }
    let text_of = |blocks: &[Block]| -> String {
        (blocks.iter().flat_map(|block| &block.runs))
            .map(|run| run.text.as_str())
            .collect()
    };
    let (old_text, new_text) = (text_of(old), text_of(new));
    let shorter_len = old_text.len().min(new_text.len());
    let prefix_len = common_len(old_text.bytes(), new_text.bytes());
    let suffix_len = common_len(old_text.bytes().rev(), new_text.bytes().rev());

    2 * (prefix_len + suffix_len).min(shorter_len) >= shorter_len
}

fn common_len<T: PartialEq>(one: impl Iterator<Item = T>, other: impl Iterator<Item = T>) -> usize {
    one.zip(other)
        .take_while(|(one, other)| one == other)
        .count()
}

/// Номера первых блоков кода и таблиц, которые есть и в документе `old`, и в документе `new`,
/// полученном его правкой: прежний и новый. Исчезнувших и заменённых другими здесь нет.
pub fn moved_blocks(old: &[Block], new: &[Block]) -> Vec<(usize, usize)> {
    let (old_parts, new_parts) = (parts(old), parts(new));
    let same_start = common_len(
        old_parts.iter().map(|part| part.1),
        new_parts.iter().map(|part| part.1),
    );
    let (old_rest, new_rest) = (&old_parts[same_start..], &new_parts[same_start..]);
    let same_end = common_len(
        old_rest.iter().rev().map(|part| part.1),
        new_rest.iter().rev().map(|part| part.1),
    );
    let (old_edited, old_end) = old_rest.split_at(old_rest.len() - same_end);
    let (new_edited, new_end) = new_rest.split_at(new_rest.len() - same_end);
    let mut candidates = new_edited.iter();
    let edited = old_edited.iter().filter_map(|old_part| {
        let mut rest = candidates.clone();
        let new_part = rest.find(|new_part| is_edited(old_part.1, new_part.1))?;
        candidates = rest;

        Some((old_part, new_part))
    });

    (old_parts.iter().zip(&new_parts).take(same_start))
        .chain(edited)
        .chain(old_end.iter().zip(new_end))
        .map(|(old_part, new_part)| (old_part.0, new_part.0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::blocks;

    /// Номер, под которым блок `index` документа `old` стоит в `new`.
    fn new_index_of(old: &str, new: &str, index: usize) -> Option<usize> {
        let moved_blocks = moved_blocks(&blocks(old), &blocks(new));

        (moved_blocks.iter())
            .find(|(old_index, _)| *old_index == index)
            .map(|(_, new_index)| *new_index)
    }

    #[test]
    fn code_and_tables_are_found_after_an_edit() {
        let code = "```\nfirst line\n```\n";
        let other = "```\nsomething else\n```\n";
        let table = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let old = format!("до\n\n{code}\n{table}\nпосле\n");
        let text_with_prefix = format!("новый\n\nдо\n\n{code}\n{table}\nпосле\n");
        assert_eq!(
            (
                new_index_of(&old, &text_with_prefix, 1),
                new_index_of(&old, &text_with_prefix, 2)
            ),
            (Some(2), Some(3))
        );
        // Удалённый блок не становится соседним.
        let without_code = format!("до\n\n{table}\nпосле\n");
        assert_eq!(new_index_of(&old, &without_code, 1), None);
        assert_eq!(new_index_of(&old, &without_code, 2), Some(1));
        // Правка самого блока его сохраняет, замена другим - нет.
        assert_eq!(
            new_index_of(&old, &old.replace("first", "fi rst"), 1),
            Some(1)
        );
        assert_eq!(new_index_of(&old, &old.replace(code, other), 1), None);
        let taller = old.replace("| 1 | 2 |\n", "| 1 | 2 |\n| 3 | 4 |\n");
        assert_eq!(new_index_of(&old, &taller, 2), Some(2));
        // Новый блок перед правленым не занимает его место.
        let text_with_both =
            old.replace(code, &format!("{other}\n{}", code.replace("line", "row")));
        assert_eq!(new_index_of(&old, &text_with_both, 1), Some(2));
    }
}
