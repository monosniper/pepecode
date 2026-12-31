use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::vcs::path::RepoPath;

use pepe_lib::vcs::{
    git::{self, Blames},
    history::FileCommit,
    merge_requests::RequestInfo,
    repository::Operation,
    status::StatusEntry,
    submodules::{self, Submodule},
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
        work::{Answer, DependsOn, Query, WorkQueue},
    },
    files::view::{FileDecorations, FileDecorationsView},
    system::GitAnswer,
};

/// Сколько ждать после изменения: изменения подряд дают один вопрос о состояниях файлов.
pub(crate) const STATUS_DELAY: Duration = Duration::from_millis(300);

/// Через сколько после прошлой проверки спросить сервер, нет ли в открытом запросе нового.
pub(crate) const REQUEST_CHECK_INTERVAL: Duration = Duration::from_secs(120);

/// Ширина колонки авторов при масштабе 1 и пределы, до которых её можно растянуть и сжать.
pub(crate) const AUTHORS_WIDTH: f32 = 160.0;
pub(crate) const AUTHORS_MIN: f32 = 80.0;
pub(super) const AUTHORS_MAX: f32 = 600.0;
/// Насколько в каждую сторону от правого края колонки её можно ухватить (при масштабе 1): половина
/// зазора между панелями. Поэтому область колонки заходит на столько же на текст.
pub(crate) const DIVIDER_GRAB_WIDTH: f32 = 3.0;

/// Подпись кнопки ветки в заголовке; пустая - открыт запрос на слияние или веток нет.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BranchLabelView {
    pub branch: String,
    /// С какого времени идёт переключение на эту ветку; `None` - она открыта.
    pub switching_since: Option<Instant>,
    /// Метки после имени.
    pub marks: Vec<HeadingMark>,
}

pub struct BranchLabel;

impl ViewType for BranchLabel {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = BranchLabelView;
}

/// По чему красятся имена файлов; `None`, если состояний нет.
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

    Some(NameColors {
        root,
        statuses: &**statuses,
        colors_folders,
    })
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

/// Колонка авторов включена: такая же стоит и во вкладке "Сравнение". Вида нет, если выключена.
pub struct AuthorsColumn;

impl ViewType for AuthorsColumn {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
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
    pub link: String,
    /// Последний показанный коммит запроса.
    pub head: String,
    /// Сколько на сервере коммитов новее; ноль - прежние убрали или заменили, `None` - нового нет.
    pub unseen_commit_count: Option<usize>,
    pub files: Arc<Vec<ReviewedFile>>,
    /// Директории, свёрнутые в списке файлов; `None` - список ещё не показывали.
    pub collapsed_folders: Option<BTreeSet<RepoPath>>,
}

pub struct OpenedRequest;

impl ViewType for OpenedRequest {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = OpenedRequestView;
}

/// Лежит ли `path` в копии просмотра открытого запроса: её только читают.
pub fn is_in_request(path: &Path, views: &ViewReader) -> bool {
    let request = views.read::<OpenedRequest>(&());

    request.is_some_and(|request| path.starts_with(&request.worktree))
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
    /// Подмодули вместе с вложенными.
    pub submodules: Arc<Vec<Submodule>>,
    /// Номер ответа git о состояниях: файл мог смениться, а его состояние остаться прежним.
    pub serial: u64,
}

pub struct Repository;

impl ViewType for Repository {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = RepositoryView;
}

/// Файл, каким он записан в коммите.
#[derive(Clone, Debug, PartialEq)]
pub struct CommittedFile {
    /// Корень рабочей копии.
    pub toplevel: PathBuf,
    /// Хеш коммита.
    pub commit: String,
    /// Путь файла в этом коммите от корня.
    pub name: RepoPath,
}

impl CommittedFile {
    /// Спрашивает git об авторах строк. Коммит не меняется, поэтому на сохранённый ответ git второй
    /// раз не запускают.
    fn blame_query(&self) -> Query<GitAnswer> {
        let CommittedFile {
            toplevel,
            commit,
            name,
        } = self.clone();
        let question = format!("blame {commit} {:?}", name.on_disk(&toplevel));

        Query::revalidating(
            WorkQueue::Git,
            (DependsOn::Nothing, question),
            move |system, known| {
                known.unwrap_or_else(|| {
                    let args = git::blame_args(Some(&commit), &name);

                    super::git_output(system, &toplevel, &args)
                })
            },
        )
    }
}

/// Авторы строк файла из коммита: о каком файле спросили и что ответил git.
#[derive(Debug, Default)]
pub struct CommittedBlames {
    file: Option<CommittedFile>,
    blames: Option<Arc<Blames>>,
}

impl CommittedBlames {
    /// Авторы строк файла `file`, о которых ещё не спросили; `None` - ничьи.
    pub fn of(file: Option<CommittedFile>) -> Self {
        CommittedBlames { file, blames: None }
    }

    pub fn is_of(&self, file: Option<&CommittedFile>) -> bool {
        self.file.as_ref() == file
    }

    /// Запрос об авторах; `None` - спрашивать не о чем.
    pub fn query(&self) -> Option<Query<GitAnswer>> {
        self.file.as_ref().map(CommittedFile::blame_query)
    }

    /// Те же авторы, когда пришёл ответ о файле `file`; `None` - git не ответил, или ответ о прежнем
    /// файле.
    pub fn answered(&self, file: &CommittedFile, answer: Answer<GitAnswer>) -> Option<Self> {
        let output = super::output_or_none(answer).filter(|_| self.is_of(Some(file)))?;

        Some(CommittedBlames {
            file: self.file.clone(),
            blames: Some(Arc::new(git::blame(&output))),
        })
    }

    /// `None` - ответа ещё нет.
    pub fn blames(&self) -> Option<&Arc<Blames>> {
        self.blames.as_ref()
    }
}

/// Репозиторий файла `path` - основной или подмодуль - и коммит, от которого считаются изменения.
/// `None` - файл не из рабочей копии или коммитов в ней нет.
pub fn compared_commit_of(path: &Path, views: &ViewReader) -> Option<ComparedCommitView> {
    let compared_commit = views.read::<ComparedCommit>(&())?;
    let repository = views.read::<Repository>(&());
    let submodule = repository.and_then(|it| submodules::containing(&it.submodules, path));

    match submodule {
        Some(submodule) => Some(ComparedCommitView {
            toplevel: submodule.root.clone(),
            commit: submodule.commit()?.to_owned(),
            is_review: false,
        }),
        None => Some(compared_commit.clone()),
    }
}

/// Имя, под которым файл подмодуля `path` лежит в последнем коммите подмодуля: у переименованного
/// оно прежнее. `None` - файл не в подмодуле.
pub fn old_name_in_submodule(path: &Path, views: &ViewReader) -> Option<RepoPath> {
    let submodule = submodules::containing(&views.read::<Repository>(&())?.submodules, path)?;
    let name = RepoPath::of(&submodule.root, path)?;
    let entry = submodule.entries().iter().find(|entry| entry.path == name);

    Some((entry.and_then(|entry| entry.original.clone())).unwrap_or(name))
}

/// Путь файла от корня его репозитория - основного или подмодуля, а вне их - от корня проекта;
/// `None` - он лежит вне проекта.
pub fn path_in_repository(path: &Path, views: &ViewReader) -> Option<RepoPath> {
    let repository = views.read::<Repository>(&());
    let root = repository.map(|repository| {
        let submodule = submodules::containing(&repository.submodules, path);

        submodule.map_or(&repository.toplevel, |submodule| &submodule.root)
    });
    let root = root.filter(|root| path.starts_with(root));

    RepoPath::of(root.or(views.project())?, path)
}

/// Файлы раскрытых директорий, вместо содержимого которых на диске лежат указатели Git LFS.
pub struct LfsPointers;

impl ViewType for LfsPointers {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ();
    type Value = Arc<BTreeSet<PathBuf>>;
}

/// Содержимое файла скачивается из Git LFS или ждёт очереди; вида нет - не скачивается.
#[derive(Clone, Debug, PartialEq)]
pub struct LfsPullView {
    pub percent: usize,
    /// Имя удалённого, с которого оно идёт.
    pub remote: String,
}

pub struct LfsPull;

impl ViewType for LfsPull {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = PathBuf;
    type Value = LfsPullView;
}

/// Идёт команда, которая меняет репозиторий, или загрузка перед ней; вида нет - очередь пуста.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunningGitWriteView {
    /// Команда ещё ничего не меняет, и её можно прервать.
    pub can_stop: bool,
}

pub struct RunningGitWrite;

impl ViewType for RunningGitWrite {
    type Publisher = SinglePublisher<super::Vcs>;
    type Id = ComponentId;
    type Value = RunningGitWriteView;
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
