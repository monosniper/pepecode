//! Сообщения `Viewers`: ввод над видом вкладки и предпросмотром справа, ответы своих потоков
//! чтения вида и разбора предпросмотра.

use std::{path::PathBuf, sync::Arc};

use pepe_ui::{keys::Act, paint::ZoomButton, picture::Picture};

use crate::app::ask::{Message, Ticket};
use pepe_lib::editor::scroll::WheelInput;
use pepe_lib::viewers::{archive::Listing, preview::Preview, preview_images::Images};

/// Сообщение просмотрщикам.
#[derive(Debug)]
pub(crate) enum ViewersMsg {
    /// Действие слоя `Viewer` у показанного вида: масштаб картинки, распаковка архива, листание
    /// архива и PDF.
    Act(Act),
    /// Нажатие на цель вида показанной вкладки; `at` - точка окна.
    Press { target: ViewTarget, at: (f64, f64) },
    /// Картинку тянут: указатель в точке окна `at`.
    Pan { at: (f64, f64) },
    /// Колесо над видом вкладки панели `pane`; `at` - точка окна.
    Wheel {
        pane: Pane,
        at: (f64, f64),
        wheel: WheelInput,
    },
    /// Картинка прочитана либо текст ошибки.
    Decoded {
        path: PathBuf,
        picture: Result<Picture, String>,
    },
    /// Кадр-превью видео и строка сведений о нём либо текст ошибки.
    Video {
        path: PathBuf,
        frame: Result<Picture, String>,
        info: String,
    },
    /// PDF разобран чтением номер `read`: размеры страниц в пунктах либо текст ошибки.
    PdfOpened {
        path: PathBuf,
        read: u64,
        pages: Result<Vec<(f32, f32)>, String>,
    },
    /// Страница или миниатюра PDF нарисована.
    PdfPage {
        path: PathBuf,
        job: Job,
        picture: Arc<Picture>,
    },
    /// Содержимое архива прочитано либо текст ошибки; `target` - имя места распаковки.
    ArchiveListed {
        path: PathBuf,
        listing: Result<Listing, String>,
        target: String,
    },
    /// Распаковка кончилась: место распакованного либо текст ошибки; `next` - имя места
    /// следующей распаковки.
    Unpacked {
        path: PathBuf,
        done: Result<PathBuf, String>,
        next: String,
    },
    /// Нажатие левой кнопки над предпросмотром Markdown в точке окна `at`; `link` - номер
    /// ссылки кадра под нажатием.
    PreviewPress { at: (f64, f64), link: Option<usize> },
    /// Указатель в точке окна `at` при протяжке выделения в предпросмотре.
    PreviewDrag { at: (f64, f64) },
    /// Левая кнопка отпущена: протяжка в предпросмотре кончилась.
    Release,
    /// Нажатие мимо предпросмотра: его выделение и фокус сняты.
    PreviewLeave,
    /// Ctrl+C у предпросмотра Markdown с фокусом: выделенное в нём - в буфер обмена.
    Copy,
    /// Предпросмотр справа включён или выключен.
    TogglePreview,
    /// Текст номер `revision` файла `path` разобран для предпросмотра (`None` - разбор упал);
    /// `images` - кэш картинок разбора, он идёт следующему.
    Previewed {
        path: PathBuf,
        revision: u64,
        preview: Option<Preview>,
        images: Images,
    },
    /// Ответ `Need` о недостающей программе или `Board` о копии.
    Answered(Ticket, crate::app::Answer),
}

impl Message for ViewersMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(ViewersMsg::Answered(ticket, answer))
    }
}

/// Цель вида под нажатием.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ViewTarget {
    /// Кнопка проигрывателя на кадре видео.
    Play,
    /// Кнопка проигрывателя в полосе над видом.
    Player,
    /// Кнопка масштаба картинки.
    Zoom(ZoomButton),
    /// Сама картинка: начало протяжки.
    Picture,
    /// Кнопка распаковки архива.
    Unpack,
    /// Миниатюра страницы PDF.
    Thumb(usize),
}

/// Панель вида: с клавишами (`Shown.path`) или другая (`Shown.other`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pane {
    Own,
    Other,
}

/// Просьба нарисовать страницу `page` шириной `width` пикселей: для документа или для полосы
/// миниатюр (`thumb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Job {
    pub(crate) page: usize,
    pub(crate) width: usize,
    pub(crate) thumb: bool,
}
