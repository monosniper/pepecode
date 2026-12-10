//! Состояние просмотрщиков: виды вкладок без текста по пути файла, показанный кадр анимации,
//! предпросмотр справа и очередь его разбора.

use crate::app::LangEvent;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    time::Instant,
};

use crate::app::{Component, Effects};

use crate::paint::{Icon, Notice};
use crate::text::{Text, t};
use crate::viewers::{View, ViewKind, archive_viewer::ArchiveView, pdf_viewer::PdfView};

pub(crate) struct Viewers {
    /// Виды вкладок по пути файла.
    pub(super) views: HashMap<PathBuf, View>,
    /// Нарисованный кадр анимации картинки и когда сменится следующий.
    shown_frame: Option<(usize, Instant)>,
    /// Предпросмотр справа (Markdown, таблица) включён: Ctrl+Shift+V.
    preview_shown: bool,
    /// Очередь потока разбора для предпросмотра справа.
    preview_queue: Option<Sender<pepe_core::Snapshot>>,
    pub(super) selection: super::preview_selection::Selection,
}

impl Default for Viewers {
    fn default() -> Self {
        Self {
            views: HashMap::new(),
            shown_frame: None,
            preview_shown: true,
            preview_queue: None,
            selection: Default::default(),
        }
    }
}

impl Component for Viewers {
    fn name(&self) -> &'static str {
        "viewers"
    }

    /// Смена кадра анимации показанной картинки.
    fn next_deadline(&self) -> Option<Instant> {
        self.shown_frame.map(|(_, due)| due)
    }

    fn on_deadline(&mut self, _: Instant, fx: &mut Effects) {
        self.shown_frame = None;
        fx.redraw();
    }

    /// Выделение в предпросмотре снимается; виды вкладок - данные файлов, они остаются.
    fn reset_after_panic(&mut self, fx: &mut Effects) {
        self.selection = Default::default();
        self.shown_frame = None;
        fx.redraw();
    }
}

impl Viewers {
    pub(crate) fn view(&self, path: &Path) -> Option<&View> {
        self.views.get(path)
    }

    pub(crate) fn picture(&self, path: &Path) -> Option<&super::PictureView> {
        self.views.get(path)?.as_picture()
    }

    pub(crate) fn pdf(&self, path: &Path) -> Option<&PdfView> {
        self.views.get(path)?.as_pdf()
    }

    pub(crate) fn archive(&self, path: &Path) -> Option<&ArchiveView> {
        self.views.get(path)?.as_archive()
    }

    /// Вкладка видео открылась: до кадра-превью на её месте надпись о ходе.
    pub(crate) fn await_frame(&mut self, path: PathBuf) {
        self.views.insert(path, View::Frame(None));
    }

    /// Вкладка файла `path` закрылась: её вид забывается.
    pub(crate) fn forget(&mut self, path: &Path) {
        self.views.remove(path);
    }

    /// Файл переехал с `from` на `to`: вид переезжает с ним, страницы PDF просятся заново.
    pub(crate) fn moved(&mut self, from: &Path, to: PathBuf) {
        if let Some(mut view) = self.views.remove(from) {
            if let View::Pdf(pdf) = &mut view {
                pdf.forget_requests();
            }
            self.views.insert(to, view);
        }
    }

    /// Нарисован кадр анимации и время смены его следующим; `None` - анимации на экране нет.
    pub(crate) fn frame_drawn(&mut self, frame: Option<(usize, Instant)>) {
        self.shown_frame = frame;
    }

    pub(crate) fn preview_shown(&self) -> bool {
        self.preview_shown
    }

    pub(crate) fn toggle_preview(&mut self) {
        self.preview_shown = !self.preview_shown;
    }

    #[cfg(test)]
    pub(crate) fn set_preview(&mut self, shown: bool) {
        self.preview_shown = shown;
    }

    /// Отдаёт снимок текста на разбор предпросмотра; поток запускается при первой просьбе.
    pub(crate) fn parse_preview(
        &mut self,
        proxy: &crate::app::Proxy,
        snapshot: pepe_core::Snapshot,
    ) {
        let proxy =
            proxy.map(|(path, ready)| crate::app::Event::Lang(LangEvent::Preview(path, ready)));
        let queue = self
            .preview_queue
            .get_or_insert_with(|| super::preview::worker(proxy));
        let _ = queue.send(snapshot);
    }

    #[cfg(test)]
    pub(crate) fn preview_started(&self) -> bool {
        self.preview_queue.is_some()
    }

    /// Надпись посреди вкладки `path` без текста и без картинки: ход или отказ кадра видео,
    /// отказ картинки или PDF.
    pub(crate) fn note(&self, path: &Path) -> Option<Notice> {
        let notice = |sign, error, title: &str, detail: &str| Notice {
            sign,
            error,
            title: title.to_owned(),
            detail: detail.to_owned(),
        };

        match self.views.get(path)? {
            View::Frame(None) => Some(notice(Icon::Film, false, t(Text::GettingFrame), "")),
            View::Frame(Some(error)) => Some(notice(Icon::Film, true, t(Text::FrameFailed), error)),
            View::Broken(error) => {
                let title = match ViewKind::of(path) {
                    ViewKind::Pdf => t(Text::PdfUnreadable),
                    _ => t(Text::PictureUnreadable),
                };
                Some(notice(Icon::Film, true, title, error))
            }
            _ => None,
        }
    }

    /// Заданный масштаб картинки файла `path`; `None` - вписана целиком.
    pub(crate) fn set_picture_zoom(&mut self, path: &Path, zoom: Option<crate::paint::Zoom>) {
        if let Some(view) = self.views.get_mut(path).and_then(View::as_picture_mut) {
            view.zoom = zoom;
        }
    }

    /// Вид файла `path` для правки.
    pub(crate) fn view_mut(&mut self, path: &Path) -> Option<&mut View> {
        self.views.get_mut(path)
    }

    pub(crate) fn pdf_mut(&mut self, path: &Path) -> Option<&mut PdfView> {
        self.views.get_mut(path)?.as_pdf_mut()
    }
    pub(crate) fn archive_mut(&mut self, path: &Path) -> Option<&mut ArchiveView> {
        self.views.get_mut(path)?.as_archive_mut()
    }
    /// Файл `path` - видео: его открывает внешний плеер.
    pub(crate) fn playable(&self, path: &Path) -> bool {
        (self.picture(path)).is_some_and(|view| view.video.is_some())
            || ViewKind::of(path) == ViewKind::Video
    }
}
