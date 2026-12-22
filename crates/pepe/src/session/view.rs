use std::{path::PathBuf, time::Duration};

use pepe_lib::session::file_view_states::FileViewState;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaKey},
};

/// Запись окна и сеанса - не раньше этого после прошлой, если были действия.
pub(crate) const SAVE_INTERVAL: Duration = Duration::from_secs(2);
/// Сколько закрытых файлов проекта помнят своё место.
pub(crate) const MAX_REMEMBERED_FILES: usize = 500;

/// Стартовый экран: на месте редактора, пока нет ни проекта, ни открытых файлов.
pub const WELCOME: AreaKey = AreaKey {
    component: ComponentId::Session,
    area: AreaId::Welcome,
};

/// Недавние проекты и выбранная строка стартового экрана: ноль - "Открыть папку".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecentProjectsView {
    /// Каталог и его подпись.
    pub projects: Vec<(PathBuf, String)>,
    pub selected: usize,
}

pub struct RecentProjects;

impl ViewType for RecentProjects {
    type Publisher = SinglePublisher<super::Session>;
    type Id = ();
    type Value = RecentProjectsView;
}

/// Место закрытого файла: с ним файл и открывается.
pub struct ClosedFileState;

impl ViewType for ClosedFileState {
    type Publisher = SinglePublisher<super::Session>;
    type Id = PathBuf;
    type Value = FileViewState;
}
