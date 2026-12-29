//! Системные окна выбора директории, программы и места для файла через xdg-desktop-portal
//! (`FileChooser`).

use std::{
    fmt::Display,
    fs,
    path::{Path, PathBuf},
};

use ashpd::{
    Error,
    desktop::{ResponseError, file_chooser::SelectedFiles},
};

use crate::{
    lsp,
    platform::SaveDialog,
    text::{Phrase, UiText, t},
};

fn first_path(files: &SelectedFiles) -> Option<PathBuf> {
    files.uris().first().and_then(|uri| lsp::path(uri.as_str()))
}

async fn ask_save_path(dialog: &SaveDialog) -> Result<Option<PathBuf>, Error> {
    let request = SelectedFiles::save_file()
        .title(t(UiText::SaveDialogTitle))
        .modal(true)
        .current_name(&*dialog.name)
        .current_folder::<&Path>(dialog.folder.as_deref())?;

    Ok(first_path(&request.send().await?.response()?))
}

async fn ask_folder() -> Result<Option<PathBuf>, Error> {
    let request = SelectedFiles::open_file()
        .title(t(UiText::OpenFolder))
        .modal(true)
        .directory(true);

    Ok(first_path(&request.send().await?.response()?))
}

async fn ask_program(program: &str) -> Result<Option<PathBuf>, Error> {
    let request = SelectedFiles::open_file()
        .title(&*Phrase::ChooseProgram(&program).to_string())
        .modal(true);

    Ok(first_path(&request.send().await?.response()?))
}

/// Служба, которая открывает окна.
const SERVICE: &str = "xdg-desktop-portal";

/// Почему окно не открылось и что для него нужно.
fn failure(error: &dyn Display) -> String {
    let service = &SERVICE;

    Phrase::NeedsService { service, error }.to_string()
}

/// Ответ окна: `None` - пользователь отказался; ошибка - окно не открылось.
fn answer(result: Result<Option<PathBuf>, Error>) -> Result<Option<PathBuf>, String> {
    match result {
        Err(Error::Response(ResponseError::Cancelled)) => Ok(None),
        result => result.map_err(|error| failure(&error)),
    }
}

/// Показывает системное окно сохранения и ждёт ответа, поэтому вызывать её из UI-потока нельзя.
/// `None` - пользователь отказался; ошибка - окно не открылось. О замене существующего файла
/// спрашивает само окно.
pub fn choose_save_path(dialog: &SaveDialog) -> Result<Option<PathBuf>, String> {
    let path = answer(pollster::block_on(ask_save_path(dialog)))?;

    Ok(path.map(canonical_target))
}

/// Показывает системное окно выбора директории и ждёт ответа, поэтому вызывать её из UI-потока
/// нельзя. `None` - пользователь отказался; ошибка - окно не открылось.
pub fn choose_folder() -> Result<Option<PathBuf>, String> {
    let folder = answer(pollster::block_on(ask_folder()))?;

    Ok(folder.map(canonical_target))
}

/// Показывает системное окно выбора файла программы `program` и ждёт ответа, поэтому вызывать её из
/// UI-потока нельзя. `None` - пользователь отказался; ошибка - окно не открылось.
pub fn choose_program(program: &str) -> Result<Option<PathBuf>, String> {
    answer(pollster::block_on(ask_program(program)))
}

/// Путь `path` без символических ссылок: по нему узнаётся уже открытый файл. Файла может ещё не
/// быть, тогда ссылки раскрываются в пути его каталога.
fn canonical_target(path: PathBuf) -> PathBuf {
    let in_real_folder = || {
        let folder = fs::canonicalize(path.parent()?).ok()?;

        Some(folder.join(path.file_name()?))
    };

    (fs::canonicalize(&path).ok())
        .or_else(in_real_folder)
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_portal_is_named() {
        let reason = failure(&"нет службы");
        assert_eq!(
            Phrase::NoSaveDialog(&reason).to_string(),
            "системное окно сохранения не открылось, нужен xdg-desktop-portal: нет службы"
        );
        assert_eq!(
            Phrase::NoFileDialog(&reason).to_string(),
            "системное окно выбора не открылось, нужен xdg-desktop-portal: нет службы"
        );
    }

    /// Тот же файл, выбранный через ссылку на его каталог, узнаётся.
    #[test]
    fn chosen_path_has_no_links() {
        let root = crate::infra::util::TempDir::new("save-link");
        let folder = fs::canonicalize(&*root).unwrap().join("папка");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.txt"), "").unwrap();
        crate::platform::symlink(&folder, root.join("ссылка")).unwrap();
        for name in ["a.txt", "новый.txt"] {
            let chosen = root.join("ссылка").join(name);
            assert_eq!(canonical_target(chosen), folder.join(name));
        }
        let missing = root.join("нет/a.txt");
        assert_eq!(canonical_target(missing.clone()), missing);
    }
}
