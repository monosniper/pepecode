//! Быстрые исправления по Alt+Enter: спрашивает сервер об исправлениях у курсора, показывает их
//! списком и применяет выбранное к тексту.

use std::path::PathBuf;

use lsp_types::{CodeActionOrCommand, WorkspaceEdit};
use pepe_core::{Command, TextPosition};
use pepe_lib::{
    diag::fixes::{Fix, edits_from_end, fixes},
    lsp::rename::file_edits,
};
use pepe_ui::text::{UiText, t};

use super::{Diag, msg::DiagMsg, msg::FixRequest, problems::server_problems_at};
use crate::{
    exec::{Cx, Reply, work::RequestSlot},
    nav::msg::NavMsg,
    panes::view::ShownFiles,
    popup::{
        Popup,
        msg::{Anchor, Item, ItemIcon, MenuRequest, PopupAnswer, PopupRequest},
    },
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    status::msg::StatusMsg,
    system::ServerAnswer,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text},
    },
};

const FIXES: RequestSlot = RequestSlot::new("fixes");
const FIXES_MENU: RequestSlot = RequestSlot::new("fixes menu");
const RESOLVE: RequestSlot = RequestSlot::new("resolve");

impl Diag {
    /// Alt+Enter: спрашивает сервер об исправлениях у курсора и передаёт ему замечания в этом
    /// месте. В тексте без языка сразу сообщает, что исправлять нечего.
    pub(super) fn request_fixes(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let (Some(text), Some(caret)) = (cx.read::<Text>(path), cx.read::<Caret>(path)) else {
            return;
        };
        if !text.is_supported {
            return;
        }
        if text.served_as().is_none() {
            return Self::report_no_fixes(cx);
        }
        let caret_position = caret.position;
        let request = FixRequest {
            path: path.clone(),
            revision: text.revision(),
            at: (caret_position.line, caret_position.column),
        };
        let question = ServerQuestion {
            path: path.clone(),
            revision: request.revision,
            kind: QuestionKind::Fixes(
                server_problems_at(path, caret_position, &cx.views()),
                caret_position,
            ),
        };
        self.fix_request = Some(request.clone());
        self.shown_fixes = Vec::new();
        cx.ask::<Servers>(question, FIXES, move |reply| {
            DiagMsg::FixesReceived(request.clone(), reply)
        });
    }

    /// Показан ли файл вопроса `request` с текстом `revision`; при `checks_caret` проверяет ещё,
    /// что курсор на прежнем месте.
    fn is_current(request: &FixRequest, revision: u64, checks_caret: bool, cx: &Cx<Self>) -> bool {
        let is_shown = cx
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active())
            == Some(&request.path);
        let text = cx.read::<Text>(&request.path);
        let caret = cx.read::<Caret>(&request.path).map(|caret| caret.position);
        let request_position = TextPosition {
            line: request.at.0,
            column: request.at.1,
        };

        is_shown
            && text.is_some_and(|text| text.revision() == revision)
            && (!checks_caret || caret == Some(request_position))
    }

    /// Принимает исправления, если вопрос о них последний.
    pub(super) fn fixes_received(
        &mut self,
        request: FixRequest,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        if self.fix_request.as_ref() != Some(&request) {
            return;
        }
        let actions = match reply {
            Reply::Answered(ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)) => {
                match &*answer.answer {
                    ServerAnswer::Fixes(actions) => actions.clone(),
                    _ => Vec::new(),
                }
            }
            Reply::Answered(ServerResponse::Refused(NoAnswerReason::Failed(error))) => {
                return cx.send(StatusMsg::Fail(error.into()));
            }
            Reply::Answered(ServerResponse::Refused(_)) => Vec::new(),
            Reply::Withdrawn | Reply::ServiceReset => return,
        };
        self.show_fixes(request, actions, cx);
    }

    /// Показывает исправления списком, даже если оно одно. Если курсор ушёл или текст сменился, не
    /// делает ничего.
    fn show_fixes(
        &mut self,
        request: FixRequest,
        actions: Vec<CodeActionOrCommand>,
        cx: &mut Cx<Self>,
    ) {
        if !Self::is_current(&request, request.revision, true, cx) {
            return;
        }
        let fixes = fixes(actions);
        if fixes.is_empty() {
            return Self::report_no_fixes(cx);
        }
        let items = (fixes.iter())
            .map(|fix| Item {
                text: fix.title.clone(),
                icon: Some(ItemIcon::Fix),
                ..Item::default()
            })
            .collect();
        self.shown_fixes = fixes;
        let menu_request = MenuRequest {
            cause: None,
            anchor: Anchor::Text(request.path.clone(), request.at),
            items,
            two_line_rows: false,
            locations_header: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(menu_request), FIXES_MENU, move |reply| {
            DiagMsg::FixChosen(request.clone(), reply)
        });
    }

    /// Применяет выбранное исправление, а если в нём нет правок, запрашивает их у сервера.
    pub(super) fn fix_chosen(
        &mut self,
        request: FixRequest,
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(PopupAnswer::Item { item, .. }) = reply else {
            return;
        };
        if self.fix_request.as_ref() != Some(&request) || item >= self.shown_fixes.len() {
            return;
        }
        let Fix { action, .. } = self.shown_fixes.swap_remove(item);
        if let Some(edit) = &action.edit {
            return Self::apply_fix(&request, request.revision, edit, cx);
        }
        // Данные действия - о тексте, для которого его прислали: о другом сервер не спрашивают.
        let question = ServerQuestion {
            path: request.path.clone(),
            revision: request.revision,
            kind: QuestionKind::Resolve(Box::new(action)),
        };
        cx.ask::<Servers>(question, RESOLVE, move |reply| {
            DiagMsg::FixResolved(request.clone(), reply)
        });
    }

    /// Применяет исправление, правки которого прислал сервер.
    pub(super) fn fix_resolved(
        request: &FixRequest,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let answer = match reply {
            Reply::Answered(ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)) => {
                answer
            }
            Reply::Answered(ServerResponse::Refused(NoAnswerReason::Failed(error))) => {
                return cx.send(StatusMsg::Fail(error.into()));
            }
            Reply::Answered(ServerResponse::Refused(_))
            | Reply::Withdrawn
            | Reply::ServiceReset => {
                return;
            }
        };
        let edit = match &*answer.answer {
            ServerAnswer::ResolvedFix(Some(action)) => action.edit.as_ref(),
            _ => None,
        };
        match edit {
            Some(edit) => Self::apply_fix(request, answer.revision, edit, cx),
            None => Self::report_no_fixes(cx),
        }
    }

    /// Применяет правки `edit` к файлу вопроса `request` одним шагом отмены. Исправление, которое
    /// меняет и другие файлы, не применяется совсем: сделанное наполовину сломало бы код.
    fn apply_fix(request: &FixRequest, revision: u64, edit: &WorkspaceEdit, cx: &mut Cx<Self>) {
        if !Self::is_current(request, revision, false, cx) {
            return;
        }
        let Some(text) = cx.read::<Text>(&request.path) else {
            return;
        };
        let edits = match file_edits(edit).as_deref() {
            Ok([]) => return Self::report_no_fixes(cx),
            Ok([file]) if file.path == request.path => file.edits.clone(),
            _ => return cx.send(NavMsg::ShowHint(t(UiText::FixChangesOtherFiles).into())),
        };
        let edits = edits_from_end(&text.snapshot, edits);
        cx.send(TextsMsg::Edit {
            path: request.path.clone(),
            revision,
            command: Command::ReplaceElsewhere(edits),
            reveal: false,
        });
    }

    /// Показывает у курсора, что исправлять нечего.
    fn report_no_fixes(cx: &mut Cx<Self>) {
        cx.send(NavMsg::ShowHint(t(UiText::NothingToFix).into()));
    }
}
