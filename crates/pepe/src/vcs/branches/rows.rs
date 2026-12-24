//! Строки окошка веток для набранного текста и место окошка под кнопкой ветки.

use pepe_lib::search::fuzzy;
use pepe_ui::{
    draw::{
        PixelRect,
        parts::{BranchesLayout, Painter},
        title::{Heading, TitleBarLayout},
    },
    text::{Phrase, UiText, t},
};

use super::{Branches, Row};
use crate::{
    exec::{
        ViewReader,
        view::{Project, Window},
        work::Answer,
    },
    layout::view::WINDOW_BACKGROUND,
    system::GitOutput,
    vcs::{
        Vcs,
        view::{BranchLabel, BranchLabelView},
    },
};

/// Сколько последних по коммиту локальных веток стоит в группе "Недавние".
const RECENT: usize = 3;
/// Сколько веток origin показывает список выбора ветки для просмотра.
const MAX_REMOTE_BRANCHES: usize = 200;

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
    let project = views.read::<Project>(&())?.file_name()?.to_string_lossy();
    let branch = views
        .read::<BranchLabel>(&())
        .map_or("", |it: &BranchLabelView| it.branch.as_str());
    let (style, fonts) = (views.style(), views.fonts());
    let heading = Heading {
        project: &project,
        branch,
        checkout: true,
    };
    let measure = &mut |face, text: &str| fonts.width(face, text, style.scale);
    let left = TitleBarLayout::button_edges(measure, style.scale.ui, heading)[1].0;
    let area = PixelRect {
        left: 0,
        top: 0,
        width: window.width as usize,
        height: (window.height as usize).saturating_sub(top),
    };

    Some(BranchesAnchor { top, area, left })
}

impl Branches {
    pub(super) fn layout(&self, painter: &Painter, anchor: BranchesAnchor) -> BranchesLayout {
        BranchesLayout::new(painter, anchor.area, (anchor.left, self.rows.len()))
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

pub(super) fn rows(vcs: &Vcs, checkout: bool, typed: &str) -> Vec<Row> {
    let labels = match checkout {
        true => groups(&vcs.local_branches.locals, &vcs.remote_branches, typed),
        false => {
            let labels = fuzzy::rank(
                &vcs.remote_branches,
                typed,
                false,
                MAX_REMOTE_BRANCHES,
                &|| false,
            );

            (labels.into_iter())
                .map(|name| (name.clone(), Some(false)))
                .collect()
        }
    };
    let query = fuzzy::FuzzyQuery::new(typed);

    (labels.into_iter())
        .map(|(label, remote)| match remote {
            None => Row::Title(label),
            Some(remote) => Row::Branch {
                matched_letters: (query.find(&label))
                    .map_or(Vec::new(), |fuzzy_match| fuzzy_match.letters()),
                name: label,
                remote,
            },
        })
        .collect()
}

/// Строки окошка перехода, подходящие под `typed`: недавние (последние по коммиту локальные), все
/// локальные по алфавиту и ветки origin, которых нет локально. У шапки группы второе значение
/// `None`, у ветки - `true`, если локально её нет.
fn groups(locals: &[String], remotes: &[String], typed: &str) -> Vec<(String, Option<bool>)> {
    let matches_typed = |name: &&String| fuzzy::find(typed, name).is_some();
    let recent: Vec<&String> = locals.iter().take(RECENT).filter(matches_typed).collect();
    let mut local: Vec<&String> = locals.iter().filter(matches_typed).collect();
    local.sort();
    let remote_only = remotes.iter().filter(|name| !locals.contains(name));
    let remote: Vec<&String> = remote_only.filter(matches_typed).collect();
    let counts = (local.len(), remote.len());
    let mut rows = Vec::new();
    for (title, names, is_remote) in [
        (t(UiText::Recent).to_owned(), recent, false),
        (Phrase::Locals(counts.0).to_string(), local, false),
        (format!("origin · {}", counts.1), remote, true),
    ] {
        if names.is_empty() {
            continue;
        }
        rows.push((title, None));
        rows.extend(
            names
                .into_iter()
                .map(|name| (name.clone(), Some(is_remote))),
        );
    }

    rows
}

/// Вывод git; `None`, если команда не удалась или работа не исполнена.
pub(super) fn output_or_none(answer: Answer<GitOutput>) -> Option<String> {
    match answer {
        Answer::Cached(GitOutput(output)) | Answer::Fresh(GitOutput(output)) => output,
        Answer::Failed => None,
    }
}
