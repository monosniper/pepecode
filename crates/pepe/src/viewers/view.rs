use std::path::PathBuf;

use pepe_ui::draw::base::Zoom;

use crate::exec::{Key, One, Part, input::K, view::AreaId, view::AreaRef};

/// Действия вида: масштаб картинки, распаковка и листание архива, листание PDF. Берутся у любого вида, как
/// строка слоя `Viewer` main: Enter на картинке и масштаб на архиве ничего не делают.
pub const ACTS: &[K] = &[
    K::ViewZoomIn,
    K::ViewZoomOut,
    K::ViewZoomToggle,
    K::ArchiveUnpack,
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
];

/// Область вида файла `path`.
pub fn view_area(path: PathBuf) -> AreaRef {
    AreaRef::new(Part::Viewers, AreaId::View(path))
}

/// Что показывает вид вкладки.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewedView {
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
        zoom: Option<Zoom>,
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
        strip: f64,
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

pub struct Viewed;

impl Key for Viewed {
    type Pub = One<super::Viewers>;
    type Id = PathBuf;
    type Value = ViewedView;
}
