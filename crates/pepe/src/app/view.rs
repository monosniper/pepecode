//! Вкладки, у которых вместо текста другой вид: картинка (и кадр видео), PDF, архив. Всё,
//! что о таком виде известно, лежит в одном месте по пути файла: закрытие и переименование
//! вкладки трогают одну запись.

use std::{path::Path, sync::Arc, time::Instant};

use super::{App, archives::ArchiveView, pdfview::PdfView};
use crate::{paint::Zoom, picture::Picture};

/// Вид вкладки вместо текста.
pub(super) enum View {
    Picture(PictureView),
    /// В коробке: вид PDF в разы крупнее остальных.
    Pdf(Box<PdfView>),
    Archive(ArchiveView),
}

/// Картинка во вкладке: сама картинка, масштаб (`None` - вписана целиком), начало анимации
/// и сведения о видео, если это его кадр.
pub(super) struct PictureView {
    pub(super) picture: Arc<Picture>,
    pub(super) zoom: Option<Zoom>,
    pub(super) since: Instant,
    pub(super) video: Option<String>,
}

impl PictureView {
    pub(super) fn new(picture: Picture) -> Self {
        Self {
            picture: Arc::new(picture),
            zoom: None,
            since: Instant::now(),
            video: None,
        }
    }
}

/// Картинка вкладки `path` среди видов `views`: для мест, где `self` уже занят по частям.
pub(super) fn picture_of<'a>(views: &'a Views, path: &Path) -> Option<&'a PictureView> {
    match views.get(path)? {
        View::Picture(view) => Some(view),
        _ => None,
    }
}

pub(super) fn pdf_of<'a>(views: &'a Views, path: &Path) -> Option<&'a PdfView> {
    match views.get(path)? {
        View::Pdf(view) => Some(view),
        _ => None,
    }
}

pub(super) fn archive_of<'a>(views: &'a Views, path: &Path) -> Option<&'a ArchiveView> {
    match views.get(path)? {
        View::Archive(view) => Some(view),
        _ => None,
    }
}

/// Виды вкладок по пути файла.
pub(super) type Views = std::collections::HashMap<std::path::PathBuf, View>;

impl App {
    pub(super) fn picture_view(&self, path: &Path) -> Option<&PictureView> {
        picture_of(&self.views, path)
    }

    pub(super) fn picture_view_mut(&mut self, path: &Path) -> Option<&mut PictureView> {
        match self.views.get_mut(path)? {
            View::Picture(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn pdf(&self, path: &Path) -> Option<&PdfView> {
        pdf_of(&self.views, path)
    }

    pub(super) fn pdf_mut(&mut self, path: &Path) -> Option<&mut PdfView> {
        match self.views.get_mut(path)? {
            View::Pdf(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn archive(&self, path: &Path) -> Option<&ArchiveView> {
        archive_of(&self.views, path)
    }

    pub(super) fn archive_mut(&mut self, path: &Path) -> Option<&mut ArchiveView> {
        match self.views.get_mut(path)? {
            View::Archive(view) => Some(view),
            _ => None,
        }
    }
}
