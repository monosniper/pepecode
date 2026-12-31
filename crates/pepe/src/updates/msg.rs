use std::path::PathBuf;

use pepe_lib::{
    infra::failure::Failure,
    updates::{Description, UpdateError, Version, local_time::LocalTime},
};
use pepe_ui::text::UiText;

use crate::{
    exec::work::Answer,
    system::{UpdateSetup, WatchEvent},
};

#[derive(Debug)]
pub enum UpdatesMsg {
    /// Окно открыто, настройки прочитаны.
    Start,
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
    PageWritten(UiText, Answer<Result<PathBuf, Failure>>),
    /// Убрать плашку: дальше о версии напоминает метка в строке статуса.
    Postpone,
    /// В каталоге версий что-то сменилось.
    VersionsChanged(WatchEvent),
    /// На какую версию теперь ведёт команда `pepe`.
    Linked(Answer<Option<Version>>),
    /// Который час: окно снова получило фокус.
    TimeRead(Answer<Option<LocalTime>>),
    /// Файл состояния записан.
    Stored,
}

/// Удавшаяся проверка.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedUpdate {
    pub description: Description,
    /// Версия, на которую ведёт команда `pepe`.
    pub linked_version: Option<Version>,
    /// Версия, плашку о которой убрали, в том числе в другом окне.
    pub postponed: Option<Version>,
    /// Когда описание получено; `None` - часы не прочитаны.
    pub at: Option<LocalTime>,
    /// Который час был у проверки; отличается от `at`, если описание взято сохранённым.
    pub now: Option<LocalTime>,
}

pub type CheckResult = Result<Box<CheckedUpdate>, UpdateError>;
