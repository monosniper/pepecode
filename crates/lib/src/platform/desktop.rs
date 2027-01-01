//! Службы рабочего стола, которые дают крейты без внешних программ: открытие файла или
//! ссылки программой по умолчанию (`open`), корзина и возврат из неё (`trash`), шрифты
//! системы (`fontdb` из `cosmic-text`).

use pepe_core::visible_path;
use std::{
    cell::OnceCell,
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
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

/// Открывает `target` (файл или ссылку) программой по умолчанию и не ждёт её завершения. Отказ
/// начинается словами `failure`.
pub fn open(target: &OsStr, failure: UiText) -> Result<(), Failure> {
    debug_log!("run", "открыть {}", target.display());
    open::that_detached_with_timeout(target, Duration::ZERO)
        .map_err(|error| Failure::from(error).of(failure))
}

/// Убирает `path` в корзину.
pub fn trash(path: &Path) -> Result<(), Failure> {
    trash::delete(path)
        .map_err(|error| Failure::new(Phrase::NotTrashed(shown(visible_path(path))), error))
}

/// Метки для `restorer` у только что убранных `paths`, по порядку. Список корзины читается один раз:
/// в нём бывают тысячи записей.
#[cfg(not(target_os = "macos"))]
pub fn trash_labels(paths: &[PathBuf]) -> Vec<Option<OsString>> {
    let items = trash::os_limited::list()
        .inspect_err(|error| log!("список корзины не прочитан, отмены удаления нет: {error}"))
        .unwrap_or_default();
    let mut labels_by_path: HashMap<PathBuf, Vec<OsString>> = HashMap::new();
    for item in items {
        let labels = labels_by_path.entry(item.original_path()).or_default();
        labels.push(item.id);
    }
    // Метка - путь файла со сведениями об убранном; у только что убранного он самый новый.
    let modified = |id: &&OsString| fs::metadata(id).and_then(|file| file.modified()).ok();
    let label = |path: &PathBuf| {
        let real_path = (path.parent().and_then(|dir| fs::canonicalize(dir).ok()))
            .zip(path.file_name())
            .map(|(dir, name)| dir.join(name))
            .filter(|real_path| real_path != path);
        let labels = [Some(path), real_path.as_ref()].into_iter().flatten();

        (labels.filter_map(|path| labels_by_path.get(path)).flatten())
            .max_by_key(modified)
            .cloned()
    };

    paths.iter().map(label).collect()
}

/// Возвращает файл с меткой из корзины на прежнее место. Список корзины читается один раз, при
/// первом возврате: в нём бывают тысячи записей.
#[cfg(not(target_os = "macos"))]
pub fn restorer() -> impl Fn(&OsStr) -> Result<(), RestoreError> {
    let failed =
        |error: trash::Error| RestoreError::Failed(Failure::new(UiText::SystemError, error));
    let known_items = OnceCell::new();

    move |id| {
        let items = match known_items.get() {
            Some(items) => items,
            None => {
                let items = trash::os_limited::list().map_err(failed)?;
                let by_label = items.into_iter().map(|item| (item.id.clone(), item));

                known_items.get_or_init(|| by_label.collect::<HashMap<_, _>>())
            }
        };
        let item = items.get(id).ok_or(RestoreError::Missing)?;

        trash::os_limited::restore_all([item.clone()]).map_err(failed)
    }
}

/// Корзина macOS не показывает свой список и не возвращает файлы.
#[cfg(target_os = "macos")]
pub fn trash_labels(paths: &[PathBuf]) -> Vec<Option<OsString>> {
    vec![None; paths.len()]
}

#[cfg(target_os = "macos")]
pub fn restorer() -> impl Fn(&OsStr) -> Result<(), RestoreError> {
    |_| Err(RestoreError::Failed(UiText::Unsupported.into()))
}
