//! Подсказки в коде: запрашивает их для видимых строк показанных текстов и сдвигает за правками,
//! пока не придёт новый ответ.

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

/// Подсказки в коде; их места относятся к тексту `revision`.
pub(super) struct InlayState {
    revision: u64,
    inlays: Vec<Inlay>,
}

/// Какие строки какой ревизии запрошены и ждёт ли вопрос ответа.
#[derive(Default)]
pub(super) struct InlayRequest {
    requested_lines: Option<(u64, Range<usize>)>,
    is_pending: bool,
}

impl InlayState {
    pub(super) fn view(&self) -> InlayHintsView {
        InlayHintsView {
            revision: self.revision,
            list: self.inlays.as_slice().into(),
        }
    }
}

fn request_slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("inlays", path)
}

fn visible_lines(cx: &Cx<Hints>, path: &PathBuf) -> Option<Range<usize>> {
    let rows = &cx.read::<Viewport>(path)?.rows;
    let (first, last) = (rows.first()?, rows.last()?);

    Some(first.line..last.line + 1)
}

impl Hints {
    /// Запрашивает подсказки для видимых строк показанных текстов и ещё страницы сверху и снизу,
    /// если их ещё не запрашивали для нынешнего текста и прежний вопрос о файле не ждёт ответа.
    pub(super) fn ask_inlays(&mut self, cx: &mut Cx<Self>) {
        if !cx
            .read::<InlaySetting>(&())
            .is_some_and(|is_enabled| *is_enabled)
        {
            return;
        }
        let shown_files = cx
            .read::<ShownFiles>(&())
            .map(|shown_files| shown_files.paths().cloned().collect::<Vec<_>>());
        for path in shown_files.into_iter().flatten() {
            let Some(text) = cx.read::<Text>(&path).filter(|text| text.is_supported) else {
                continue;
            };
            let Some(language) = text.served_as() else {
                continue;
            };
            let (revision, line_count) = (text.revision(), text.snapshot.line_count());
            let Some(visible_lines) = visible_lines(cx, &path) else {
                continue;
            };
            if self.languages_without_server.contains(&language) {
                continue;
            }
            let covers_visible_lines =
                |(requested_revision, requested_lines): &(u64, Range<usize>)| {
                    *requested_revision == revision
                        && requested_lines.start <= visible_lines.start
                        && visible_lines.end <= requested_lines.end
                };
            let request = self.inlay_requests.entry(path.clone()).or_default();
            if request.is_pending
                || request
                    .requested_lines
                    .as_ref()
                    .is_some_and(covers_visible_lines)
            {
                continue;
            }
            let page = visible_lines.len().max(1);
            let requested_lines = visible_lines.start.saturating_sub(page)
                ..(visible_lines.end + page).min(line_count);
            let question = ServerQuestion {
                path: path.clone(),
                revision,
                kind: QuestionKind::Inlays(requested_lines.clone()),
            };
            (request.is_pending, request.requested_lines) =
                (true, Some((revision, requested_lines.clone())));
            let request_key = (path.clone(), requested_lines, language);
            cx.ask::<Servers>(question, request_slot(&path), move |answer| {
                HintsMsg::InlaysAnswered(request_key.clone(), answer)
            });
        }
    }

    /// Заменяет подсказки строк `lines` новыми; если текст с тех пор изменился, спрашивает заново.
    pub(super) fn inlays_answered(
        &mut self,
        (path, lines, language): (PathBuf, Range<usize>, Language),
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Some(request) = self.inlay_requests.get_mut(&path) else {
            return;
        };
        request.is_pending = false;
        let Reply::Answered(response) = reply else {
            request.requested_lines = None;

            return;
        };
        let answer = match response {
            ServerResponse::Cached(answer) | ServerResponse::Fresh(answer) => answer,
            ServerResponse::Refused(NoAnswerReason::NoServer) => {
                self.languages_without_server.insert(language);

                return;
            }
            ServerResponse::Refused(
                NoAnswerReason::NoProject
                | NoAnswerReason::NotReady
                | NoAnswerReason::Stale
                | NoAnswerReason::Died,
            ) => {
                request.requested_lines = None;

                return;
            }
            ServerResponse::Refused(_) => return,
        };
        let ServerAnswer::Inlays(hints) = &*answer.answer else {
            return;
        };
        let text = cx
            .read::<Text>(&path)
            .filter(|text| text.revision() == answer.revision);
        let Some(text) = text else {
            request.requested_lines = None;

            return self.ask_inlays(cx);
        };
        let (revision, snapshot) = (text.revision(), text.snapshot.clone());
        let new_inlays = (hints.0.iter().cloned()).filter_map(|hint| inlay(&snapshot, hint));
        if self.inlay_hints.get(&path).is_none() {
            let inlays = Vec::new();
            self.inlay_hints
                .insert(path.clone(), InlayState { revision, inlays }, cx);
        }
        let Some(state) = self.inlay_hints.get_mut(&path, cx) else {
            return;
        };
        let inlays = &mut state.inlays;
        inlays.retain(|inlay| !lines.contains(&inlay.at.line));
        inlays.extend(new_inlays.filter(|inlay| lines.contains(&inlay.at.line)));
        inlays.sort_by_key(|inlay| inlay.at);
    }

    /// Сдвигает подсказки за правками текста и убирает те, что стояли в заменённом куске. Для
    /// закрытого текста забывает все.
    pub(super) fn sync_inlays(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            cx.cancel(request_slot(path));
            self.inlay_requests.remove(path);
            self.inlay_hints.remove(path, cx);

            return;
        };
        let revision = text.revision();
        let Some(old_revision) = self.inlay_hints.get(path).map(|state| state.revision) else {
            return;
        };
        if old_revision == revision {
            return;
        }
        let edits = cx
            .read::<Journal>(path)
            .and_then(|journal| journal.changes_since(old_revision));
        let Some(state) = self.inlay_hints.get_mut(path, cx) else {
            return;
        };
        state.revision = revision;
        let Some(edits) = edits else {
            state.inlays.clear();

            return;
        };
        state.inlays.retain_mut(|inlay| {
            let position = (inlay.at.line, inlay.at.column);
            let ((line, column), is_kept) =
                position_after_edit(position, &edits, |position| position.chars);
            inlay.at = TextPosition { line, column };

            is_kept
        });
    }

    /// Настройка подсказок в коде сменилась: забывает все подсказки и, если они включены,
    /// запрашивает заново.
    pub(super) fn reset_inlays(&mut self, cx: &mut Cx<Self>) {
        for path in std::mem::take(&mut self.inlay_requests).into_keys() {
            cx.cancel(request_slot(&path));
        }
        for path in self.inlay_hints.ids() {
            self.inlay_hints.remove(&path, cx);
        }
        self.ask_inlays(cx);
    }

    /// Когда в настройках сменились серверы или языки, снова запрашивает подсказки для языков, у
    /// которых не было сервера.
    pub(super) fn update_server_settings(&mut self, cx: &mut Cx<Self>) {
        let server_settings = (
            cx.read::<ToolCommands>(&()).cloned(),
            cx.read::<Languages>(&()).cloned(),
        );
        if self.server_settings.replace(server_settings).as_ref() != self.server_settings.as_ref() {
            self.languages_without_server = BTreeSet::new();
            self.ask_inlays(cx);
        }
    }
}
