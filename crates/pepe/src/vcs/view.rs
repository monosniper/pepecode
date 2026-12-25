use std::{path::PathBuf, sync::Arc, time::Duration};

use pepe_lib::vcs::{
    history::FileCommit, merge_requests::RequestInfo, repository::Operation, status::StatusEntry,
};
use pepe_ui::{
    draw::{NameColors, title::HeadingMark},
    text::UiText,
};

use crate::{
    config::view::ChangedFoldersSetting,
    diffs::msg::ComparedFile,
    exec::{
        ComponentId, SinglePublisher, ViewReader, ViewType,
        view::{AreaId, AreaKey},
    },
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

/// Уведомления git.
pub(crate) const TOASTS_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Toasts,
};

/// Подпись кнопки ветки в заголовке; пустая - открыт запрос на слияние или веток нет.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BranchLabelView {
    pub branch: String,
    /// Метки после имени.
    pub marks: Vec<HeadingMark>,
}

pub struct BranchLabel;

impl ViewType for BranchLabel {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = BranchLabelView;
}

/// Корень проекта, состояния его файлов и красить ли директории; `None`, если состояний нет.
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

/// Файл, который меняет запрос на слияние, и сколько в нём добавлено и удалено строк.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewedFile {
    pub file: ComparedFile,
    pub lines: (usize, usize),
}

/// Коммит запроса на слияние.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewedCommit {
    pub commit: FileCommit,
    pub lines: (usize, usize),
}

/// Запрос на слияние, открытый вместо рабочей копии; вида нет, если открыта она сама.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenedRequestView {
    pub number: u64,
    pub info: RequestInfo,
    /// Проект, который вернётся, когда запрос закроют.
    pub home: PathBuf,
    pub worktree: PathBuf,
    pub files: Arc<Vec<ReviewedFile>>,
}

pub struct OpenedRequest;

impl ViewType for OpenedRequest {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = OpenedRequestView;
}

/// С чем сравнивают открытые файлы: последний коммит, а у запроса на слияние - ревизия, от
/// которой считают его изменения. Вида нет, если сравнивать не с чем.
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

/// Репозиторий проекта, каким его видит git; вида нет, если репозитория нет или открыт запрос на
/// слияние.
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

/// Подпись кнопки, которая прерывает начатое действие.
pub fn abort_label(operation: Operation) -> UiText {
    match operation {
        Operation::Merge => UiText::AbortMerge,
        Operation::Rebase => UiText::AbortRebase,
        Operation::Am => UiText::AbortPatches,
        Operation::CherryPick => UiText::AbortPick,
        Operation::Revert => UiText::AbortRevert,
    }
}
