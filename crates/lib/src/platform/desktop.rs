//! Службы рабочего стола крейтами, без внешних программ: выбор папки (`rfd`), открыть файл или
//! ссылку программой по умолчанию (`open`), корзина и возврат из неё (`trash`), шрифты системы
//! (`fontdb` из `cosmic-text`).

use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::text::{Phrase, Text, t};

/// Показывает системный диалог выбора каталога и ждёт ответа: вызывать не из UI-потока.
/// `None` - каталог не выбран. Путь приводится к каноническому, как путь из командной строки.
pub fn choose_folder() -> Option<PathBuf> {
    let chosen = rfd::FileDialog::new()
        .set_title(t(Text::OpenFolder))
        .pick_folder()?;

    fs::canonicalize(chosen).ok().filter(|path| path.is_dir())
}

/// Шрифты системы - каталоги шрифтов ОС по правилам `fontdb`: читает заголовки всех файлов
/// шрифтов, вызывать не из UI-потока.
pub fn system_fonts() -> pepe_ui::draw::base::FontBase {
    let mut fonts = pepe_ui::draw::base::FontBase::new();
    fonts.load_system_fonts();

    fonts
}

/// Открывает `target` (файл или ссылку) программой по умолчанию, не ожидая её.
pub fn open(target: &OsStr) -> Result<(), String> {
    open::that_detached_with_timeout(target, Duration::ZERO).map_err(|error| error.to_string())
}

/// Убирает `path` в корзину; возвращает метку для `restore`, если корзина её даёт.
pub fn trash(path: &Path) -> Result<Option<OsString>, String> {
    let before = trashed(path);
    trash::delete(path).map_err(|reason| {
        Phrase::TrashFailed {
            path: &path.display(),
            reason: &reason,
        }
        .to_string()
    })?;

    Ok(trashed(path).into_iter().find(|id| !before.contains(id)))
}

/// Метки в корзине того, что лежало в `path`.
#[cfg(not(target_os = "macos"))]
fn trashed(path: &Path) -> Vec<OsString> {
    let real = (path.parent().and_then(|dir| fs::canonicalize(dir).ok()))
        .zip(path.file_name())
        .map(|(dir, name)| dir.join(name));
    let listed = trash::os_limited::list().unwrap_or_default();

    (listed.into_iter())
        .filter(|item| {
            let from = item.original_path();
            from == path || Some(&from) == real.as_ref()
        })
        .map(|item| item.id)
        .collect()
}

/// Возвращает из корзины то, что лежит в ней с меткой `id`, на прежнее место.
#[cfg(not(target_os = "macos"))]
pub fn restore(id: &OsStr) -> Result<(), String> {
    let listed = trash::os_limited::list().map_err(|error| error.to_string())?;
    let item = (listed.into_iter())
        .find(|item| item.id == id)
        .ok_or_else(|| id.to_string_lossy().into_owned())?;

    trash::os_limited::restore_all([item]).map_err(|error| error.to_string())
}

/// Корзина macOS не даёт ни списка, ни возврата.
#[cfg(target_os = "macos")]
fn trashed(_: &Path) -> Vec<OsString> {
    Vec::new()
}

#[cfg(target_os = "macos")]
pub fn restore(_: &OsStr) -> Result<(), String> {
    Err(t(Text::Unsupported).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trashed_file_comes_back_by_its_label() {
        if !crate::infra::util::machine_trash() {
            return;
        }
        let dir = crate::infra::util::TempDir::new("pepe-trash");
        let file = dir.join("gone.txt");
        fs::write(&file, "a").unwrap();
        let id = trash(&file).unwrap();
        assert!(!file.exists());
        restore(&id.expect("метка в корзине")).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "a");
    }
}
