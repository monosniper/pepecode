//! Журнал правок: полные куски общие с опубликованным, копируется только последний.

use std::{collections::VecDeque, sync::Arc};

use pepe_core::TextChange;

const CHUNK: usize = 64;
/// Кусков; вместе - столько же правок, сколько помнит буфер.
const CHUNKS: usize = 64;

#[derive(Clone, Debug, Default)]
pub(super) struct Chain {
    full: VecDeque<Arc<[TextChange]>>,
    last: Vec<TextChange>,
    revision: u64,
}

impl PartialEq for Chain {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
    }
}

impl Chain {
    pub(super) fn new(revision: u64) -> Self {
        Chain {
            revision,
            ..Self::default()
        }
    }

    /// Правки `changes` привели к тексту `revision`.
    pub(super) fn push(&mut self, changes: impl Iterator<Item = TextChange>, revision: u64) {
        for change in changes {
            self.last.push(change);
            if self.last.len() == CHUNK {
                self.full.push_back(self.last.drain(..).collect());
            }
        }
        while self.full.len() > CHUNKS {
            self.full.pop_front();
        }
        self.revision = revision;
    }

    /// Сколько правок журнал помнит.
    #[cfg(test)]
    pub(super) fn remembered(&self) -> usize {
        self.full.len() * CHUNK + self.last.len()
    }

    /// Правки от текста `revision` до нынешнего; `None` - журнал эту ревизию не помнит.
    pub(super) fn since(&self, revision: u64) -> Option<Vec<TextChange>> {
        if revision == self.revision {
            return Some(Vec::new());
        }
        let mut found: Vec<TextChange> = Vec::new();
        let chunks = self.full.iter().map(|chunk| &**chunk).chain([&*self.last]);
        for change in chunks.rev().flat_map(|chunk| chunk.iter().rev()) {
            found.push(*change);
            if change.from == revision {
                found.reverse();

                return Some(found);
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_core::Spot;

    #[test]
    fn journal_remembers_the_tail_and_forgets_the_oldest() {
        let spot = Spot {
            line: 0,
            byte: 0,
            utf16: 0,
            chars: 0,
        };
        let mut journal = Chain::new(0);
        for from in 0..10_000 {
            let change = TextChange {
                from,
                start: spot,
                old_end: spot,
                new_end: spot,
            };
            journal.push([change].into_iter(), from + 1);
        }
        assert_eq!(journal.since(10_000).map(|it| it.len()), Some(0));
        let since = journal.since(9_900).unwrap();
        assert_eq!(
            (since.len(), since[0].from, since[99].from),
            (100, 9_900, 9_999)
        );
        assert!(journal.since(10).is_none());
    }
}
