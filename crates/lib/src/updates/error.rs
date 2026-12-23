//! Почему обновление не удалось.

use std::{fmt, io};

use crate::text::{Phrase, UiText, t};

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
    NoAccess(String),
    /// Новая версия не запустилась на этой системе.
    DoesNotStart(String),
    /// Другая установка долго не кончается.
    Busy,
    /// Загрузку отменили.
    Cancelled,
    Other(String),
}

impl From<io::Error> for UpdateError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => UpdateError::NoSpace,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                UpdateError::NoAccess(error.to_string())
            }
            _ => UpdateError::Other(error.to_string()),
        }
    }
}

/// Причина словами, без точки в конце.
impl fmt::Display for UpdateError {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        let text = match self {
            UpdateError::NotConfigured => UiText::UpdatesNotConfigured,
            UpdateError::NotInstalled => UiText::NotInstalledVersion,
            UpdateError::NoConnection(host) => {
                return write!(out, "{}", Phrase::NoConnectionTo(host));
            }
            UpdateError::BadSignature => UiText::BadUpdateSignature,
            UpdateError::BadDescription => UiText::BadUpdateDescription,
            UpdateError::BadArchive => UiText::ChecksumMismatch,
            UpdateError::NoCurl => UiText::NoCurl,
            UpdateError::NoSpace => UiText::NoDiskSpace,
            UpdateError::NoAccess(error) => {
                return write!(out, "{}", Phrase::VersionsNotWritable(error));
            }
            UpdateError::DoesNotStart(error) => {
                return write!(out, "{}", Phrase::VersionDoesNotStart(error));
            }
            UpdateError::Busy => UiText::UpdateIsBusy,
            UpdateError::Cancelled => UiText::UpdateCancelled,
            UpdateError::Other(error) => return out.write_str(error),
        };

        out.write_str(t(text))
    }
}
