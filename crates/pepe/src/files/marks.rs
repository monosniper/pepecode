//! Метки строк дерева: подмодули с их состоянием и файлы Git LFS без содержимого. Здесь же
//! подсказка о подмодуле.

use std::{path::Path, sync::Arc};

use pepe_lib::vcs::submodules::{self, Submodule, short_hash};
use pepe_ui::{
    draw::{
        Icon,
        parts::{CardLine, CardTone, NodeMark, TooltipCard, row_height, tree_row_left},
    },
    git_status::SubmoduleState,
    text::{UiText, t},
};

use super::{Files, view::TREE};
use crate::{
    exec::{
        ViewReader,
        input::{TooltipContent, TooltipText},
        view::{Point, Rect},
    },
    file_ops::view::NameField,
    vcs::view::{LfsPointers, Repository, path_in_repository},
};

/// Команда, которая скачивает подмодули.
const UPDATE_COMMAND: &str = "git submodule update --init";

pub(super) fn submodule<'a>(path: &Path, views: &ViewReader<'a>) -> Option<&'a Submodule> {
    submodules::at(&views.read::<Repository>(&())?.submodules, path)
}

pub(super) fn node_mark(path: &Path, views: &ViewReader) -> Option<NodeMark> {
    if let Some(submodule) = submodule(path, views) {
        return Some(NodeMark::Submodule(submodule.state()));
    }
    let pointers = views.read::<LfsPointers>(&())?;

    pointers.contains(path).then_some(NodeMark::LfsPointer)
}

/// Карточка подмодуля: адрес, записанный и текущий коммиты.
fn card(submodule: &Submodule, views: &ViewReader) -> TooltipCard {
    let state = submodule.state();
    let line = |label, value: &str, tone| CardLine {
        label: t(label),
        value: value.to_owned(),
        tone,
    };
    let (current, tone) = match (submodule.commit(), state) {
        (Some(commit), SubmoduleState::Shifted) => (short_hash(commit), CardTone::Changed),
        (Some(commit), _) => (short_hash(commit), CardTone::Code),
        (None, SubmoduleState::Missing) => (t(UiText::SubmoduleNoCommit), CardTone::Absent),
        (None, _) => (t(UiText::SubmoduleUnknownCommit), CardTone::Absent),
    };

    TooltipCard {
        icon: Icon::LogoGit,
        title: (
            t(UiText::SubmoduleTitle),
            path_in_repository(&submodule.root, views)
                .map_or_else(String::new, |path| path.shown().into_text()),
        ),
        aside: t(match state {
            SubmoduleState::Recorded => UiText::SubmoduleRecorded,
            SubmoduleState::Shifted => UiText::SubmoduleShifted,
            SubmoduleState::Missing => UiText::SubmoduleMissing,
            SubmoduleState::Unknown => UiText::SubmoduleUnknown,
        }),
        lines: vec![
            line(UiText::SubmoduleUrl, &submodule.url, CardTone::Code),
            line(
                UiText::SubmoduleRecordedCommit,
                short_hash(&submodule.recorded),
                CardTone::Code,
            ),
            line(UiText::SubmoduleCurrentCommit, current, tone),
        ],
        note: match state {
            SubmoduleState::Recorded => Vec::new(),
            SubmoduleState::Shifted => vec![(false, t(UiText::SubmoduleShiftNote))],
            SubmoduleState::Unknown => vec![(false, t(UiText::SubmoduleUnknownNote))],
            SubmoduleState::Missing => vec![
                (false, t(UiText::SubmoduleMissingNote)),
                (false, " "),
                (true, UPDATE_COMMAND),
                (false, " "),
                (false, t(UiText::SubmoduleMissingNoteEnd)),
            ],
        },
    }
}

impl Files {
    /// Подсказка о подмодуле в строке `row` под точкой `at`.
    pub(super) fn submodule_tooltip(
        &self,
        row: usize,
        at: Point,
        views: &ViewReader,
    ) -> Option<TooltipContent> {
        // Пока правят имя, строки сдвинуты полем, и подсказка закрыла бы его.
        if views.read::<NameField>(&()).is_some() || self.pressed_rows.is_some() {
            return None;
        }
        let node = self.tree.get(&())?.tree.nodes().get(row)?;
        let submodule = submodule(&node.path, views)?;
        let tree_rect = views.place(&TREE)?.1.rect;
        let (scale, height) = (
            views.style().scale,
            row_height(views.style().scale.ui) as f64,
        );
        let left = f64::from(tree_row_left(scale, node.depth));
        // Верх строки: дерево стоит в целых строках от своей прокрутки.
        let scroll_top = self.tree.get(&())?.scroll.top();
        let top = tree_rect.y + (row as f64 - scroll_top) * height;
        let anchor = Rect::new(tree_rect.x + left, top, tree_rect.width - left, height);

        anchor
            .contains(Point { x: anchor.x, ..at })
            .then(|| TooltipContent {
                text: TooltipText::Card(Arc::new(card(submodule, views))),
                anchor,
            })
    }
}
