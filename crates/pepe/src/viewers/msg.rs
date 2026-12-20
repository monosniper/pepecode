use std::path::PathBuf;

use pepe_lib::viewers::{archive::Listing, pdf::Document};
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
    /// PDF разобран: документ и размеры страниц в пунктах.
    Opened {
        path: PathBuf,
        answer: Answer<Opened>,
    },
    /// Страница или миниатюра PDF `document` нарисована; `None` - не нарисовать.
    Paged {
        path: PathBuf,
        document: Document,
        job: Job,
        answer: Answer<Option<Picture>>,
    },
    /// Ответ `Need` о недостающей программе.
    Needed {
        path: PathBuf,
        retry: Retry,
        reply: Reply<Needed>,
    },
}

/// Разобранный PDF и размеры его страниц в пунктах либо отказ словами.
pub type Opened = Result<(Document, Vec<(f32, f32)>), String>;

/// Просьба нарисовать страницу `page` шириной `width` пикселей: для документа или для полосы
/// миниатюр (`thumb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Job {
    pub page: usize,
    pub width: usize,
    pub thumb: bool,
}
