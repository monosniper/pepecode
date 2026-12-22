use std::path::PathBuf;

use pepe_lib::viewers::{archive::ArchiveContents, pdf::Document};
use pepe_ui::picture::Picture;

use crate::{exec::Reply, exec::work::Answer, requirements::msg::RequirementAnswer};

/// Что сделать, когда недостающая программа есть или поставлена.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AfterInstall {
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
    VideoFrameReady {
        path: PathBuf,
        answer: Answer<Result<(Picture, String), String>>,
    },
    /// Содержимое архива и имя места распаковки.
    Listed {
        path: PathBuf,
        answer: Answer<(Result<ArchiveContents, String>, String)>,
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
    PdfParsed {
        path: PathBuf,
        answer: Answer<ParsedPdf>,
    },
    /// Страница или миниатюра PDF `document` нарисована; `None` - не нарисовать.
    PageReady {
        path: PathBuf,
        document: Document,
        job: PageRequest,
        answer: Answer<Option<Picture>>,
    },
    /// Ответ `Requirements` о недостающей программе.
    RequirementAnswered {
        path: PathBuf,
        retry: AfterInstall,
        reply: Reply<RequirementAnswer>,
    },
}

/// Разобранный PDF и размеры его страниц в пунктах либо отказ словами.
pub type ParsedPdf = Result<(Document, Vec<(f32, f32)>), String>;

/// Просьба нарисовать страницу `page` шириной `width` пикселей: для документа или для полосы
/// миниатюр (`thumb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageRequest {
    pub page: usize,
    pub width: usize,
    pub thumb: bool,
}
