use std::path::PathBuf;

use pepe_ui::draw::NameColors;

use crate::{
    config::view::ChangedFoldersSetting,
    exec::{SinglePublisher, ViewReader, ViewType},
    files::view::{FileDecorations, FileDecorationsView},
};

/// Подпись кнопки ветки в заголовке: текущая ветка, а в окне просмотра - его название.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BranchLabelView {
    pub branch: String,
    /// Это окно просмотра: ветку в нём не сменить.
    pub review: bool,
}

pub struct BranchLabel;

impl ViewType for BranchLabel {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = BranchLabelView;
}

/// Корень проекта, состояния его файлов и красить ли папки; `None`, если состояний нет.
pub fn names<'a>(views: &ViewReader<'a>) -> Option<NameColors<'a>> {
    let decorations = views
        .ids::<FileDecorations>()
        .filter_map(|id| views.read::<FileDecorations>(id));
    let (root, statuses) = decorations
        .filter_map(|decorations| match decorations {
            FileDecorationsView::Git { root, statuses } => Some((root, statuses)),
            FileDecorationsView::Problems(_) => None,
        })
        .next()?;

    let colors_folders = views
        .read::<ChangedFoldersSetting>(&())
        .copied()
        .unwrap_or(true);

    Some((root.as_path(), &**statuses, colors_folders))
}

/// Ширина колонки авторов строк у показанного текста, при масштабе 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlameColumnView {
    pub width: f32,
}

pub struct BlameColumn;

impl ViewType for BlameColumn {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = PathBuf;
    type Value = BlameColumnView;
}

/// Ширина колонки в пикселях: не больше половины ширины панели `pane_width`.
pub fn blame_column_width(column: BlameColumnView, ui: f32, pane_width: usize) -> usize {
    ((column.width * ui) as usize).min(pane_width / 2)
}

/// Номер идущего шага подготовки окна просмотра (`branch_review::STEPS`); вида нет - подготовка не
/// идёт.
pub struct ReviewStep;

impl ViewType for ReviewStep {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = usize;
}
