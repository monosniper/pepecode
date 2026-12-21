//! Сказанное серверами о тексте: замечания, токены, строение; места едут за правками.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Snapshot, TextChange};
use pepe_lib::{
    diag::Problem,
    lang::{
        semantic_tokens::Token,
        syntax::follow::{moved_span, shift_token},
    },
};
use pepe_ui::draw::TextDecorations;

use super::view::{Noted, Outline, OutlineView, Problems, ProblemsView};
use crate::{
    exec::{ComputeView, TrackingReader, work::SubscriptionId},
    texts::view::{Decorations, JournalView, TextView},
};

/// Замечания серверов к файлу и открытый текст, к которому их места.
#[derive(Default)]
pub(super) struct Held(Vec<(SubscriptionId, Remarks)>, Option<Snapshot>);

struct Remarks {
    /// К какому тексту места; `None` - к файлу на диске, который сервер читал сам.
    revision: Option<u64>,
    noted: Noted,
}

impl Held {
    /// Замечания сервера `from` вместо его прежних; `false` - замечаний у файла нет.
    pub(super) fn said(
        &mut self,
        from: SubscriptionId,
        revision: Option<u64>,
        all: Vec<Problem>,
    ) -> bool {
        self.forget(from);
        if !all.is_empty() {
            let spots = all.iter().enumerate();
            let spots = spots.map(|(at, it)| (it.start, it.end, at)).collect();
            let all = all.into();
            let noted = Noted { spots, all };
            self.0.push((from, Remarks { revision, noted }));
        }

        !self.0.is_empty()
    }

    /// Замечания сервера `from` забыты; `false` - других нет.
    pub(super) fn forget(&mut self, from: SubscriptionId) -> bool {
        self.0.retain(|(server, _)| *server != from);

        !self.0.is_empty()
    }

    pub(super) fn from(&self, server: SubscriptionId) -> bool {
        self.0.iter().any(|(from, _)| *from == server)
    }

    pub(super) fn behind(&self, revision: u64) -> bool {
        self.1.as_ref().map(Snapshot::revision) != Some(revision)
            || self.0.iter().any(|(_, it)| it.revision != Some(revision))
    }

    /// Места - к тексту `text`; начало заменено - замечания нет, журнал правок не помнит - ждут
    /// свежих.
    pub(super) fn follow(&mut self, text: &TextView, journal: Option<&JournalView>) {
        self.1 = Some(text.snapshot.clone());
        for (_, remarks) in &mut self.0 {
            let Some(from) = remarks.revision.replace(text.revision()) else {
                continue;
            };
            if from == text.revision() {
                continue;
            }
            let spots = &mut remarks.noted.spots;
            let Some(moves) = journal.and_then(|journal| journal.since(from)) else {
                spots.clear();
                continue;
            };
            spots.retain_mut(|(start, end, _)| {
                let span = moved_span((*start, *end), &moves, |spot| spot.utf16);
                if let Some(span) = span {
                    (*start, *end) = span;
                }

                span.is_some()
            });
        }
    }
}

impl ComputeView<Problems> for Held {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> ProblemsView {
        ProblemsView {
            noted: self.0.iter().map(|(_, it)| it.noted.clone()).collect(),
            text: self.1.clone(),
        }
    }
}

/// Токены текста `revision` в `lines` строк.
pub(super) struct Tokens {
    pub(super) revision: u64,
    lines: usize,
    list: Arc<[Token]>,
}

impl Tokens {
    pub(super) fn new(revision: u64, text: &TextView, list: Arc<[Token]>) -> Self {
        Tokens {
            revision,
            lines: text.snapshot.line_count(),
            list,
        }
    }

    /// Места - к тексту `text`; журнал правок не помнит - токены годятся, если строк столько же.
    pub(super) fn follow(&mut self, text: &TextView, journal: Option<&JournalView>) -> bool {
        let lines = text.snapshot.line_count();
        let moves = journal.and_then(|journal| journal.since(self.revision));
        self.revision = text.revision();
        let kept = moves.is_some() || lines == self.lines;
        self.lines = lines;
        let shift = |tokens: Vec<Token>, change: &TextChange| {
            let kept = tokens.into_iter();

            kept.filter_map(|token| shift_token(token, change))
                .collect()
        };
        if let Some(moves) = moves.filter(|moves| !moves.is_empty()) {
            self.list = moves.iter().fold(self.list.to_vec(), shift).into();
        }

        kept
    }
}

impl ComputeView<Decorations> for Tokens {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        TextDecorations {
            tokens: Some(self.list.clone()),
            ..TextDecorations::default()
        }
    }
}

pub(super) struct Shape(pub(super) OutlineView);

impl ComputeView<Outline> for Shape {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> OutlineView {
        self.0.clone()
    }
}
