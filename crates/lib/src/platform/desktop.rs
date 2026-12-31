//! Службы рабочего стола, которые дают крейты без внешних программ: открытие файла или
//! ссылки программой по умолчанию (`open`), корзина и возврат из неё (`trash`), шрифты
//! системы (`fontdb` из `cosmic-text`).

use pepe_core::visible_path;
use std::{
    ffi::{OsStr, OsString},
    fs,
    path::Path,
    time::Duration,
};

use crate::{
    files::RestoreError,
    infra::failure::Failure,
    text::{Phrase, UiText, shown},
};

/// Читает шрифты системы из каталогов ОС по правилам `fontdb`. Читаются заголовки всех файлов
/// шрифтов, поэтому вызывать её из UI-потока нельзя.
pub fn system_fonts() -> pepe_ui::draw::FontDatabase {
    let mut fonts = pepe_ui::draw::FontDatabase::new();
    fonts.load_system_fonts();

    fonts
}

/// Открывает `target` (файл или ссылку) программой по умолчанию и не ждёт её завершения.
pub fn open(target: &OsStr) -> Result<(), Failure> {
    debug_log!("run", "открыть {}", target.display());
    open::that_detached_with_timeout(target, Duration::ZERO)
        .map_err(|error| Failure::from(error).of(UiText::LinkNotOpened))
}

/// Убирает `path` в корзину; возвращает метку для `restore`, если корзина её даёт.
pub fn trash(path: &Path) -> Result<Option<OsString>, Failure> {
    trash::delete(path)
        .map_err(|error| Failure::new(Phrase::NotTrashed(shown(visible_path(path))), error))?;

    // Метка - путь файла со сведениями об убранном; у только что убранного он самый новый.
    let modified = |id: &OsString| fs::metadata(id).and_then(|file| file.modified()).ok();

    Ok(trash_ids(path).into_iter().max_by_key(modified))
}

/// Метки всех удалённых в корзину файлов, которые лежали по пути `path`.
#[cfg(not(target_os = "macos"))]
fn trash_ids(path: &Path) -> Vec<OsString> {
    let real_path = (path.parent().and_then(|dir| fs::canonicalize(dir).ok()))
        .zip(path.file_name())
        .map(|(dir, name)| dir.join(name));
    let items = trash::os_limited::list()
        .inspect_err(|error| log!("список корзины не прочитан, отмены удаления нет: {error}"))
        .unwrap_or_default();

    (items.into_iter())
        .filter(|item| {
            let original_path = item.original_path();
            original_path == path || Some(&original_path) == real_path.as_ref()
        })
        .map(|item| item.id)
        .collect()
}

/// Возвращает файл с меткой `id` из корзины на прежнее место.
#[cfg(not(target_os = "macos"))]
pub fn restore(id: &OsStr) -> Result<(), RestoreError> {
    let failed =
        |error: trash::Error| RestoreError::Failed(Failure::new(UiText::SystemError, error));
    let items = trash::os_limited::list().map_err(failed)?;
    let item = (items.into_iter())
        .find(|item| item.id == id)
        .ok_or(RestoreError::Missing)?;

    trash::os_limited::restore_all([item]).map_err(failed)
}

/// Корзина macOS не показывает свой список и не возвращает файлы.
#[cfg(target_os = "macos")]
fn trash_ids(_: &Path) -> Vec<OsString> {
    Vec::new()
}

#[cfg(target_os = "macos")]
pub fn restore(_: &OsStr) -> Result<(), RestoreError> {
    Err(RestoreError::Failed(UiText::Unsupported.into()))
}
