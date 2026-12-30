use pepe_lib::infra::failure::Failure;
use std::path::PathBuf;

use pepe_ui::draw::parts::ZoomState;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType, input::KeyAction, view::AreaId, view::AreaKey,
};

/// Действия просмотрщика: масштаб картинки, распаковка архива, листание архива и PDF. Список один
/// на все виды содержимого; действие, которое к содержимому не подходит, ничего не делает.
pub const ACTS: &[KeyAction] = &[
    KeyAction::ViewZoomIn,
    KeyAction::ViewZoomOut,
    KeyAction::ViewZoomToggle,
    KeyAction::ArchiveUnpack,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
];

/// Область просмотрщика файла `path`.
pub fn viewer_area(path: PathBuf) -> AreaKey {
    AreaKey::new(ComponentId::Viewers, AreaId::Viewer(path))
}

/// Что показывает вкладка, если это не текст.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewerContentView {
    /// Картинка читается.
    Reading,
    /// Надпись посреди вкладки: что сейчас происходит или что не удалось.
    Note {
        is_error: bool,
        title: String,
        detail: String,
    },
    /// Содержимое файла лежит в Git LFS, на диске - указатель.
    Lfs {
        /// Размер самого файла в байтах.
        size: u64,
        state: LfsStateView,
    },
    Picture {
        size: (usize, usize),
        frames: usize,
        /// Масштаб, заданный пользователем; `None` - картинка вписана целиком.
        zoom: Option<ZoomState>,
        /// Масштаб, с которым картинка нарисована; `None` - её нет на экране.
        scale: Option<f32>,
        /// Если это кадр видео, сведения о видео.
        video: Option<String>,
    },
    Pdf {
        /// Число страниц; `None` - документ ещё разбирается.
        pages: Option<usize>,
        /// Страница в середине видимой части.
        current: usize,
        /// Верх видимой части страниц и полосы миниатюр в строках, без учёта плавной прокрутки.
        top: f64,
        thumbnails_top: f64,
        /// Нарисованные страницы (номер и ширина) и номера нарисованных миниатюр: по ним сценарии
        /// проверяют, что рисуется только видимое.
        drawn_pages: Vec<(usize, usize)>,
        thumbs: Vec<usize>,
    },
    /// Страница с оформленным текстом.
    MarkdownPage {
        /// Сколько в ней блоков; `None` - ещё читается.
        blocks: Option<usize>,
        /// Верх видимой части в пикселях, без учёта плавной прокрутки.
        top: f64,
    },
    Archive {
        /// Сколько файлов в архиве или почему он не прочитан; `None` - список ещё читается.
        count: Option<Result<usize, Failure>>,
        /// Верх видимой части списка в строках.
        top: f64,
        /// Надпись на кнопке распаковки.
        button: String,
        unpacking: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfsStateView {
    /// Не скачан, скачать можно.
    Missing,
    /// Скачивается; сколько уже есть, в процентах.
    Pulling(usize),
    /// Скачать нечем: нет программы `git-lfs`.
    NoProgram,
}

pub struct ViewerContent;

impl ViewType for ViewerContent {
    type Publisher = SinglePublisher<super::Viewers>;
    type Id = PathBuf;
    type Value = ViewerContentView;
}
