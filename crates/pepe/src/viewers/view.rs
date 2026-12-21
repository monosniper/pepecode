use std::path::PathBuf;

use pepe_ui::draw::pen::ZoomState;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType, input::KeyAction, view::AreaId, view::AreaRef,
};

/// Действия вида: масштаб картинки, распаковка и листание архива, листание PDF. Берутся у любого
/// вида: Enter на картинке и масштаб на архиве ничего не делают.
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

/// Область вида файла `path`.
pub fn view_area(path: PathBuf) -> AreaRef {
    AreaRef::new(ComponentId::Viewers, AreaId::Viewer(path))
}

/// Что показывает вид вкладки.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewerContentView {
    /// Картинка читается.
    Reading,
    /// Надпись посреди вкладки: ход или отказ.
    Note {
        error: bool,
        title: String,
        detail: String,
    },
    Picture {
        size: (usize, usize),
        frames: usize,
        /// Заданный масштаб; `None` - вписана целиком.
        zoom: Option<ZoomState>,
        /// Действующий масштаб; `None` - вида нет на экране.
        scale: Option<f32>,
        /// Сведения о видео, если это его кадр.
        video: Option<String>,
    },
    Pdf {
        /// Страниц; `None` - документ разбирается.
        pages: Option<usize>,
        /// Страница посередине видимого.
        current: usize,
        /// Верх страниц и полосы миниатюр в строках - где они встанут.
        top: f64,
        thumbnails_top: f64,
        /// Нарисованные страницы - номер и ширина - и миниатюры.
        drawn: Vec<(usize, usize)>,
        thumbs: Vec<usize>,
    },
    Archive {
        /// Файлов в архиве; `None` - список читается, отказ - словами.
        count: Option<Result<usize, String>>,
        /// Верх видимого списка в строках.
        top: f64,
        /// Подпись кнопки распаковки.
        button: String,
        unpacking: bool,
    },
}

pub struct ViewerContent;

impl ViewType for ViewerContent {
    type Publisher = SinglePublisher<super::Viewers>;
    type Id = PathBuf;
    type Value = ViewerContentView;
}
