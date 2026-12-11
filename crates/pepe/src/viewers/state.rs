//! Состояние просмотрщиков: виды вкладок без текста по пути файла, чтения видов, показанное в
//! панелях, кадр анимации и доезд вида, предпросмотр справа и очередь его разбора; вопрос `Need` о
//! недостающей программе.

use crate::app::LangEvent;
use crate::app::ask::Never;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    time::Instant,
};

use crate::app::ask::{Pending, Ticket};
use crate::app::{Cx, Fact, Fx, Layer, Layers};
use crate::chrome::need::{
    Need,
    msg::{NeedMsg, Purpose},
};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::board::{
    Board,
    msg::{BoardAnswer, BoardMsg},
};
use crate::paint::{Icon, Notice};
use crate::text::{Text, t};
use crate::viewers::{
    View, ViewKind, archive_viewer::ArchiveView, msg::ViewersMsg, pdf::Pager, pdf_viewer::PdfView,
};

mod commands;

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
    /// Текст другой панели - копия `Shown.other`.
    other: Option<PathBuf>,
    /// Разбираемые PDF: номер чтения и очередь просьб его будущему виду.
    pdfs: HashMap<PathBuf, (u64, Pager)>,
    /// Номер последнего чтения PDF.
    reads: u64,
    /// Следующий шаг доезда прокрутки PDF и архива.
    glide: Option<Instant>,
    /// Идущие чтения кадра видео по пути: на каждое начата работа `ReadingVideoFrame`.
    frames: HashMap<PathBuf, usize>,
    /// Прошлая точка окна протяжки картинки.
    pan: Option<(f64, f64)>,
    /// Предпросмотр справа открытых текстов.
    pub(super) previews: HashMap<PathBuf, super::preview::Previewed>,
    /// Вопросы `Need` о недостающей программе.
    asked: Pending<Retry>,
    /// Копии выделенного в предпросмотре, ждущие ответа `Board`.
    copying: Pending<()>,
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
            other: None,
            pdfs: HashMap::new(),
            reads: 0,
            glide: None,
            frames: HashMap::new(),
            pan: None,
            previews: HashMap::new(),
            asked: Pending::default(),
            copying: Pending::default(),
        }
    }
}

/// Имена сроков в трассе.
const FRAME_DEADLINE: &str = "кадр анимации";
const GLIDE_DEADLINE: &str = "доезд вида";

impl crate::app::Component for Viewers {
    const PART: crate::app::Part = crate::app::Part::Viewers;
    type Msg = ViewersMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.command(msg, cx, fx);
    }

    /// Открыт файл не текста - его вид читается потоком; вид закрытого текста забыт; новый
    /// текст файла с предпросмотром - разбор заново; после сброса виды открытых читаются заново;
    /// файл вида изменился на диске - тоже.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        if let Fact::Opened(doc) | Fact::Edited { doc, .. } = fact
            && self.preview_shown
            && super::preview::has(&doc.path)
        {
            // мост: Т16в
            fx.legacy("предпросмотр", |app| app.ask_preview());
        }
        match fact {
            Fact::Opened(doc) => self.read(doc.path.clone(), fx),
            Fact::Resynced(state) => {
                self.views.retain(|path, _| state.has(path));
                self.pdfs.retain(|path, _| state.has(path));
                for doc in state.docs.iter() {
                    if !self.reads(&doc.path) {
                        self.read(doc.path.clone(), fx);
                    }
                }
            }
            Fact::Closed { path, .. } => {
                self.forget(path);
                self.framed(path, fx);
            }
            Fact::Shown { path, other, .. } => {
                (self.shown, self.other) = (path.clone(), other.clone());
            }
            // Файл вида изменился на диске (потеряны события - любой): вид читается заново.
            Fact::DiskChanged(batch, lost) => {
                let paths: std::collections::BTreeSet<PathBuf> = match lost {
                    true => (self.views.keys())
                        .chain(self.pdfs.keys())
                        .cloned()
                        .collect(),
                    false => batch.tabs.iter().cloned().collect(),
                };
                paths.into_iter().for_each(|path| self.reread(path, fx));
            }
            Fact::Reset(part) => {
                self.asked.forget(*part);
                self.copying.forget(*part);
            }
            _ => {}
        }
    }

    fn layers(&self) -> Layers {
        let path = self.shown.as_deref();
        let viewer = path.is_some_and(|path| {
            self.picture(path).is_some() || self.archive(path).is_some() || self.pdf(path).is_some()
        });
        match viewer || self.preview_focused() {
            true => Layers::default().with(Layer::Viewer),
            false => Layers::default(),
        }
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part) || self.copying.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Смена кадра анимации показанной картинки и шаг доезда прокрутки PDF и архива.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        let frame = self.shown_frame.map(|(_, due)| (due, FRAME_DEADLINE));
        let glide = self.glide.map(|due| (due, GLIDE_DEADLINE));

        frame.into_iter().chain(glide).min_by_key(|(due, _)| *due)
    }

    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        if self.shown_frame.is_some_and(|(_, due)| due <= now) {
            self.shown_frame = None;
        }
        if self.glide.is_some_and(|due| due <= now) {
            self.glide = None;
        }
        fx.redraw();
    }

    /// Виды, чтения, сроки, протяжка и выделение в предпросмотре забыты (работы кадра гаснут у
    /// `Busy`): виды открытых читаются заново по повтору `Resynced`, показанное - по повтору
    /// `Shown`.
    fn reset_after_panic(&mut self) {
        self.views.clear();
        self.pdfs.clear();
        self.frames.clear();
        self.pan = None;
        (self.asked, self.copying) = (Pending::default(), Pending::default());
        self.selection = Default::default();
        (self.shown_frame, self.glide) = (None, None);
        (self.shown, self.other) = (None, None);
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

    /// Файл открытой вкладки `path` изменился на диске: его вид читается заново.
    fn reread(&mut self, path: PathBuf, fx: &mut Fx<Self>) {
        if self.reads(&path) {
            self.read(path, fx);
        }
    }

    /// Вид файла `path` есть или читается: вкладка открыта.
    fn reads(&self, path: &Path) -> bool {
        self.views.contains_key(path) || self.pdfs.contains_key(path)
    }

    /// Вкладка файла `path` закрылась: её вид забывается.
    pub(crate) fn forget(&mut self, path: &Path) {
        self.views.remove(path);
        self.pdfs.remove(path);
        self.previews.remove(path);
    }

    /// Файл переехал с `from` на `to`: вид переезжает с ним, страницы PDF просятся заново.
    pub(crate) fn moved(&mut self, from: &Path, to: PathBuf) {
        self.pdfs.remove(from);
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

/// Что сделать по ответу `Need` о недостающей программе.
#[derive(Debug)]
enum Retry {
    /// Прочитать заново вид файла (архив, видео) после установки.
    Reread(PathBuf),
    /// Распаковать архив.
    Unpack(PathBuf),
}

impl Viewers {
    /// Вопрос `Need` о первой недостающей из программ `programs` для `purpose`: ответ - `retry`.
    fn lacking(
        &mut self,
        programs: Vec<&'static str>,
        purpose: Purpose,
        retry: Retry,
        fx: &mut Fx<Viewers>,
    ) {
        let (ticket, asker) = fx.ask::<Need>();
        self.asked.wait(ticket, retry);
        fx.to(NeedMsg::Lacking {
            programs,
            purpose,
            asker,
        });
    }
}

impl Viewers {
    /// Ctrl+C у предпросмотра Markdown: выделенное в нём показанного текста - в буфер обмена;
    /// без выделения - ничего.
    fn copy_preview(&mut self, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some((path, from, to)) = self.preview_range().filter(|_| self.preview_focused()) else {
            return;
        };
        if Some(path) != self.shown.as_ref() {
            return;
        }
        let text = cx.measure.markdown_text(*from, *to);
        if text.is_empty() {
            return;
        }
        let (ticket, asker) = fx.ask::<Board>();
        self.copying.wait(ticket, ());
        let lines = false;
        fx.to(BoardMsg::Copy { text, lines, asker });
    }

    /// Ответ `Board` о копии из предпросмотра: отказ - "буфер занят".
    fn copied(&mut self, ticket: Ticket, answer: BoardAnswer, fx: &mut Fx<Self>) {
        if self.copying.take(ticket).is_some() && matches!(answer, BoardAnswer::Refused) {
            fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into()));
        }
    }
}
