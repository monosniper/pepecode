use std::path::PathBuf;

use pepe_lib::updates::{Description, UpdateError, Version, local_time::LocalTime};

use crate::{
    exec::work::Answer,
    system::{UpdateSetup, WatchEvent},
};

#[derive(Debug)]
pub enum UpdatesMsg {
    /// Окно открыто, настройки прочитаны. `is_review` - это окно просмотра ветки: его вкладки сеанс
    /// не помнит.
    Start {
        is_review: bool,
    },
    /// Известно, откуда запущен редактор, и какую версию просили больше не показывать.
    Prepared(Answer<(UpdateSetup, Option<Version>)>),
    /// Проверить, не вышла ли новая версия: так просит кнопка.
    Check,
    Checked(Answer<CheckResult>),
    /// Скачать и поставить вышедшую версию.
    Update,
    /// Сколько байт скачано.
    Progress(usize),
    Downloaded(Answer<Result<PathBuf, UpdateError>>),
    Installed(Answer<Result<(), UpdateError>>),
    /// Прервать загрузку.
    Cancel,
    /// Закрыть окно и открыть его установленной версией.
    Restart,
    /// Показать вкладкой, что нового в вышедшей версии.
    OpenNews,
    /// Показать вкладкой список изменений запущенной версии и всех прежних.
    OpenChangelog,
    /// Файл вкладки записан.
    PageWritten(Answer<Result<PathBuf, String>>),
    /// Убрать плашку: дальше о версии напоминает метка в строке статуса.
    Postpone,
    /// Показать плашку, а показанную убрать: нажатие на метку.
    ToggleCard,
    /// В каталоге версий что-то сменилось.
    VersionsChanged(WatchEvent),
    /// На какую версию теперь ведёт команда `pepe`.
    Linked(Answer<Option<Version>>),
    /// Файл состояния записан.
    Stored,
}

/// Удавшаяся проверка.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedUpdate {
    pub description: Description,
    /// Версия, на которую ведёт команда `pepe`.
    pub linked: Option<Version>,
    /// Когда описание получено; `None` - часы не прочитаны.
    pub at: Option<LocalTime>,
    /// Который час был у проверки; отличается от `at`, если описание взято сохранённым.
    pub now: Option<LocalTime>,
}

pub type CheckResult = Result<Box<CheckedUpdate>, UpdateError>;
