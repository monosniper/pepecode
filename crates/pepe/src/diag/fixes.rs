//! Быстрые исправления сервера у курсора по Alt+Enter: вопрос `Servers`, список выбора `Popup`
//! с лампочкой, даже из одного; правка действия (без неё - `codeAction/resolve`) - тексту.

use std::{cmp::Reverse, collections::HashMap, path::PathBuf};

use lsp_types::{CodeActionOrCommand, WorkspaceEdit};
use pepe_core::{Command, Cursor};
use pepe_lib::{
    diag::{
        fixes::{Fix, fixes, text_edits},
        marks::chars,
    },
    lsp,
};
use pepe_ui::text::{Text as Label, t};

use super::{Diag, msg::Asked, msg::DiagMsg, problems::served_at};
use crate::{
    exec::{Cx, Reply, work::RequestSlot},
    nav::msg::NavMsg,
    panes::view::ShownFiles,
    popup::{
        Popup,
        msg::{Anchor, Ask, Item, Listing, Picked, Sign},
    },
    servers::{
        Servers,
        msg::{Kind, Question, Told},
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
const MENU: RequestSlot = RequestSlot::new("fixes menu");
/// Место вопроса о правках исправления.
const RESOLVE: RequestSlot = RequestSlot::new("resolve");

impl Diag {
    /// Alt+Enter: исправления у курсора текста `path` с замечаниями сервера у курсора - вопрос
    /// серверу; языка нет - исправлять нечего.
    pub(super) fn offer(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let (Some(text), Some(caret)) = (cx.read::<Text>(path), cx.read::<Caret>(path)) else {
            return;
        };
        if !text.supported {
            return;
        }
        if text.parsed_as().is_none() {
            return Self::nothing(cx);
        }
        let at = caret.cursor;
        let asked = Asked {
            path: path.clone(),
            revision: text.revision(),
            at: (at.line, at.column),
        };
        let question = Question {
            path: path.clone(),
            revision: asked.revision,
            kind: Kind::Fixes(served_at(path, at, &cx.views()), at),
        };
        self.asked = Some(asked.clone());
        self.offered = Vec::new();
        cx.ask::<Servers>(question, FIXES, move |reply| {
            DiagMsg::Offered(asked.clone(), reply)
        });
    }

    /// Показан файл вопроса `asked` с тем же текстом, а курсор (если `at`) - на том же месте.
    fn still(asked: &Asked, revision: u64, at: bool, cx: &Cx<Self>) -> bool {
        let shown =
            cx.read::<ShownFiles>(&()).and_then(|shown| shown.active()) == Some(&asked.path);
        let text = cx.read::<Text>(&asked.path);
        let caret = cx.read::<Caret>(&asked.path).map(|caret| caret.cursor);
        let here = Cursor {
            line: asked.at.0,
            column: asked.at.1,
        };

        shown
            && text.is_some_and(|text| text.revision() == revision)
            && (!at || caret == Some(here))
    }

    /// Исправления у места `asked`: курсор ушёл или текст другой - отброшены; нет - исправлять
    /// нечего; иначе список выбора у места, даже из одного.
    pub(super) fn offered(&mut self, asked: Asked, reply: Reply<Told>, cx: &mut Cx<Self>) {
        if self.asked.as_ref() != Some(&asked) {
            return;
        }
        let actions = match reply {
            Reply::Answered(Told::Cached(said) | Told::Fresh(said)) => match &*said.found {
                ServerAnswer::Fixes(actions) => actions.clone(),
                _ => Vec::new(),
            },
            Reply::Answered(Told::Refused(_)) => Vec::new(),
            Reply::Withdrawn | Reply::ServiceReset => return,
        };
        self.came(asked, actions, cx);
    }

    fn came(&mut self, asked: Asked, actions: Vec<CodeActionOrCommand>, cx: &mut Cx<Self>) {
        if !Self::still(&asked, asked.revision, true, cx) {
            return;
        }
        let list = fixes(actions);
        if list.is_empty() {
            return Self::nothing(cx);
        }
        let items = (list.iter())
            .map(|fix| Item {
                text: fix.title.clone(),
                sign: Some(Sign::Fix),
                ..Item::default()
            })
            .collect();
        self.offered = list;
        let listing = Listing {
            origin: None,
            anchor: Anchor::Text(asked.path.clone(), asked.at),
            items,
            tall: false,
            places: None,
        };
        cx.ask::<Popup>(Ask::Menu(listing), MENU, move |reply| {
            DiagMsg::Chosen(asked.clone(), reply)
        });
    }

    /// Выбрано исправление из списка у места `asked`: правка в действии - тексту; нет - сервер
    /// достраивает действие.
    pub(super) fn chosen(&mut self, asked: Asked, reply: Reply<Picked>, cx: &mut Cx<Self>) {
        let Reply::Answered(Picked::Item { item, .. }) = reply else {
            return;
        };
        if self.asked.as_ref() != Some(&asked) || item >= self.offered.len() {
            return;
        }
        let Fix { action, .. } = self.offered.swap_remove(item);
        if let Some(edit) = &action.edit {
            return Self::amend(&asked, asked.revision, edit, cx);
        }
        let Some(text) = cx
            .read::<Text>(&asked.path)
            .filter(|text| text.parsed_as().is_some())
        else {
            return;
        };
        let question = Question {
            path: asked.path.clone(),
            revision: text.revision(),
            kind: Kind::Resolve(Box::new(action)),
        };
        cx.ask::<Servers>(question, RESOLVE, move |reply| {
            DiagMsg::Resolved(asked.clone(), reply)
        });
    }

    /// Правки исправления, достроенного сервером.
    pub(super) fn resolved(asked: &Asked, reply: Reply<Told>, cx: &mut Cx<Self>) {
        let Reply::Answered(Told::Cached(said) | Told::Fresh(said)) = reply else {
            return;
        };
        if let ServerAnswer::ResolvedFix(Some(action)) = &*said.found
            && let Some(edit) = &action.edit
        {
            Self::amend(asked, said.revision, edit, cx);
        }
    }

    /// Правки `edit` показанного файла вопроса `asked` с текстом `revision` - одним шагом
    /// отмены; правки других файлов не применяются.
    fn amend(asked: &Asked, revision: u64, edit: &WorkspaceEdit, cx: &mut Cx<Self>) {
        if !Self::still(asked, revision, false, cx) {
            return;
        }
        let Some(text) = cx.read::<Text>(&asked.path) else {
            return;
        };
        let mut lines = HashMap::new();
        let mut at = |at: Cursor| chars(&text.snapshot, at, &mut lines);
        let edits = text_edits(edit, &lsp::uri(&asked.path)).into_iter();
        let edits = edits.map(|(start, end, text)| (at(start), at(end), text));
        let mut edits: Vec<(usize, (Cursor, Cursor, String))> = edits.enumerate().collect();
        // С конца к началу: правки на одном месте идут в порядке сервера.
        edits.sort_by_key(|(order, (start, ..))| Reverse((*start, *order)));
        let edits = edits.into_iter().map(|(_, edit)| edit).collect();
        cx.send(TextsMsg::Edit {
            path: asked.path.clone(),
            revision,
            command: Command::Amend(edits),
            reveal: false,
        });
    }

    /// Исправлять нечего: подсказка у курсора - у переходов.
    fn nothing(cx: &mut Cx<Self>) {
        cx.send(NavMsg::Tip(t(Label::NothingToFix).into()));
    }
}
