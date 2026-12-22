//! Службы рабочего стола, которые дают крейты без внешних программ: выбор папки (`rfd`), открытие
//! файла или ссылки программой по умолчанию (`open`), корзина и возврат из неё (`trash`), шрифты
//! системы (`fontdb` из `cosmic-text`).

use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::text::{Phrase, UiText, t};

/// Показывает системный диалог выбора каталога и ждёт ответа, поэтому вызывать её из UI-потока
/// нельзя. `None` - каталог не выбран. Путь приводится к каноническому, как и путь из командной
/// строки.
pub fn choose_folder() -> Option<PathBuf> {
    let folder = rfd::FileDialog::new()
        .set_title(t(UiText::OpenFolder))
        .pick_folder()?;

    fs::canonicalize(folder).ok().filter(|path| path.is_dir())
}

/// Читает шрифты системы из каталогов ОС по правилам `fontdb`. Читаются заголовки всех файлов
/// шрифтов, поэтому вызывать её из UI-потока нельзя.
pub fn system_fonts() -> pepe_ui::draw::FontDatabase {
    let mut fonts = pepe_ui::draw::FontDatabase::new();
    fonts.load_system_fonts();

    fonts
}

/// Открывает `target` (файл или ссылку) программой по умолчанию и не ждёт её завершения.
pub fn open(target: &OsStr) -> Result<(), String> {
    open::that_detached_with_timeout(target, Duration::ZERO).map_err(|error| error.to_string())
}

/// Убирает `path` в корзину; возвращает метку для `restore`, если корзина её даёт.
pub fn trash(path: &Path) -> Result<Option<OsString>, String> {
    let ids_before = trashed(path);
    trash::delete(path).map_err(|reason| {
        Phrase::TrashFailed {
            path: &path.display(),
            reason: &reason,
        }
        .to_string()
    })?;

    Ok(trashed(path)
        .into_iter()
        .find(|id| !ids_before.contains(id)))
}

/// Метки всех удалённых в корзину файлов, которые лежали по пути `path`.
#[cfg(not(target_os = "macos"))]
fn trashed(path: &Path) -> Vec<OsString> {
    let real_path = (path.parent().and_then(|dir| fs::canonicalize(dir).ok()))
        .zip(path.file_name())
        .map(|(dir, name)| dir.join(name));
    let items = trash::os_limited::list().unwrap_or_default();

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
pub fn restore(id: &OsStr) -> Result<(), String> {
    let items = trash::os_limited::list().map_err(|error| error.to_string())?;
    let item = (items.into_iter())
        .find(|item| item.id == id)
        .ok_or_else(|| id.to_string_lossy().into_owned())?;

    trash::os_limited::restore_all([item]).map_err(|error| error.to_string())
}

/// Корзина macOS не показывает свой список и не возвращает файлы.
#[cfg(target_os = "macos")]
fn trashed(_: &Path) -> Vec<OsString> {
    Vec::new()
}

#[cfg(target_os = "macos")]
pub fn restore(_: &OsStr) -> Result<(), String> {
    Err(t(UiText::Unsupported).into())
}
