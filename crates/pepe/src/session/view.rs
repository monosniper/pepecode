use std::{path::PathBuf, time::Duration};

use pepe_lib::session::file_view_states::FileViewState;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaKey},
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
