//! Подсказки в коде: вопрос о видимых строках показанных текстов с запасом в страницу, ответ на
//! него; до нового ответа подсказки сдвигаются за правками.

use std::{
    collections::BTreeSet,
    ops::Range,
    path::{Path, PathBuf},
};

use pepe_core::{Inlay, TextPosition};
use pepe_lib::{hints::inlays::inlay, lang::syntax::edit_tracking::position_after_edit};

use super::{Hints, msg::HintsMsg, view::InlayHintsView};
use crate::{
    config::view::{InlaySetting, Language, Languages, ToolCommands},
    exec::{Cx, Reply, work::RequestSlot},
    panes::view::ShownFiles,
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::view::{Journal, Text, Viewport},
};

/// Подсказки текста и номер текста их мест.
pub(super) struct InlayState {
    revision: u64,
    list: Vec<Inlay>,
}

/// О каких строках какого текста спрошено и ждёт ли вопрос ответа.
#[derive(Default)]
pub(super) struct InlayRequest {
    requested_lines: Option<(u64, Range<usize>)>,
    is_pending: bool,
}

impl InlayState {
    pub(super) fn view(&self) -> InlayHintsView {
        InlayHintsView {
            revision: self.revision,
            list: self.list.as_slice().into(),
        }
    }
}

fn slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("inlays", path)
}

/// Видимые строки текста.
fn visible_lines(cx: &Cx<Hints>, path: &PathBuf) -> Option<Range<usize>> {
    let rows = &cx.read::<Viewport>(path)?.rows;
    let (first, last) = (rows.first()?, rows.last()?);

    Some(first.line..last.line + 1)
}

impl Hints {
    /// Подсказки в коде включены: о видимых строках показанных текстов с запасом в страницу, если
    /// о них для нынешнего текста не спрошено и вопрос о файле не ждёт ответа, - вопрос серверам.
    pub(super) fn ask_inlays(&mut self, cx: &mut Cx<Self>) {
        if !cx.read::<InlaySetting>(&()).is_some_and(|on| *on) {
            return;
        }
        let shown = cx.read::<ShownFiles>(&()).map(|shown| shown.shown.clone());
        for path in shown.into_iter().flatten().flatten() {
            let Some(text) = cx.read::<Text>(&path).filter(|text| text.supported) else {
                continue;
            };
            let Some(language) = text.parsed_as() else {
                continue;
            };
            let (revision, count) = (text.revision(), text.snapshot.line_count());
            let Some(lines) = visible_lines(cx, &path) else {
                continue;
            };
            if self.languages_without_server.contains(&language) {
                continue;
            }
            let covered = |(at, asked): &(u64, Range<usize>)| {
                *at == revision && asked.start <= lines.start && lines.end <= asked.end
            };
            let asking = self.inlay_requests.entry(path.clone()).or_default();
            if asking.is_pending || asking.requested_lines.as_ref().is_some_and(covered) {
                continue;
            }
            let page = lines.len().max(1);
            let lines = lines.start.saturating_sub(page)..(lines.end + page).min(count);
            let question = ServerQuestion {
                path: path.clone(),
                revision,
                kind: QuestionKind::Inlays(lines.clone()),
            };
            (asking.is_pending, asking.requested_lines) = (true, Some((revision, lines.clone())));
            let asked = (path.clone(), lines, language);
            cx.ask::<Servers>(question, slot(&path), move |answer| {
                HintsMsg::InlaysAnswered(asked.clone(), answer)
            });
        }
    }

    /// Ответ о подсказках строк `lines`: о нынешнем тексте - его подсказки сменяют прежние в этих
    /// строках; о прежнем - вопрос заново.
    pub(super) fn inlays_answered(
        &mut self,
        (path, lines, language): (PathBuf, Range<usize>, Language),
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(told) = reply else {
            return;
        };
        let Some(asking) = self.inlay_requests.get_mut(&path) else {
            return;
        };
        asking.is_pending = false;
        let said = match told {
            ServerResponse::Cached(said) | ServerResponse::Fresh(said) => said,
            ServerResponse::Refused(NoAnswerReason::NoServer) => {
                self.languages_without_server.insert(language);

                return;
            }
            ServerResponse::Refused(
                NoAnswerReason::NotReady | NoAnswerReason::Stale | NoAnswerReason::Died,
            ) => {
                asking.requested_lines = None;

                return;
            }
            ServerResponse::Refused(_) => return,
        };
        let ServerAnswer::Inlays(hints) = &*said.found else {
            return;
        };
        let text = cx
            .read::<Text>(&path)
            .filter(|text| text.revision() == said.revision);
        let Some(text) = text else {
            asking.requested_lines = None;

            return self.ask_inlays(cx);
        };
        let (revision, snapshot) = (text.revision(), text.snapshot.clone());
        let fresh = (hints.0.iter().cloned()).filter_map(|hint| inlay(&snapshot, hint));
        if self.inlay_hints.get(&path).is_none() {
            let list = Vec::new();
            self.inlay_hints
                .insert(path.clone(), InlayState { revision, list }, cx);
        }
        let Some(known) = self.inlay_hints.get_mut(&path, cx) else {
            return;
        };
        let list = &mut known.list;
        list.retain(|inlay| !lines.contains(&inlay.at.line));
        list.extend(fresh.filter(|inlay| lines.contains(&inlay.at.line)));
        list.sort_by_key(|inlay| inlay.at);
    }

    /// Текст сменился: подсказки сдвигаются за правками, место внутри заменённого уходит; закрыт -
    /// забыты.
    pub(super) fn sync_inlays(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            cx.cancel(slot(path));
            self.inlay_requests.remove(path);
            self.inlay_hints.remove(path, cx);

            return;
        };
        let revision = text.revision();
        let Some(from) = self.inlay_hints.get(path).map(|known| known.revision) else {
            return;
        };
        if from == revision {
            return;
        }
        let edits = cx
            .read::<Journal>(path)
            .and_then(|journal| journal.changes_since(from));
        let Some(known) = self.inlay_hints.get_mut(path, cx) else {
            return;
        };
        known.revision = revision;
        let Some(edits) = edits else {
            known.list.clear();

            return;
        };
        known.list.retain_mut(|inlay| {
            let at = (inlay.at.line, inlay.at.column);
            let ((line, column), kept) = position_after_edit(at, &edits, |spot| spot.chars);
            inlay.at = TextPosition { line, column };

            kept
        });
    }

    /// Подсказки в коде включены или выключены: известные забыты; включённые спросятся.
    pub(super) fn reset_inlays(&mut self, cx: &mut Cx<Self>) {
        for path in std::mem::take(&mut self.inlay_requests).into_keys() {
            cx.cancel(slot(&path));
        }
        for path in self.inlay_hints.ids() {
            self.inlay_hints.remove(&path, cx);
        }
        self.ask_inlays(cx);
    }

    /// Серверы или языки в настройках другие: о текстах языков без сервера спрашивают снова.
    pub(super) fn retry_unserved(&mut self, cx: &mut Cx<Self>) {
        let served = (
            cx.read::<ToolCommands>(&()).cloned(),
            cx.read::<Languages>(&()).cloned(),
        );
        if self.server_settings.replace(served).as_ref() != self.server_settings.as_ref() {
            self.languages_without_server = BTreeSet::new();
            self.ask_inlays(cx);
        }
    }
}
