use std::path::PathBuf;

use pepe_lib::viewers::{preview::PreviewContent, preview_images::Images};

use crate::exec::work::Answer;

#[derive(Debug)]
pub enum PreviewMsg {
    /// Предпросмотр справа включён или выключен.
    Toggle,
    /// Текст номер `revision` файла `path` разобран; картинки разбора идут следующему.
    Parsed {
        path: PathBuf,
        revision: u64,
        answer: Answer<(PreviewContent, Images)>,
    },
    /// Ссылка открыта браузером или нет.
    Browsed {
        url: String,
        answer: Answer<Result<(), String>>,
    },
}
