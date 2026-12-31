use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use pepe_lib::vcs::path::RepoPath;

use pepe_lib::session::file_view_states::FileViewState;

use crate::{
    changes::view::UnfoldedLinesView,
    exec::{
        ComponentId, SinglePublisher, ViewType,
        view::{AreaId, AreaKey},
    },
    vcs::msg::PanelView,
};

/// Не чаще чем раз в это время записываются окно и сеанс.
pub(crate) const SAVE_INTERVAL: Duration = Duration::from_secs(2);
/// Сколько после последней правки ждёт запись аварийной копии.
pub(crate) const COPY_DELAY: Duration = Duration::from_millis(1500);
/// Дольше этого правка без копии не остаётся, даже если набирают без остановок.
pub(crate) const MAX_COPY_DELAY: Duration = Duration::from_secs(10);
/// Через сколько пишется снова аварийная копия, которая не записалась.
pub(crate) const COPY_RETRY_DELAY: Duration = Duration::from_secs(30);
/// Для скольких закрытых файлов проекта хранится место.
pub(crate) const MAX_REMEMBERED_FILES: usize = 500;

/// Стартовый экран; виден на месте редактора, пока нет ни проекта, ни открытых файлов.
pub const WELCOME: AreaKey = AreaKey {
    component: ComponentId::Session,
    area: AreaId::Welcome,
};

/// Недавние проекты и номер выбранной строки стартового экрана; строка 0 - "Открыть директорию".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecentProjectsView {
    pub projects: Vec<(PathBuf, String)>,
    pub selected: usize,
}

pub struct RecentProjects;

impl ViewType for RecentProjects {
    type Publisher = SinglePublisher<super::Session>;
    type Id = ();
    type Value = RecentProjectsView;
}

/// Место, на котором закрыли файл: с ним он и откроется.
pub struct ClosedFileState;

impl ViewType for ClosedFileState {
    type Publisher = SinglePublisher<super::Session>;
    type Id = PathBuf;
    type Value = FileViewState;
}

/// Каким открытый запрос на слияние оставили в прошлый раз. У запроса, который ещё не смотрели, всё
/// пусто.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedReviewView {
    pub link: String,
    /// Встанет хотя бы одна вкладка.
    pub has_tabs: bool,
    /// Файл, показанный в активной панели.
    pub shown_path: Option<PathBuf>,
    /// Показанная вкладка панели файлов; `None` - дерево проекта или свёрнутая панель.
    pub panel: Option<PanelView>,
    /// Директории, свёрнутые в списке файлов запроса; `None` - список не показывали.
    pub collapsed_folders: Option<BTreeSet<RepoPath>>,
    /// Вкладки файлов, которые запрос менял.
    pub changed_tabs: BTreeSet<PathBuf>,
    /// Развёрнутые строки файлов, чьё сравнение показывали.
    pub unfolded: Arc<BTreeMap<PathBuf, UnfoldedLinesView>>,
}

/// Вид есть, когда просмотр прочитан, и до того, как запрос закроют.
pub struct SavedReview;

impl ViewType for SavedReview {
    type Publisher = SinglePublisher<super::Session>;
    type Id = ();
    type Value = SavedReviewView;
}
