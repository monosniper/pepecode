//! Строки окошка веток по набранному и место окошка под кнопкой ветки.

use pepe_lib::search::fuzzy;
use pepe_ui::{
    draw::{
        Area as Board,
        pen::{BranchesLayout, Pen},
        title::{Heading as Title, Title as Places},
    },
    text::{Phrase, UiText as Words, t},
};

use super::{Branches, Row};
use crate::{
    exec::{
        ViewReader,
        view::{Project, Window},
        work::Answer,
    },
    layout::view::FRAME,
    system::GitOutput,
    vcs::{
        Vcs,
        view::{BranchLabel, BranchLabelView},
    },
};

/// Сколько последних по коммиту локальных веток стоит в группе "Недавние".
const RECENT: usize = 3;
/// Сколько веток origin в списке выбора ветки для просмотра.
const MAX_REMOTE_BRANCHES: usize = 200;

/// Место под заголовком окна и левый край кнопки ветки в нём.
#[derive(Clone, Copy)]
pub(super) struct BranchesAnchor {
    pub(super) top: usize,
    pub(super) area: Board,
    pub(super) left: f32,
}

pub(super) fn branches_anchor(seen: &ViewReader) -> Option<BranchesAnchor> {
    let window = seen.read::<Window>(&())?;
    let (_, frame) = seen.place(&FRAME)?;
    let top = frame.rect.height as usize;
    let project = seen.read::<Project>(&())?.file_name()?.to_string_lossy();
    let branch = seen
        .read::<BranchLabel>(&())
        .map_or("", |it: &BranchLabelView| it.branch.as_str());
    let (look, fonts) = (seen.look(), seen.fonts());
    let heading = Title {
        project: &project,
        branch,
        checkout: true,
    };
    let measure = &mut |face, text: &str| fonts.width(face, text, look.scale);
    let left = Places::places(measure, look.scale.ui, heading)[1].0;
    let area = Board {
        left: 0,
        top: 0,
        width: window.width as usize,
        height: (window.height as usize).saturating_sub(top),
    };

    Some(BranchesAnchor { top, area, left })
}

impl Branches {
    pub(super) fn place(&self, pen: &Pen, board: BranchesAnchor) -> BranchesLayout {
        BranchesLayout::new(pen, board.area, (board.left, self.rows.len()))
    }

    pub(super) fn is_title(&self, row: usize) -> bool {
        matches!(self.rows.get(row), Some(Row::Title(_)))
    }

    pub(super) fn selected_branch(&self) -> Option<(&str, bool)> {
        match self.rows.get(self.list.selected())? {
            Row::Branch { name, remote, .. } => Some((name, *remote)),
            Row::Title(_) => None,
        }
    }
}

/// Строки окошка по набранному `typed`.
pub(super) fn rows(vcs: &Vcs, checkout: bool, typed: &str) -> Vec<Row> {
    let names = match checkout {
        true => groups(&vcs.local_branches.locals, &vcs.remote_branches, typed),
        false => {
            let names = fuzzy::rank(&vcs.remote_branches, typed, false, MAX_REMOTE_BRANCHES);

            (names.into_iter())
                .map(|name| (name.clone(), Some(false)))
                .collect()
        }
    };
    let query = fuzzy::FuzzyQuery::new(typed);

    (names.into_iter())
        .map(|(label, remote)| match remote {
            None => Row::Title(label),
            Some(remote) => Row::Branch {
                matched_letters: (query.find(&label)).map_or(Vec::new(), |found| found.letters()),
                name: label,
                remote,
            },
        })
        .collect()
}

/// Группы окошка перехода для набранного `typed`: недавние (последние по коммиту локальные),
/// локальные по алфавиту, затем ветки origin, которых локально нет. Шапка группы - `None`,
/// у ветки - нет ли её локально.
fn groups(locals: &[String], origins: &[String], typed: &str) -> Vec<(String, Option<bool>)> {
    let fits = |name: &&String| fuzzy::find(typed, name).is_some();
    let recent: Vec<&String> = locals.iter().take(RECENT).filter(fits).collect();
    let mut local: Vec<&String> = locals.iter().filter(fits).collect();
    local.sort();
    let remote = origins.iter().filter(|name| !locals.contains(name));
    let remote: Vec<&String> = remote.filter(fits).collect();
    let counts = (local.len(), remote.len());
    let mut rows = Vec::new();
    for (title, names, far) in [
        (t(Words::Recent).to_owned(), recent, false),
        (Phrase::Locals(counts.0).to_string(), local, false),
        (format!("origin · {}", counts.1), remote, true),
    ] {
        if names.is_empty() {
            continue;
        }
        rows.push((title, None));
        rows.extend(names.into_iter().map(|name| (name.clone(), Some(far))));
    }

    rows
}

/// Сказанное git; отказ - `None`.
pub(super) fn output_or_none(answer: Answer<GitOutput>) -> Option<String> {
    match answer {
        Answer::Cached(GitOutput(said)) | Answer::Fresh(GitOutput(said)) => said,
        Answer::Failed => None,
    }
}
