//! Строки окошка веток для набранного текста и место окошка под кнопкой ветки.

use std::collections::{BTreeSet, HashSet};

use pepe_lib::{search::fuzzy, vcs::repository::LocalBranch};
use pepe_ui::{
    draw::{
        Icon, UiStyle,
        parts::{BranchLine, BranchRow, BranchesLayout, Painter, branch_row_edges},
    },
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

use super::{Branches, Purpose, Row};
use crate::{
    exec::ViewReader,
    vcs::{
        Vcs,
        msg::ListedBranch,
        title_anchor::{TitleAnchor, title_anchor},
    },
};

/// Сколько последних по коммиту локальных веток стоит в группе "Недавние".
const RECENT: usize = 3;
/// Сколько веток сервера видно, пока ничего не набрано, и сколько - когда набрано.
const REMOTE_PREVIEW: usize = 3;
const MAX_REMOTE_BRANCHES: usize = 200;

/// Действие окошка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BranchAction {
    New,
    Fetch,
    Update,
    Push,
    Merge,
}

impl BranchAction {
    const ALL: [BranchAction; 5] = [
        BranchAction::New,
        BranchAction::Update,
        BranchAction::Push,
        BranchAction::Fetch,
        BranchAction::Merge,
    ];

    fn view(self) -> (Icon, Option<KeyAction>) {
        match self {
            BranchAction::New => (Icon::Plus, None),
            BranchAction::Update => (Icon::ArrowDown, Some(KeyAction::GitUpdate)),
            BranchAction::Push => (Icon::Send, Some(KeyAction::GitPush)),
            BranchAction::Fetch => (Icon::Download, None),
            BranchAction::Merge => (Icon::Merge, None),
        }
    }

    /// Надпись действия; ветки забирают у удалённого `remote`.
    fn label(self, remote: &str) -> String {
        match self {
            BranchAction::New => t(UiText::NewBranchItem).to_owned(),
            BranchAction::Update => t(UiText::UpdateItem).to_owned(),
            BranchAction::Push => t(UiText::PushItem).to_owned(),
            BranchAction::Fetch => Phrase::FetchFrom(shown(remote)).to_string(),
            BranchAction::Merge => t(UiText::MergeItem).to_owned(),
        }
    }
}

pub(super) fn branches_anchor(views: &ViewReader) -> Option<TitleAnchor> {
    title_anchor(views, 1)
}

impl Row {
    pub(super) fn view(&self) -> BranchLine<'_> {
        match self {
            Row::Action(action, label) => {
                let (icon, key) = action.view();

                BranchLine::Action {
                    icon,
                    label,
                    key,
                    note: "",
                }
            }
            Row::Separator => BranchLine::Separator,
            Row::Title(title) => BranchLine::Group(title),
            Row::More(text) => BranchLine::More(text),
            Row::Branch(branch) => BranchLine::Branch(BranchRow {
                name: &branch.name,
                marks: &branch.matched_letters,
                is_current: branch.is_current,
                is_in_worktree: branch.is_in_worktree,
                ahead: branch.ahead,
                behind: branch.behind,
            }),
        }
    }
}

impl Branches {
    pub(super) fn edges(&self, style: &UiStyle) -> Vec<(f64, f64)> {
        branch_row_edges(style, self.rows.iter().map(|row| *row == Row::Separator))
    }

    pub(super) fn layout(&self, painter: &Painter, anchor: TitleAnchor) -> BranchesLayout {
        let height = (self.edges(painter.style).last()).map_or(0.0, |edges| edges.1);

        BranchesLayout::new(painter, anchor.area, (anchor.left, height))
    }

    pub(super) fn is_choice(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|row| row.view().is_choice())
    }

    pub(super) fn selected_branch(&self) -> Option<&ListedBranch> {
        match self.rows.get(self.list.selected())? {
            Row::Branch(branch) => Some(branch),
            _ => None,
        }
    }
}

/// Строки окошка для набранного `typed_text`, сколько в них разных веток и сколько веток всего.
pub(super) fn rows(vcs: &Vcs, purpose: Purpose, typed_text: &str) -> (Vec<Row>, usize, usize) {
    let query = fuzzy::FuzzyQuery::new(typed_text);
    let letters = |text: &str| query.find(text).map(|fuzzy_match| fuzzy_match.letters());
    let current = &vcs.local_branches.current_branch;
    let toplevel = &vcs.local_branches.toplevel;
    let local = |branch: &LocalBranch| {
        Some(ListedBranch {
            matched_letters: letters(&branch.name)?,
            name: branch.name.clone(),
            remote: None,
            is_current: branch.name == *current,
            is_in_worktree: (branch.worktree.as_ref()).is_some_and(|path| path != toplevel),
            ahead: branch.ahead,
            behind: branch.behind,
        })
    };
    // Сливать ветку в неё же незачем.
    let is_offered = |branch: &&LocalBranch| purpose != Purpose::Merge || branch.name != *current;
    let locals = || (vcs.local_branches.locals.iter()).filter(is_offered);
    let recent: Vec<ListedBranch> = locals().take(RECENT).filter_map(local).collect();
    let mut all_local: Vec<ListedBranch> = locals().filter_map(local).collect();
    all_local.sort_by(|one, other| one.name.cmp(&other.name));
    let local_names: HashSet<&str> = (vcs.local_branches.locals.iter())
        .map(|branch| branch.name.as_str())
        .collect();
    // Переключаются на свою ветку, а сливают и ту, что на сервере: своя могла от неё отстать.
    let offered_remote = (vcs.remote_branches.iter())
        .filter(|branch| purpose == Purpose::Merge || !local_names.contains(&*branch.name));
    let total = locals().count() + offered_remote.clone().count();
    let mut remote: Vec<ListedBranch> = offered_remote
        .filter_map(|branch| {
            Some(ListedBranch {
                matched_letters: letters(&branch.name)?,
                name: branch.name.clone(),
                remote: Some(branch.remote.clone()),
                is_current: false,
                is_in_worktree: false,
                ahead: 0,
                behind: 0,
            })
        })
        .collect();
    let remote_count = remote.len();
    remote.truncate(match typed_text {
        "" => REMOTE_PREVIEW,
        _ => MAX_REMOTE_BRANCHES,
    });
    let hidden_count = remote_count - remote.len();
    // Вне репозитория действовать не с чем.
    let has_actions = purpose == Purpose::Switch && vcs.local_branches.has_repo();
    let actions = BranchAction::ALL
        .iter()
        .map(|action| (*action, action.label(vcs.local_branches.remote())))
        .filter(|(_, label)| has_actions && letters(label).is_some());
    let mut rows: Vec<Row> = actions
        .map(|(action, label)| Row::Action(action, label))
        .collect();
    let remote_name = (remote.first()).and_then(|branch| branch.remote.as_deref());
    let remote_title = format!("{} · {remote_count}", remote_name.unwrap_or_default());
    let groups = [
        (t(UiText::Recent).to_owned(), recent),
        (Phrase::Locals(all_local.len()).to_string(), all_local),
        (remote_title, remote),
    ];
    let groups = groups.into_iter().filter(|(_, group)| !group.is_empty());
    let mut shown_branches = BTreeSet::new();
    for (index, (title, group)) in groups.enumerate() {
        if index == 0 && !rows.is_empty() {
            rows.push(Row::Separator);
        }
        rows.push(Row::Title(title));
        shown_branches
            .extend((group.iter()).map(|branch| (branch.remote.clone(), branch.name.clone())));
        rows.extend(group.into_iter().map(Row::Branch));
    }
    if hidden_count > 0 {
        rows.push(Row::More(Phrase::MoreBranches(hidden_count).to_string()));
    }

    (rows, shown_branches.len(), total)
}
