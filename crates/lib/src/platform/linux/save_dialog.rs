//! Системное окно сохранения через xdg-desktop-portal (`FileChooser.SaveFile`).

use std::path::{Path, PathBuf};

use ashpd::{
    Error,
    desktop::{ResponseError, file_chooser::SelectedFiles},
};

use crate::{
    lsp,
    platform::SaveDialog,
    text::{Phrase, UiText, t},
};

async fn ask(dialog: &SaveDialog) -> Result<Option<PathBuf>, Error> {
    let request = SelectedFiles::save_file()
        .title(t(UiText::SaveDialogTitle))
        .modal(true)
        .current_name(&*dialog.name)
        .current_folder::<&Path>(dialog.folder.as_deref())?;
    let response = request.send().await?.response()?;

    Ok((response.uris().first()).and_then(|uri| lsp::path(uri.as_str())))
}

/// Служба, которая открывает окно.
const SERVICE: &str = "xdg-desktop-portal";

/// Показывает системное окно сохранения и ждёт ответа, поэтому вызывать её из UI-потока нельзя.
/// `None` - пользователь отказался; ошибка - окно не открылось. О замене существующего файла
/// спрашивает само окно.
pub fn choose_save_path(dialog: &SaveDialog) -> Result<Option<PathBuf>, String> {
    match pollster::block_on(ask(dialog)) {
        Err(Error::Response(ResponseError::Cancelled)) => Ok(None),
        answer => answer.map_err(|error| failure(&error)),
    }
}

/// Почему окно не открылось и что для него нужно.
fn failure(error: &dyn std::fmt::Display) -> String {
    let service = &SERVICE;

    Phrase::NeedsService { service, error }.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_portal_is_named() {
        assert_eq!(
            Phrase::NoSaveDialog(&failure(&"нет службы")).to_string(),
            "системное окно сохранения не открылось, нужен xdg-desktop-portal: нет службы"
        );
    }
}
