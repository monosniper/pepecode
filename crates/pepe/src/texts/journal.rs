//! Журнал последних правок текста. Полные куски журнала общие с опубликованной копией, поэтому при
//! публикации копируется только последний, неполный.

use std::{collections::VecDeque, sync::Arc};

use pepe_core::TextChange;

const CHUNK_SIZE: usize = 64;
/// Сколько кусков помнит журнал. Правок в них столько же, сколько помнит буфер.
const MAX_CHUNKS: usize = 64;

#[derive(Clone, Debug, Default)]
pub(super) struct EditJournal {
    full: VecDeque<Arc<[TextChange]>>,
    last: Vec<TextChange>,
    revision: u64,
}

impl PartialEq for EditJournal {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
    }
}

impl EditJournal {
    pub(super) fn new(revision: u64) -> Self {
        EditJournal {
            revision,
            ..Self::default()
        }
    }

    /// Добавляет правки `changes`, которые привели к тексту `revision`.
    pub(super) fn push(&mut self, changes: impl Iterator<Item = TextChange>, revision: u64) {
        for change in changes {
            self.last.push(change);
            if self.last.len() == CHUNK_SIZE {
                self.full.push_back(self.last.drain(..).collect());
            }
        }
        while self.full.len() > MAX_CHUNKS {
            self.full.pop_front();
        }
        self.revision = revision;
    }

    #[cfg(test)]
    pub(super) fn remembered(&self) -> usize {
        self.full.len() * CHUNK_SIZE + self.last.len()
    }

    /// Правки от текста `revision` до нынешнего; `None` - журнал эту ревизию не помнит.
    pub(super) fn changes_since(&self, revision: u64) -> Option<Vec<TextChange>> {
        if revision == self.revision {
            return Some(Vec::new());
        }
        let mut changes: Vec<TextChange> = Vec::new();
        let chunks = self.full.iter().map(|chunk| &**chunk).chain([&*self.last]);
        for change in chunks.rev().flat_map(|chunk| chunk.iter().rev()) {
            changes.push(*change);
            if change.from == revision {
                changes.reverse();

                return Some(changes);
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_core::EditPoint;

    #[test]
    fn journal_remembers_the_tail_and_forgets_the_oldest() {
        let point = EditPoint {
            line: 0,
            byte: 0,
            utf16: 0,
            chars: 0,
        };
        let mut journal = EditJournal::new(0);
        for from in 0..10_000 {
            let change = TextChange {
                from,
                start: point,
                old_end: point,
                new_end: point,
            };
            journal.push([change].into_iter(), from + 1);
        }
        assert_eq!(journal.changes_since(10_000).map(|it| it.len()), Some(0));
        let changes = journal.changes_since(9_900).unwrap();
        assert_eq!(
            (changes.len(), changes[0].from, changes[99].from),
            (100, 9_900, 9_999)
        );
        assert!(journal.changes_since(10).is_none());
    }
}
