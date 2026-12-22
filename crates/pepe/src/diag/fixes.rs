//! Быстрые исправления сервера у курсора по Alt+Enter: вопрос `Servers`, список выбора `Popup`
//! с лампочкой, даже из одного; правка действия (без неё - `codeAction/resolve`) - тексту.

use std::{cmp::Reverse, collections::HashMap, path::PathBuf};

use lsp_types::{CodeActionOrCommand, WorkspaceEdit};
use pepe_core::{Command, TextPosition};
use pepe_lib::{
    diag::{
        fixes::{Fix, fixes, text_edits},
        marks::chars,
    },
    lsp,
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
        msg::{QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text},
    },
};

/// Место вопроса об исправлениях у курсора.
const FIXES: RequestSlot = RequestSlot::new("fixes");
/// Место списка исправлений.
const FIXES_MENU: RequestSlot = RequestSlot::new("fixes menu");
/// Место вопроса о правках исправления.
const RESOLVE: RequestSlot = RequestSlot::new("resolve");

impl Diag {
    /// Alt+Enter: исправления у курсора текста `path` с замечаниями сервера у курсора - вопрос
    /// серверу; языка нет - исправлять нечего.
    pub(super) fn request_fixes(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let (Some(text), Some(caret)) = (cx.read::<Text>(path), cx.read::<Caret>(path)) else {
            return;
        };
        if !text.supported {
            return;
        }
        if text.parsed_as().is_none() {
            return Self::report_no_fixes(cx);
        }
        let at = caret.position;
        let asked = FixRequest {
            path: path.clone(),
            revision: text.revision(),
            at: (at.line, at.column),
        };
        let question = ServerQuestion {
            path: path.clone(),
            revision: asked.revision,
            kind: QuestionKind::Fixes(server_problems_at(path, at, &cx.views()), at),
        };
        self.fix_request = Some(asked.clone());
        self.shown_fixes = Vec::new();
        cx.ask::<Servers>(question, FIXES, move |reply| {
            DiagMsg::FixesReceived(asked.clone(), reply)
        });
    }

    /// Показан файл вопроса `asked` с тем же текстом, а курсор (если `at`) - на том же месте.
    fn is_current(asked: &FixRequest, revision: u64, at: bool, cx: &Cx<Self>) -> bool {
        let shown =
            cx.read::<ShownFiles>(&()).and_then(|shown| shown.active()) == Some(&asked.path);
        let text = cx.read::<Text>(&asked.path);
        let caret = cx.read::<Caret>(&asked.path).map(|caret| caret.position);
        let here = TextPosition {
            line: asked.at.0,
            column: asked.at.1,
        };

        shown
            && text.is_some_and(|text| text.revision() == revision)
            && (!at || caret == Some(here))
    }

    /// Исправления у места `asked`: курсор ушёл или текст другой - отброшены; нет - исправлять
    /// нечего; иначе список выбора у места, даже из одного.
    pub(super) fn receive_fixes(
        &mut self,
        asked: FixRequest,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        if self.fix_request.as_ref() != Some(&asked) {
            return;
        }
        let actions = match reply {
            Reply::Answered(ServerResponse::Cached(said) | ServerResponse::Fresh(said)) => {
                match &*said.found {
                    ServerAnswer::Fixes(actions) => actions.clone(),
                    _ => Vec::new(),
                }
            }
            Reply::Answered(ServerResponse::Refused(_)) => Vec::new(),
            Reply::Withdrawn | Reply::ServiceReset => return,
        };
        self.show_fixes(asked, actions, cx);
    }

    fn show_fixes(
        &mut self,
        asked: FixRequest,
        actions: Vec<CodeActionOrCommand>,
        cx: &mut Cx<Self>,
    ) {
        if !Self::is_current(&asked, asked.revision, true, cx) {
            return;
        }
        let list = fixes(actions);
        if list.is_empty() {
            return Self::report_no_fixes(cx);
        }
        let items = (list.iter())
            .map(|fix| Item {
                text: fix.title.clone(),
                icon: Some(ItemIcon::Fix),
                ..Item::default()
            })
            .collect();
        self.shown_fixes = list;
        let listing = MenuRequest {
            cause: None,
            anchor: Anchor::Text(asked.path.clone(), asked.at),
            items,
            two_line_rows: false,
            locations_header: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(listing), FIXES_MENU, move |reply| {
            DiagMsg::FixChosen(asked.clone(), reply)
        });
    }

    /// Выбрано исправление из списка у места `asked`: правка в действии - тексту; нет - сервер
    /// достраивает действие.
    pub(super) fn chosen(
        &mut self,
        asked: FixRequest,
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(PopupAnswer::Item { item, .. }) = reply else {
            return;
        };
        if self.fix_request.as_ref() != Some(&asked) || item >= self.shown_fixes.len() {
            return;
        }
        let Fix { action, .. } = self.shown_fixes.swap_remove(item);
        if let Some(edit) = &action.edit {
            return Self::apply_fix(&asked, asked.revision, edit, cx);
        }
        let Some(text) = cx
            .read::<Text>(&asked.path)
            .filter(|text| text.parsed_as().is_some())
        else {
            return;
        };
        let question = ServerQuestion {
            path: asked.path.clone(),
            revision: text.revision(),
            kind: QuestionKind::Resolve(Box::new(action)),
        };
        cx.ask::<Servers>(question, RESOLVE, move |reply| {
            DiagMsg::FixResolved(asked.clone(), reply)
        });
    }

    /// Правки исправления, достроенного сервером.
    pub(super) fn resolved(asked: &FixRequest, reply: Reply<ServerResponse>, cx: &mut Cx<Self>) {
        let Reply::Answered(ServerResponse::Cached(said) | ServerResponse::Fresh(said)) = reply
        else {
            return;
        };
        if let ServerAnswer::ResolvedFix(Some(action)) = &*said.found
            && let Some(edit) = &action.edit
        {
            Self::apply_fix(asked, said.revision, edit, cx);
        }
    }

    /// Правки `edit` показанного файла вопроса `asked` с текстом `revision` - одним шагом
    /// отмены; правки других файлов не применяются.
    fn apply_fix(asked: &FixRequest, revision: u64, edit: &WorkspaceEdit, cx: &mut Cx<Self>) {
        if !Self::is_current(asked, revision, false, cx) {
            return;
        }
        let Some(text) = cx.read::<Text>(&asked.path) else {
            return;
        };
        let mut lines = HashMap::new();
        let mut at = |at: TextPosition| chars(&text.snapshot, at, &mut lines);
        let edits = text_edits(edit, &lsp::uri(&asked.path)).into_iter();
        let edits = edits.map(|(start, end, text)| (at(start), at(end), text));
        let mut edits: Vec<(usize, (TextPosition, TextPosition, String))> =
            edits.enumerate().collect();
        // С конца к началу: правки на одном месте идут в порядке сервера.
        edits.sort_by_key(|(order, (start, ..))| Reverse((*start, *order)));
        let edits = edits.into_iter().map(|(_, edit)| edit).collect();
        cx.send(TextsMsg::Edit {
            path: asked.path.clone(),
            revision,
            command: Command::ReplaceElsewhere(edits),
            reveal: false,
        });
    }

    /// Исправлять нечего: подсказка у курсора - у переходов.
    fn report_no_fixes(cx: &mut Cx<Self>) {
        cx.send(NavMsg::ShowHint(t(UiText::NothingToFix).into()));
    }
}
