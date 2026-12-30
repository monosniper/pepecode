use std::{path::PathBuf, sync::Arc};

use pepe_lib::{
    infra::failure::Failure,
    viewers::{archive::ArchiveContents, pdf::Document},
};
use pepe_ui::{markdown::Block, picture::Picture};

use crate::{
    exec::{Reply, work::Answer},
    requirements::msg::RequirementAnswer,
    system::UnpackedArchive,
};

/// Что сделать, когда недостающая программа найдётся или её установят.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AfterInstall {
    /// Прочитать файл заново. Если программа уже была, это не поможет, поэтому нужна установка.
    Reread,
    Unpack,
    /// Ничего: наличие программы видно по проверке окружения.
    Nothing,
}

#[derive(Debug)]
pub enum ViewersMsg {
    /// Картинка прочитана.
    Decoded {
        path: PathBuf,
        answer: Answer<Result<Picture, Failure>>,
    },
    /// Кадр видео и сведения о нём.
    VideoFrameReady {
        path: PathBuf,
        answer: Answer<Result<(Picture, String), Failure>>,
    },
    /// Содержимое архива и имя, под которым он распакуется.
    Listed {
        path: PathBuf,
        answer: Answer<(Result<ArchiveContents, Failure>, String)>,
    },
    /// Распаковка кончилась: куда распаковано и под каким именем распакуется следующий раз.
    Unpacked {
        path: PathBuf,
        answer: Answer<(Result<UnpackedArchive, Failure>, String)>,
    },
    /// Программа системы открыла файл или не смогла.
    Played {
        path: PathBuf,
        answer: Answer<Result<(), Failure>>,
    },
    /// Страница прочитана и разобрана.
    MarkdownRead {
        path: PathBuf,
        answer: Answer<Result<Arc<Vec<Block>>, Failure>>,
    },
    /// Браузер открыл ссылку страницы или не смог.
    LinkOpened(Answer<Result<(), Failure>>),
    /// PDF разобран.
    PdfParsed {
        path: PathBuf,
        answer: Answer<ParsedPdf>,
    },
    /// Нарисована страница или миниатюра PDF `document`; `None` - её нарисовать нельзя.
    PageReady {
        path: PathBuf,
        document: Document,
        job: PageRequest,
        answer: Answer<Option<Picture>>,
    },
    /// Выбран файл программы `git-lfs`; `None` - не выбран.
    ProgramChosen(Answer<Result<Option<PathBuf>, Failure>>),
    /// Ответ `Requirements` о недостающей программе.
    RequirementAnswered {
        path: PathBuf,
        retry: AfterInstall,
        reply: Reply<RequirementAnswer>,
    },
}

/// Разобранный PDF и размеры его страниц в пунктах или текст ошибки.
pub type ParsedPdf = Result<(Document, Vec<(f32, f32)>), Failure>;

/// Просьба нарисовать страницу `page` шириной `width` пикселей: для самого документа или для полосы
/// миниатюр (`thumb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageRequest {
    pub page: usize,
    pub width: usize,
    pub thumb: bool,
}
