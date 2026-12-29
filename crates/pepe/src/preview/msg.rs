use std::path::PathBuf;

use pepe_lib::{
    infra::failure::Failure,
    viewers::{preview::PreviewContent, preview_images::Images},
};

use crate::exec::work::Answer;

#[derive(Debug)]
pub enum PreviewMsg {
    /// Включить или выключить предпросмотр справа.
    Toggle,
    /// Разобран текст файла `path` ревизии `revision`. Картинки, прочитанные при разборе,
    /// пригодятся следующему.
    Parsed {
        path: PathBuf,
        revision: u64,
        answer: Answer<(PreviewContent, Images)>,
    },
    /// Браузер открыл ссылку `url` или не смог.
    Browsed {
        url: String,
        answer: Answer<Result<(), Failure>>,
    },
}
