//! Системное окно сохранения через xdg-desktop-portal (`FileChooser.SaveFile`).

use std::path::{Path, PathBuf};

use ashpd::{
    Error,
    desktop::{ResponseError, file_chooser::SelectedFiles},
};

use crate::{
    lsp,
    platform::SaveDialog,
    text::{UiText, t},
};

async fn ask(dialog: &SaveDialog) -> Result<Option<PathBuf>, Error> {
    let request = SelectedFiles::save_file()
        .title(t(UiText::SaveDialogTitle))
        .modal(true)
        .current_name(&*dialog.name)
        .current_folder::<&Path>(dialog.folder.as_deref())?;
    let selected = request.send().await?.response()?;

    Ok((selected.uris().first()).and_then(|uri| lsp::path(uri.as_str())))
}

/// Показывает системное окно сохранения и ждёт ответа, поэтому вызывать её из UI-потока нельзя.
/// `None` - пользователь отказался; ошибка - окно не открылось. О замене существующего файла
/// спрашивает само окно.
pub fn choose_save_path(dialog: &SaveDialog) -> Result<Option<PathBuf>, String> {
    match pollster::block_on(ask(dialog)) {
        Err(Error::Response(ResponseError::Cancelled)) => Ok(None),
        chosen => chosen.map_err(|error| error.to_string()),
    }
}
