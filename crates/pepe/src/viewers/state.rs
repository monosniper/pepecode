//! Состояние просмотрщиков: виды вкладок без текста по пути файла, показанный кадр анимации,
//! предпросмотр справа и очередь его разбора.

use crate::app::LangEvent;
use crate::app::ask::Never;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    time::Instant,
};

use crate::chrome::busy::msg::BusyMsg;
use crate::chrome::status::BackgroundWork;
use crate::editor::tabs::{read_frame, read_view};
use crate::paint::{Icon, Notice};
use crate::text::{Text, t};
use crate::viewers::{View, ViewKind, archive_viewer::ArchiveView, pdf_viewer::PdfView};

#[derive(Debug)]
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
    /// Показанный текст - копия `Shown.path`: его вид держит клавиши.
    shown: Option<PathBuf>,
}

impl Default for Viewers {
    fn default() -> Self {
        Self {
            views: HashMap::new(),
            shown_frame: None,
            preview_shown: true,
            preview_queue: None,
            selection: Default::default(),
            shown: None,
        }
    }
}

/// Имя срока в трассе.
const FRAME_DEADLINE: &str = "кадр анимации";

impl crate::app::Component for Viewers {
    const PART: crate::app::Part = crate::app::Part::Viewers;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    /// Открыт файл не текста - его вид читается потоком; вид закрытого текста забыт; новый
    /// текст файла с предпросмотром - разбор заново.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        fx: &mut crate::app::Fx<Self>,
    ) {
        if let crate::app::Fact::Opened(doc) | crate::app::Fact::Edited { doc, .. } = fact
            && self.preview_shown
            && super::preview::has(&doc.path)
        {
            // мост: Т16в
            fx.legacy("предпросмотр", |app| app.ask_preview());
        }
        match fact {
            crate::app::Fact::Opened(doc) => self.read(doc.path.clone(), fx),
            crate::app::Fact::Resynced(state) => self.views.retain(|path, _| state.has(path)),
            crate::app::Fact::Closed { path, .. } => self.forget(path),
            crate::app::Fact::Shown { path, .. } => self.shown = path.clone(),
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        let path = self.shown.as_deref();
        let viewer = path.is_some_and(|path| {
            self.picture(path).is_some() || self.archive(path).is_some() || self.pdf(path).is_some()
        });
        match viewer || self.preview_focused() {
            true => crate::app::Layers::default().with(crate::app::Layer::Viewer),
            false => crate::app::Layers::default(),
        }
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Смена кадра анимации показанной картинки.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.shown_frame.map(|(_, due)| (due, FRAME_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.shown_frame = None;
        fx.redraw();
    }

    /// Выделение в предпросмотре снимается; виды вкладок - данные файлов, они остаются.
    fn reset_after_panic(&mut self) {
        self.selection = Default::default();
        self.shown_frame = None;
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

    /// Открыт файл `path`: вид картинки, PDF, архива читается потоком; у видео до кадра-превью
    /// на месте вида надпись о ходе.
    fn read(&mut self, path: PathBuf, fx: &mut crate::app::Fx<Self>) {
        let video = match ViewKind::of(&path) {
            ViewKind::Text => return,
            kind => kind == ViewKind::Video,
        };
        if video {
            self.views.insert(path.clone(), View::Frame(None));
            fx.to(BusyMsg::Begin {
                work: BackgroundWork::ReadingVideoFrame,
                by: fx.by(),
            });
        }
        fx.spawn("чтение вида", move |proxy| {
            read_view(&path, &proxy);
            if video {
                read_frame(path, true, &proxy);
            }
        });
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

    pub(super) fn pdf_mut(&mut self, path: &Path) -> Option<&mut PdfView> {
        self.views.get_mut(path)?.as_pdf_mut()
    }
    pub(super) fn archive_mut(&mut self, path: &Path) -> Option<&mut ArchiveView> {
        self.views.get_mut(path)?.as_archive_mut()
    }
    /// Файл `path` - видео: его открывает внешний плеер.
    pub(crate) fn playable(&self, path: &Path) -> bool {
        (self.picture(path)).is_some_and(|view| view.video.is_some())
            || ViewKind::of(path) == ViewKind::Video
    }
}
