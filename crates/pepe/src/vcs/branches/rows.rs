//! Строки окошка веток для набранного текста и место окошка под кнопкой ветки.

use std::collections::BTreeSet;

use pepe_lib::{search::fuzzy, vcs::repository::LocalBranch};
use pepe_ui::{
    draw::{
        Icon, PixelRect, UiStyle,
        parts::{BranchLine, BranchRow, BranchesLayout, Painter, branch_row_edges},
        title::{Heading, TitleBarLayout},
    },
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::{Branches, Purpose, Row};
use crate::{
    exec::{
        ViewReader,
        view::{Project, Window},
    },
    layout::view::{WINDOW_BACKGROUND, project_name},
    vcs::{
        Vcs,
        msg::ListedBranch,
        view::{BranchLabel, heading_marks},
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

    fn view(self) -> (Icon, UiText, Option<KeyAction>) {
        match self {
            BranchAction::New => (Icon::Plus, UiText::NewBranchItem, None),
            BranchAction::Update => (
                Icon::ArrowDown,
                UiText::UpdateItem,
                Some(KeyAction::GitUpdate),
            ),
            BranchAction::Push => (Icon::Send, UiText::PushItem, Some(KeyAction::GitPush)),
            BranchAction::Fetch => (Icon::Download, UiText::FetchItem, None),
            BranchAction::Merge => (Icon::Merge, UiText::MergeItem, None),
        }
    }
}

/// Где стоит окошко: область окна под заголовком и левый край кнопки ветки.
#[derive(Clone, Copy)]
pub(super) struct BranchesAnchor {
    pub(super) top: usize,
    pub(super) area: PixelRect,
    pub(super) left: f32,
}

pub(super) fn branches_anchor(views: &ViewReader) -> Option<BranchesAnchor> {
    let window = views.read::<Window>(&())?;
    let (_, background) = views.place(&WINDOW_BACKGROUND)?;
    let top = background.rect.height as usize;
    views.read::<Project>(&())?;
    let project = project_name(views);
    let label = views.read::<BranchLabel>(&());
    let marks = heading_marks(label);
    let (style, fonts) = (views.style(), views.fonts());
    let heading = Heading {
        project: &project,
        branch: label.map_or("", |it| it.branch.as_str()),
        marks: &marks,
        checkout: true,
    };
    let title_size = (background.rect.width as usize, style.scale.ui);
    let measure = &mut |face, text: &str| fonts.width(face, text, style.scale);
    let left = TitleBarLayout::button_edges(measure, title_size, heading)[1].0;
    let area = PixelRect {
        left: 0,
        top: 0,
        width: window.width as usize,
        height: (window.height as usize).saturating_sub(top),
    };

    Some(BranchesAnchor { top, area, left })
}

impl Row {
    pub(super) fn view(&self) -> BranchLine<'_> {
        match self {
            Row::Action(action) => {
                let (icon, label, key) = action.view();

                BranchLine::Action {
                    icon,
                    label: t(label),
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

    pub(super) fn layout(&self, painter: &Painter, anchor: BranchesAnchor) -> BranchesLayout {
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

/// Строки окошка для набранного `typed`, сколько в них разных веток и сколько веток всего.
pub(super) fn rows(vcs: &Vcs, purpose: Purpose, typed: &str) -> (Vec<Row>, usize, usize) {
    let query = fuzzy::FuzzyQuery::new(typed);
    let letters = |text: &str| query.find(text).map(|found| found.letters());
    let current = &vcs.local_branches.current_branch;
    let toplevel = &vcs.local_branches.toplevel;
    let local = |branch: &LocalBranch| {
        Some(ListedBranch {
            matched_letters: letters(&branch.name)?,
            name: branch.name.clone(),
            is_remote: false,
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
    let is_known = |name: &str| (vcs.local_branches.locals.iter()).any(|it| it.name == name);
    let remote_only = vcs.remote_branches.iter().filter(|name| !is_known(name));
    let total = locals().count() + remote_only.clone().count();
    let mut remote: Vec<ListedBranch> = remote_only
        .filter_map(|name| {
            Some(ListedBranch {
                matched_letters: letters(name)?,
                name: name.clone(),
                is_remote: true,
                is_current: false,
                is_in_worktree: false,
                ahead: 0,
                behind: 0,
            })
        })
        .collect();
    let remote_count = remote.len();
    remote.truncate(match typed {
        "" => REMOTE_PREVIEW,
        _ => MAX_REMOTE_BRANCHES,
    });
    let hidden_count = remote_count - remote.len();
    // Вне репозитория действовать не с чем.
    let has_actions = purpose == Purpose::Switch && vcs.local_branches.has_repo();
    let actions = BranchAction::ALL
        .iter()
        .filter(|action| has_actions && letters(t(action.view().1)).is_some());
    let mut rows: Vec<Row> = actions.map(|action| Row::Action(*action)).collect();
    let groups = [
        (t(UiText::Recent).to_owned(), recent),
        (Phrase::Locals(all_local.len()).to_string(), all_local),
        (format!("origin · {remote_count}"), remote),
    ];
    let groups = groups.into_iter().filter(|(_, group)| !group.is_empty());
    let mut names = BTreeSet::new();
    for (index, (title, group)) in groups.enumerate() {
        if index == 0 && !rows.is_empty() {
            rows.push(Row::Separator);
        }
        rows.push(Row::Title(title));
        names.extend(group.iter().map(|branch| branch.name.clone()));
        rows.extend(group.into_iter().map(Row::Branch));
    }
    if hidden_count > 0 {
        rows.push(Row::More(Phrase::MoreBranches(hidden_count).to_string()));
    }

    (rows, names.len(), total)
}
