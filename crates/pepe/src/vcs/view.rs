use std::path::PathBuf;

use pepe_ui::draw::NameColors;

use crate::{
    config::view::ChangedFoldersSetting,
    exec::{SinglePublisher, ViewReader, ViewType},
    files::view::{FileDecorations, FileDecorationsView},
};

/// Подпись кнопки ветки в заголовке: текущая ветка, в окне просмотра - что просматривается.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BranchLabelView {
    pub branch: String,
    /// Окно просмотра: ветку не сменить.
    pub review: bool,
}

pub struct BranchLabel;

impl ViewType for BranchLabel {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = BranchLabelView;
}

/// Чем красить имена файлов; `None` - красить некому.
pub fn names<'a>(views: &ViewReader<'a>) -> Option<NameColors<'a>> {
    let painted = views
        .ids::<FileDecorations>()
        .filter_map(|id| views.read::<FileDecorations>(id));
    let (root, statuses) = painted
        .filter_map(|paint| match paint {
            FileDecorationsView::Git { root, statuses } => Some((root, statuses)),
            FileDecorationsView::Problems(_) => None,
        })
        .next()?;

    let folders = views
        .read::<ChangedFoldersSetting>(&())
        .copied()
        .unwrap_or(true);

    Some((root.as_path(), &**statuses, folders))
}

/// Колонка авторов строк у показанного текста: её ширина при масштабе 1.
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

/// Ширина колонки в пикселях в панели шириной `room`: не больше её половины.
pub fn blame_column_width(authors: BlameColumnView, ui: f32, room: usize) -> usize {
    ((authors.width * ui) as usize).min(room / 2)
}

/// Идущий шаг подготовки окна просмотра (`branch_review::STEPS`); нет - она не идёт.
pub struct ReviewStep;

impl ViewType for ReviewStep {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = usize;
}
