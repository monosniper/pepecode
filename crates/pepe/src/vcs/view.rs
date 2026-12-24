use std::{path::PathBuf, sync::Arc, time::Duration};

use pepe_lib::vcs::{repository::Operation, status::StatusEntry};
use pepe_ui::draw::{NameColors, title::HeadingMark};

use crate::{
    config::view::ChangedFoldersSetting,
    exec::{SinglePublisher, ViewReader, ViewType},
    files::view::{FileDecorations, FileDecorationsView},
};

/// Сколько ждать после изменения: изменения подряд дают один вопрос о состояниях файлов.
pub(crate) const STATUS_DELAY: Duration = Duration::from_millis(300);

/// Ширина колонки авторов при масштабе 1 и пределы, до которых её можно растянуть и сжать.
pub(crate) const AUTHORS_WIDTH: f32 = 160.0;
pub(crate) const AUTHORS_MIN: f32 = 80.0;
pub(super) const AUTHORS_MAX: f32 = 600.0;
/// Насколько в каждую сторону от правого края колонки её можно ухватить (при масштабе 1): половина
/// зазора между панелями. Поэтому область колонки заходит на столько же на текст.
pub(crate) const DIVIDER_GRAB_WIDTH: f32 = 3.0;

/// Сколько показывается один кадр вращающегося значка работы.
pub(crate) const SPINNER_INTERVAL: Duration = Duration::from_millis(120);

/// Подпись кнопки ветки в заголовке: текущая ветка, а в окне просмотра - его название.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BranchLabelView {
    pub branch: String,
    /// Это окно просмотра: ветку в нём не сменить.
    pub review: bool,
    /// Метки после имени.
    pub marks: Vec<HeadingMark>,
}

/// Метки кнопки ветки.
pub fn heading_marks(label: Option<&BranchLabelView>) -> Vec<HeadingMark> {
    label.map_or(Vec::new(), |label| label.marks.clone())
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

/// С чем сравнивают открытые файлы: последний коммит, а в окне просмотра - ревизия, от которой
/// считают изменения. Вида нет, если сравнивать не с чем.
#[derive(Clone, Debug, PartialEq)]
pub struct ComparedCommitView {
    /// Корень рабочей копии.
    pub toplevel: PathBuf,
    pub commit: String,
    pub is_review: bool,
}

pub struct ComparedCommit;

impl ViewType for ComparedCommit {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = ComparedCommitView;
}

/// Репозиторий проекта, каким его видит git; вида нет, если репозитория нет или это окно просмотра.
#[derive(Clone, Debug, PartialEq)]
pub struct RepositoryView {
    /// Корень рабочей копии.
    pub toplevel: PathBuf,
    /// Каталог, где git хранит индекс и начатое слияние.
    pub git_dir: PathBuf,
    /// Открытая ветка; пустая строка - открыт отдельный коммит.
    pub branch: String,
    pub operation: Option<Operation>,
    /// Изменённые, новые и игнорируемые пути.
    pub entries: Arc<Vec<StatusEntry>>,
    /// Номер ответа git о состояниях: файл мог смениться, а его состояние остаться прежним.
    pub serial: u64,
}

pub struct Repository;

impl ViewType for Repository {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = RepositoryView;
}
