//! Почему обновление не удалось.

use std::io;

use crate::{
    infra::failure::Failure,
    text::{Phrase, UiText},
};

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateError {
    /// В сборке нет открытого ключа выпусков.
    NotConfigured,
    /// Запущенная программа или команда `pepe` лежат не там, где установленные версии.
    NotInstalled,
    /// Нет связи с узлом.
    NoConnection(String),
    BadSignature,
    /// Описание подписано верно, но не разобрано.
    BadDescription,
    /// Архив не тот, что в описании.
    BadArchive,
    NoCurl,
    NoSpace,
    /// Каталог закрыт для записи; причина от системы.
    NoAccess(Failure),
    /// Новая версия не запустилась на этой системе.
    DoesNotStart(Failure),
    /// Другая установка долго не кончается.
    Busy,
    /// Загрузку отменили.
    Cancelled,
    Other(Failure),
}

impl From<io::Error> for UpdateError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => UpdateError::NoSpace,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                UpdateError::NoAccess(Failure::new(UiText::VersionsNotWritable, error))
            }
            _ => UpdateError::Other(error.into()),
        }
    }
}

/// Почему не вышло, без точки в конце.
impl From<UpdateError> for Failure {
    fn from(error: UpdateError) -> Self {
        let text = match error {
            UpdateError::NoConnection(host) => return Phrase::NoConnectionTo(host.into()).into(),
            UpdateError::NoAccess(failure) | UpdateError::Other(failure) => return failure,
            UpdateError::DoesNotStart(failure) => return failure.of(UiText::VersionDoesNotStart),
            UpdateError::NotConfigured => UiText::UpdatesNotConfigured,
            UpdateError::NotInstalled => UiText::NotInstalledVersion,
            UpdateError::BadSignature => UiText::BadUpdateSignature,
            UpdateError::BadDescription => UiText::BadUpdateDescription,
            UpdateError::BadArchive => UiText::ChecksumMismatch,
            UpdateError::NoCurl => UiText::NoCurl,
            UpdateError::NoSpace => UiText::NoDiskSpace,
            UpdateError::Busy => UiText::UpdateIsBusy,
            UpdateError::Cancelled => UiText::UpdateCancelled,
        };

        text.into()
    }
}
