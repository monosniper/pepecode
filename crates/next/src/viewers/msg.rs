use std::path::PathBuf;

use pepe_lib::viewers::archive::Listing;
use pepe_ui::picture::Picture;

use crate::{exec::Reply, exec::work::Answer, need::msg::Answer as Needed};

/// Что сделать, когда недостающая программа есть или поставлена.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Retry {
    /// Прочитать вид заново: только после установки.
    Reread,
    Unpack,
}

#[derive(Debug)]
pub enum ViewersMsg {
    /// Картинка прочитана.
    Decoded {
        path: PathBuf,
        answer: Answer<Result<Picture, String>>,
    },
    /// Кадр видео и сведения о нём.
    Framed {
        path: PathBuf,
        answer: Answer<Result<(Picture, String), String>>,
    },
    /// Содержимое архива и имя места распаковки.
    Listed {
        path: PathBuf,
        answer: Answer<(Result<Listing, String>, String)>,
    },
    /// Распаковка кончилась: место распакованного и имя места следующей.
    Unpacked {
        path: PathBuf,
        answer: Answer<(Result<PathBuf, String>, String)>,
    },
    /// Файл открыт программой системы или нет.
    Played {
        path: PathBuf,
        answer: Answer<Result<(), String>>,
    },
    /// Ответ `Need` о недостающей программе.
    Needed {
        path: PathBuf,
        retry: Retry,
        reply: Reply<Needed>,
    },
}
