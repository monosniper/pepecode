//! Замечания, токены и структура текста от серверов; их места сдвигаются за правками.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Snapshot, TextChange};
use pepe_lib::{
    diag::Problem,
    lang::{
        semantic_tokens::Token,
        syntax::edit_tracking::{moved_span, shift_token},
    },
};
use pepe_ui::draw::TextDecorations;

use super::view::{Outline, OutlineView, Problems, ProblemsView, ServerProblems};
use crate::{
    exec::{ComputeView, TrackingReader, work::SubscriptionId},
    texts::view::{Decorations, JournalView, TextView},
};

/// Замечания серверов к файлу и открытый текст, к которому относятся их места.
#[derive(Default)]
pub(super) struct FileProblems(Vec<(SubscriptionId, ProblemsAtRevision)>, Option<Snapshot>);

struct ProblemsAtRevision {
    /// Ревизия текста, к которому относятся места; `None` - файл на диске, сервер читал его сам.
    revision: Option<u64>,
    problems: ServerProblems,
}

impl FileProblems {
    /// Заменяет прежние замечания сервера `server` новыми.
    pub(super) fn replace_problems(
        &mut self,
        server: SubscriptionId,
        revision: Option<u64>,
        problems: Vec<Problem>,
    ) {
        self.remove_problems(server);
        if !problems.is_empty() {
            let numbered = problems.iter().enumerate();
            let ranges = numbered
                .map(|(index, problem)| (problem.start, problem.end, index))
                .collect();
            let problems = problems.into();
            let server_problems = ServerProblems { ranges, problems };
            self.0.push((
                server,
                ProblemsAtRevision {
                    revision,
                    problems: server_problems,
                },
            ));
        }
    }

    pub(super) fn remove_problems(&mut self, server: SubscriptionId) {
        self.0.retain(|(id, _)| *id != server);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn has_server(&self, server: SubscriptionId) -> bool {
        self.0.iter().any(|(id, _)| *id == server)
    }

    pub(super) fn is_outdated(&self, revision: u64) -> bool {
        self.1.as_ref().map(Snapshot::revision) != Some(revision)
            || self
                .0
                .iter()
                .any(|(_, server)| server.revision != Some(revision))
    }

    /// Сдвигает места к тексту `text`. Замечание, чьё начало заменено, убирается; если журнал
    /// правок не помнит, убираются все, и новые пришлёт сервер.
    pub(super) fn follow(&mut self, text: &TextView, journal: Option<&JournalView>) {
        self.1 = Some(text.snapshot.clone());
        for (_, server) in &mut self.0 {
            let Some(old_revision) = server.revision.replace(text.revision()) else {
                continue;
            };
            if old_revision == text.revision() {
                continue;
            }
            let ranges = &mut server.problems.ranges;
            let Some(edits) = journal.and_then(|journal| journal.changes_since(old_revision))
            else {
                ranges.clear();
                continue;
            };
            ranges.retain_mut(|(start, end, _)| {
                let span = moved_span((*start, *end), &edits, |spot| spot.utf16);
                if let Some(span) = span {
                    (*start, *end) = span;
                }

                span.is_some()
            });
        }
    }
}

impl ComputeView<Problems> for FileProblems {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> ProblemsView {
        ProblemsView {
            server_problems: self.0.iter().map(|(_, it)| it.problems.clone()).collect(),
            text: self.1.clone(),
        }
    }
}

/// Токены текста `revision`, в котором `line_count` строк.
pub(super) struct Tokens {
    pub(super) revision: u64,
    line_count: usize,
    tokens: Arc<[Token]>,
}

impl Tokens {
    pub(super) fn new(revision: u64, text: &TextView, tokens: Arc<[Token]>) -> Self {
        Tokens {
            revision,
            line_count: text.snapshot.line_count(),
            tokens,
        }
    }

    /// Сдвигает места к тексту `text` и возвращает, годятся ли ещё токены. Если журнал правок не
    /// помнит, они годятся, только когда число строк прежнее.
    pub(super) fn try_follow(&mut self, text: &TextView, journal: Option<&JournalView>) -> bool {
        let line_count = text.snapshot.line_count();
        let edits = journal.and_then(|journal| journal.changes_since(self.revision));
        self.revision = text.revision();
        let is_usable = edits.is_some() || line_count == self.line_count;
        self.line_count = line_count;
        let shift = |tokens: Vec<Token>, change: &TextChange| {
            let tokens = tokens.into_iter();

            tokens
                .filter_map(|token| shift_token(token, change))
                .collect()
        };
        if let Some(edits) = edits.filter(|edits| !edits.is_empty()) {
            self.tokens = edits.iter().fold(self.tokens.to_vec(), shift).into();
        }

        is_usable
    }
}

impl ComputeView<Decorations> for Tokens {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        TextDecorations {
            tokens: Some(self.tokens.clone()),
            ..TextDecorations::default()
        }
    }
}

pub(super) struct OutlineState(pub(super) OutlineView);

impl ComputeView<Outline> for OutlineState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> OutlineView {
        self.0.clone()
    }
}
