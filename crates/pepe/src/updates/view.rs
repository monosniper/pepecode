use std::{ffi::OsString, time::Duration};

use pepe_lib::{
    files::untitled::is_untitled,
    updates::{changelog::Release, local_time::LocalTime},
};
use pepe_ui::text::Wording;

use crate::{
    exec::{
        ComponentId, SinglePublisher, ViewReader, ViewType,
        view::{AreaId, AreaKey},
    },
    panes::view::ShownFiles,
    system::{EMPTY_WINDOW_FLAG, REQUEST_FLAG},
    vcs::view::OpenedRequest,
};

/// Как часто редактор проверяет обновления сам.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// Чаще этого редактор сам не проверяет: недавний ответ берётся сохранённым.
pub const MIN_CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Плашка обновления.
pub const UPDATE_CARD: AreaKey = AreaKey {
    component: ComponentId::Updates,
    area: AreaId::UpdateCard,
};

/// Что происходит с обновлением редактора.
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateStatusView {
    /// В сборке нет открытого ключа выпусков: проверять нечем.
    NotConfigured,
    /// Программа собрана из исходников и обновляется новой сборкой.
    FromSources,
    /// Проверки ещё не было.
    NotChecked,
    Checking,
    Latest(CheckTime),
    /// Проверка по кнопке не удалась, с причиной с маленькой буквы.
    CheckFailed(Wording),
    Available {
        number: String,
        /// Изменения последней версии.
        changes: Vec<String>,
        /// Сколько изменений во всех версиях новее запущенной.
        change_count: usize,
    },
    /// Сколько байт из скольких скачано.
    Downloading {
        number: String,
        downloaded_size: usize,
        size: usize,
    },
    Installing(String),
    /// Версия установлена и включится после перезапуска.
    Ready {
        number: String,
        warning: RestartWarning,
    },
    /// Обновить не удалось, с причиной с маленькой буквы.
    UpdateFailed(Wording),
}

/// Когда проверяли; `None` во `time` - часы не прочитаны.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CheckTime {
    pub time: Option<LocalTime>,
    pub is_today: bool,
}

/// Чего лишит перезапуск.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RestartWarning {
    /// Вкладки и курсоры вернутся.
    Nothing,
    /// Это окно своих вкладок не хранит.
    Tabs,
}

/// Мегабайты, которыми меряется загрузка.
pub fn megabytes(bytes: usize) -> usize {
    bytes.div_ceil(1 << 20)
}

pub struct UpdateStatus;

impl ViewType for UpdateStatus {
    type Publisher = SinglePublisher<super::Updates>;
    type Id = ();
    type Value = UpdateStatusView;
}

/// Плашка и метка обновления.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateNoticeView {
    pub is_card_open: bool,
    /// Метка в строке статуса; `None` - её нет.
    pub mark: Option<UpdateMark>,
}

/// О чём напоминает метка.
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateMark {
    /// О версии с этим номером.
    Version(String),
    Restart,
}

pub struct UpdateNotice;

impl ViewType for UpdateNotice {
    type Publisher = SinglePublisher<super::Updates>;
    type Id = ();
    type Value = UpdateNoticeView;
}

/// Версии новее запущенной с их изменениями, новые сверху.
pub struct NewReleases;

impl ViewType for NewReleases {
    type Publisher = SinglePublisher<super::Updates>;
    type Id = ();
    type Value = Vec<Release>;
}

/// С чем открыть это окно снова; у окна без проекта - показанный файл, а без файла - просьба
/// открыть пустое окно.
pub fn restart_arguments(views: &ViewReader) -> Vec<OsString> {
    if let Some(request) = views.read::<OpenedRequest>(&()) {
        return vec![
            REQUEST_FLAG.into(),
            (&request.link).into(),
            (&request.home).into(),
        ];
    }
    let Some(root) = views.project() else {
        let shown_files = views.read::<ShownFiles>(&());

        let file = shown_files
            .and_then(|shown_files| shown_files.active())
            .filter(|path| !is_untitled(path));

        return vec![file.map_or(EMPTY_WINDOW_FLAG.into(), |path| path.into())];
    };

    vec![root.into()]
}
